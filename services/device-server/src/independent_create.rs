#![allow(
    clippy::struct_excessive_bools,
    reason = "Record tracks multiple independent boolean states"
)]
#![allow(
    clippy::missing_errors_doc,
    reason = "errors are propagated via Result"
)]
#![allow(
    clippy::missing_panics_doc,
    reason = "panics are for unrecoverable setup errors"
)]
#![allow(clippy::type_complexity, reason = "complex watch channel type")]
#![allow(
    clippy::absolute_paths,
    reason = "fully qualified paths in independent create"
)]
#![allow(clippy::clone_on_ref_ptr, reason = "test code clones for convenience")]
#![allow(clippy::map_err_ignore, reason = "test code ignores errors")]
#![allow(clippy::too_many_lines, reason = "comprehensive provisioning function")]
#![allow(
    clippy::single_match_else,
    reason = "match for destructuring with error handling"
)]
#![allow(clippy::if_not_else, reason = "explicit if-else for clarity")]
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use data_node::{NodeGroup, NodeGroupClient};
use db::Service;
use device_service::HostedControlPlane;
use idp_service::setup_credentials::{SetupRelationship, create_setup_secret, load_setup_secret};
use management_service::LocalPermissions;
use of_model::id::Id;
use serde::{Deserialize, Serialize};
use setup::{
    IndependentCreateCommand, IndependentCreateControl, IndependentCreateIntent,
    IndependentOwnerPublic, IndependentSetupHost,
};
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;

use crate::{AppConfig, router::Permissions, services_node::ServicesNode};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    version: u8,
    client: Id,
    device: Id,
    user: Option<Id>,
    evaluator: Option<Id>,
    secret_attempted: bool,
    endpoint_attempted: bool,
    endpoint: Option<String>,
    domain_attempted: bool,
    complete: bool,
}
struct IndependentDeviceRuntime {
    router: axum::Router,
    identity: ofdb_sql::Client,
    plane: Arc<HostedControlPlane>,
}
impl IndependentDeviceRuntime {
    fn router(&self) -> axum::Router {
        self.router.clone()
    }
}
impl Record {
    fn new() -> Self {
        Self {
            version: 1,
            client: Id::now_v7(),
            device: Id::nil(),
            user: None,
            evaluator: None,
            secret_attempted: false,
            endpoint_attempted: false,
            endpoint: None,
            domain_attempted: false,
            complete: false,
        }
    }

    fn validate(&self) -> io::Result<()> {
        let mut ids = vec![self.client];
        if self.complete || !self.device.is_nil() {
            ids.push(self.device);
        }
        if self.version != 1
            || ids.iter().any(Id::is_nil)
            || ids.iter().enumerate().any(|(i, id)| ids[..i].contains(id))
            || self.user.is_some_and(|id| id.is_nil())
            || self.evaluator.is_some_and(|id| id.is_nil())
            || (self.complete
                && (!self.secret_attempted
                    || !self.endpoint_attempted
                    || !self.domain_attempted
                    || self.endpoint.is_none()
                    || self.user.is_none()
                    || self.evaluator.is_none()))
        {
            return Err(io::Error::other("invalid independent Management evidence"));
        }
        Ok(())
    }
}
fn service(control: &IndependentCreateControl) -> String {
    format!("independent-setup:{}", control.directory().display())
}

pub async fn serve_independent_create(
    config: Arc<AppConfig>,
    setup: IndependentSetupHost,
    shutdown: CancellationToken,
) -> io::Result<()> {
    setup.require_owner("device", Path::new(&config.data_dir))?;
    let (host, commands) = setup.into_create(shutdown.clone())?;
    let mut worker = tokio::spawn(run_owner_setup(
        config,
        host.control(),
        commands,
        shutdown.clone(),
        None,
    ));
    let serving = host.serve();
    tokio::pin!(serving);
    tokio::select! {
        result = &mut serving => {
            shutdown.cancel();
            result?;
            worker.await.map_err(io::Error::other)??;
            Ok(())
        },
        result = &mut worker => {
            shutdown.cancel();
            result.map_err(io::Error::other)??;
            serving.await
        },
    }
}
/// Publishes the clients of a running Device service to the services in this process.
type Serving = watch::Sender<Option<(ofdb_sql::Client, Arc<HostedControlPlane>)>>;

fn publish(serving: Option<&Serving>, runtime: Option<&IndependentDeviceRuntime>) {
    if let (Some(serving), Some(runtime)) = (serving, runtime) {
        serving.send_replace(Some((runtime.identity.clone(), runtime.plane.clone())));
    }
}

/// Opens the Node and the service again after a completed setup.
async fn restore(
    config: &AppConfig,
    control: &IndependentCreateControl,
) -> io::Result<Option<(ServicesNode, IndependentDeviceRuntime)>> {
    let Some(record) = control.read_record::<Record>()? else {
        return Ok(None);
    };
    record.validate()?;
    if !record.complete {
        return Ok(None);
    }
    let intent = control
        .intent()
        .await
        .ok_or_else(|| io::Error::other("completed Management has no exact operation"))?;
    if !group_file(config).is_file() {
        return Err(io::Error::other("attempted Node group missing"));
    }
    let node = open_node(config, control, &intent, &record).await?;
    let group = Arc::clone(&node.group);
    verify(&group, &record).await?;
    public(control, &intent, &record).await?;
    let runtime = build(config, control, &intent, &record, Arc::clone(&group)).await?;
    observe(control, group, &record)?;
    control.restore(runtime.router()).await?;
    Ok(Some((node, runtime)))
}

pub async fn run_owner_setup(
    config: Arc<AppConfig>,
    control: IndependentCreateControl,
    mut commands: mpsc::Receiver<IndependentCreateCommand>,
    shutdown: CancellationToken,
    serving: Option<Serving>,
) -> io::Result<()> {
    let (mut node, mut router) = restore(&config, &control).await?.unzip();
    publish(serving.as_ref(), router.as_ref());
    loop {
        let command = tokio::select! { biased; () = shutdown.cancelled() => break, command = commands.recv() => match command { Some(command) => command, None => break } };
        if let Err(error) = provision(&config, &control, &command, &mut node, &mut router).await {
            log::warn!(
                "Independent Create owner=device state=unfinished error_kind={:?}",
                error.kind()
            );
            control.unfinished().await;
        }
        publish(serving.as_ref(), router.as_ref());
    }
    drop(router);
    if let Some(node) = node {
        node.shutdown().await?;
    }
    Ok(())
}
fn group_file(config: &AppConfig) -> PathBuf {
    Path::new(&config.data_dir).join("node").join("group.redb")
}
async fn open_node(
    config: &AppConfig,
    control: &IndependentCreateControl,
    intent: &IndependentCreateIntent,
    record: &Record,
) -> io::Result<ServicesNode> {
    let secret: iroh::SecretKey = load_setup_secret(&service(control), "endpoint")?
        .parse()
        .map_err(io::Error::other)?;
    if record.endpoint.as_deref() != Some(secret.public().to_string().as_str()) {
        return Err(io::Error::other(
            "Management endpoint private material changed",
        ));
    }
    ServicesNode::open(Path::new(&config.data_dir), secret, &intent.node).await
}
async fn verify(group: &NodeGroup, record: &Record) -> io::Result<()> {
    let device = record.device.to_string();
    if record.endpoint.as_deref() == Some(group.endpoint_id().to_string().as_str())
        && group
            .members()
            .await
            .iter()
            .any(|member| member.local && member.id == device)
    {
        Ok(())
    } else {
        Err(io::Error::other("Installation endpoint binding changed"))
    }
}
fn observe(
    control: &IndependentCreateControl,
    group: Arc<NodeGroup>,
    record: &Record,
) -> io::Result<()> {
    let record = record.clone();
    let expected = serde_json::to_value(&record)?;
    let secret = load_setup_secret(&service(control), &record.client.to_string())?;
    control.set_readiness(move |control| {
        let (group, record, expected, secret) = (
            Arc::clone(&group),
            record.clone(),
            expected.clone(),
            secret.clone(),
        );
        async move {
            let current: Record = control
                .read_record()?
                .ok_or_else(|| io::Error::other("Management worker evidence missing"))?;
            current.validate()?;
            let endpoint: iroh::SecretKey = load_setup_secret(&service(&control), "endpoint")?
                .parse()
                .map_err(io::Error::other)?;
            if serde_json::to_value(current)? != expected
                || record.endpoint.as_deref() != Some(endpoint.public().to_string().as_str())
                || load_setup_secret(&service(&control), &record.client.to_string())? != secret
            {
                return Err(io::Error::other(
                    "retained Management setup evidence changed",
                ));
            }
            verify(&group, &record).await
        }
    })
}

async fn public(
    control: &IndependentCreateControl,
    intent: &IndependentCreateIntent,
    record: &Record,
) -> io::Result<()> {
    let client = SetupRelationship::ManagementIdp.registration(
        record.client,
        &intent.idp,
        &intent.device,
        &intent.storage,
    );
    let scope = service(control);
    let id = record.client.to_string();
    control
        .set_public(
            IndependentOwnerPublic {
                operation: intent.clone(),
                owner: "device".into(),
                clients: vec![serde_json::to_value(client)?],
                facts: serde_json::json!({"endpoint":record.endpoint, "device":record.device}),
                registered: Vec::new(),
            },
            Arc::new(move |requested| {
                if requested != id {
                    return Err(io::Error::other("unknown consumer Client"));
                }
                load_setup_secret(&scope, requested)
            }),
        )
        .await
}
async fn build(
    config: &AppConfig,
    control: &IndependentCreateControl,
    intent: &IndependentCreateIntent,
    record: &Record,
    group: Arc<NodeGroup>,
) -> io::Result<IndependentDeviceRuntime> {
    let plane = HostedControlPlane::new_with_issuer(&intent.idp, &intent.issuer)
        .and_then(|p| {
            p.with_idp_service_client(
                record.client.to_string(),
                load_setup_secret(&service(control), &record.client.to_string())
                    .map_err(|_| "protected Management Client missing")?,
                &intent.idp,
            )
        })
        .map_err(io::Error::other)?
        .with_http_client(control.http_client());
    let identity = identity_client(config, control, intent).await?;
    let plane = Arc::new(plane);
    let router = crate::runtime::build_router(
        Permissions::Local(LocalPermissions::new(identity.clone())),
        NodeGroupClient::local(Service::Device, group)?,
        &intent.device,
        config.server.prefix(),
        &intent.storage,
        plane.clone(),
    );
    Ok(IndependentDeviceRuntime {
        router,
        identity,
        plane,
    })
}
/// Creates the Client secret and the Node key once. A retry loads them.
fn protect_keys(control: &IndependentCreateControl, record: &mut Record) -> io::Result<()> {
    let service = service(control);
    let client = record.client.to_string();
    if !record.secret_attempted {
        record.secret_attempted = true;
        control.write_record(&*record)?;
        create_setup_secret(&service, &client)?;
    }
    load_setup_secret(&service, &client)?;
    if !record.endpoint_attempted {
        record.endpoint_attempted = true;
        control.write_record(&*record)?;
        create_setup_secret(&service, "endpoint")?;
    }
    let secret: iroh::SecretKey = load_setup_secret(&service, "endpoint")?
        .parse()
        .map_err(io::Error::other)?;
    let endpoint = secret.public().to_string();
    if record
        .endpoint
        .as_ref()
        .is_some_and(|saved| saved != &endpoint)
    {
        return Err(io::Error::other("protected endpoint changed"));
    }
    record.endpoint = Some(endpoint);
    control.write_record(&*record)
}

/// Waits until the `IdP` names the first User, and returns that User and the Management
/// Application.
async fn adopt_seed(
    control: &IndependentCreateControl,
    command: &IndependentCreateCommand,
    record: &mut Record,
) -> io::Result<(Id, Id)> {
    control
        .wait_registered(&record.client.to_string(), &command.cancellation)
        .await?;
    // A confirmed registration can survive a retry before IdP republishes the Management Application.
    let (idp, management_application) = loop {
        let idp = control
            .wait_peer(&command.intent, "idp", &command.cancellation)
            .await?;
        if let Some(application) =
            serde_json::from_value::<Option<Id>>(idp.facts["management_application"].clone())?
        {
            break (idp, application);
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    };
    let user: Id = serde_json::from_value(idp.facts["user"].clone())?;
    let evaluator: Id = serde_json::from_value(idp.facts["evaluator"].clone())?;
    if user.is_nil()
        || evaluator.is_nil()
        || idp.facts["endpoint"].as_str() != record.endpoint.as_deref()
        || record.user.is_some_and(|saved| saved != user)
        || record.evaluator.is_some_and(|saved| saved != evaluator)
    {
        return Err(io::Error::other("IdP public seed changed"));
    }
    record.user = Some(user);
    record.evaluator = Some(evaluator);
    control.write_record(&*record)?;
    Ok((user, management_application))
}

/// Opens the Node for the first time, or again after an interrupted attempt.
async fn create_node(
    config: &AppConfig,
    control: &IndependentCreateControl,
    intent: &IndependentCreateIntent,
    record: &mut Record,
) -> io::Result<ServicesNode> {
    if !record.domain_attempted {
        if Path::new(&config.data_dir).exists() {
            return Err(io::Error::other("unattempted Management store exists"));
        }
        record.domain_attempted = true;
        control.write_record(&*record)?;
    } else if !record.device.is_nil() && !group_file(config).is_file() {
        return Err(io::Error::other("attempted Node group missing"));
    }
    open_node(config, control, intent, record).await
}

/// Creates the Management data and binds the setup to the Node.
async fn seed(
    identity: &ofdb_sql::Client,
    control: &IndependentCreateControl,
    node: &ServicesNode,
    (user, management_application): (Id, Id),
    record: &mut Record,
) -> io::Result<()> {
    management_service::ofdb::up(identity)
        .await
        .map_err(io::Error::other)?;
    management_service::ofdb::provision_initial_operator(identity, user, management_application)
        .await
        .map_err(io::Error::other)?;
    let device = node.member().await?.id.parse().map_err(io::Error::other)?;
    if !record.device.is_nil() && record.device != device {
        return Err(io::Error::other("Installation endpoint binding changed"));
    }
    record.device = device;
    control.write_record(&*record)?;
    verify(&node.group, record).await
}

fn log_phase(phase: &str, started: Instant) {
    log::debug!(
        "Independent setup owner=device purpose=create phase={phase} elapsed_ms={}",
        started.elapsed().as_millis()
    );
}

async fn provision(
    config: &AppConfig,
    control: &IndependentCreateControl,
    command: &IndependentCreateCommand,
    node: &mut Option<ServicesNode>,
    router: &mut Option<IndependentDeviceRuntime>,
) -> io::Result<()> {
    let mut record = match control.read_record::<Record>()? {
        Some(record) => record,
        None => {
            let record = Record::new();
            control.write_record(&record)?;
            record
        }
    };
    record.validate()?;
    if record.complete {
        let runtime = router
            .as_ref()
            .ok_or_else(|| io::Error::other("completed Management runtime not reopened"))?;
        return control.finish(command, runtime.router(), &record).await;
    }
    let started = Instant::now();
    protect_keys(control, &mut record)?;
    log_phase("consumer-endpoint-keys", started);
    public(control, &command.intent, &record).await?;
    let owners = adopt_seed(control, command, &mut record).await?;
    let started = Instant::now();
    if node.is_none() {
        *node = Some(create_node(config, control, &command.intent, &mut record).await?);
    }
    let node = node.as_ref().expect("opened Node");
    log_phase("schema-open", started);
    if command.cancellation.is_cancelled() {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Create cancelled",
        ));
    }
    let started = Instant::now();
    let identity = identity_client(config, control, &command.intent).await?;
    seed(&identity, control, node, owners, &mut record).await?;
    log_phase("semantic-seed", started);
    let started = Instant::now();
    if router.is_none() {
        let group = Arc::clone(&node.group);
        *router = Some(build(config, control, &command.intent, &record, group).await?);
    }
    let runtime = router.as_ref().expect("Management router");
    log_phase("serving", started);
    record.complete = true;
    observe(control, Arc::clone(&node.group), &record)?;
    control.finish(command, runtime.router(), &record).await
}

async fn identity_client(
    config: &AppConfig,
    control: &IndependentCreateControl,
    intent: &IndependentCreateIntent,
) -> io::Result<ofdb_sql::Client> {
    if config.identity_database_path.is_some() {
        return crate::database_client::identity_client(config).await;
    }
    let shutdown = control.shutdown_token();
    let idp = control.wait_peer(intent, "idp", &shutdown).await?;
    let path = idp.facts["identity_socket"].as_str().ok_or_else(|| io::Error::other("local independent Device requires the IdP-owned identity socket or identity_database_path"))?;
    #[cfg(unix)]
    {
        let operation = async {
            loop {
                if let Ok(client) = ofdb_sql::Client::connect_unix(path).await {
                    let client = client.with_deadline(std::time::Duration::from_secs(10));
                    idp_service::ofdb::validators::validate_identity(&client)
                        .await
                        .map_err(io::Error::other)?;
                    return Ok(client);
                }
                tokio::select! {
                    biased;
                    () = shutdown.cancelled() => return Err(io::Error::new(io::ErrorKind::Interrupted, "identity connection cancelled")),
                    () = tokio::time::sleep(std::time::Duration::from_millis(25)) => (),
                }
            }
        };
        tokio::time::timeout(std::time::Duration::from_secs(60), operation)
            .await
            .map_err(|_| {
                io::Error::new(io::ErrorKind::TimedOut, "local identity SQL unavailable")
            })?
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "configure identity_database_path on this platform",
        ))
    }
}
