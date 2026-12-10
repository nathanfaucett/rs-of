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
use std::{io, path::Path, sync::Arc, time::Instant};

use device_service::DeviceIdentity;
use device_service::DeviceRepo;
use device_service::HostedControlPlane;
use device_service::ofdb::DbDeviceRepo;

use idp_service::setup_credentials::{SetupRelationship, create_setup_secret, load_setup_secret};
use of_model::id::Id;
use serde::{Deserialize, Serialize};
use setup::{
    IndependentCreateCommand, IndependentCreateControl, IndependentCreateIntent,
    IndependentOwnerPublic, IndependentSetupHost,
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::{AppConfig, database_client::DeviceStore};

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
            version: 2,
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
        if self.version != 2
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
pub async fn run_owner_setup(
    config: Arc<AppConfig>,
    control: IndependentCreateControl,
    mut commands: mpsc::Receiver<IndependentCreateCommand>,
    shutdown: CancellationToken,
    serving: Option<
        tokio::sync::watch::Sender<Option<(ofdb_sql::Client, Arc<HostedControlPlane>)>>,
    >,
) -> io::Result<()> {
    let mut engine = None;
    let mut identity = None;
    let mut router = None;
    if let Some(record) = control.read_record::<Record>()? {
        record.validate()?;
        if record.complete {
            let intent = control
                .intent()
                .await
                .ok_or_else(|| io::Error::other("completed Management has no exact operation"))?;
            identity = Some(open_identity(&control, &record).await?);
            engine = Some(open_existing(&config).await?);
            verify_identity(engine.as_ref().expect("owner"), &record).await?;
            public(&control, &intent, &record).await?;
            router = Some(
                build(
                    &config,
                    &control,
                    &intent,
                    &record,
                    engine.as_ref().expect("owner").clone(),
                    identity.as_ref().expect("identity").clone(),
                )
                .await?,
            );
            observe(&control, engine.as_ref().expect("owner").clone(), &record)?;
            control
                .restore(router.as_ref().expect("router").router())
                .await?;
        }
    }
    if let (Some(serving), Some(runtime)) = (&serving, &router) {
        serving.send_replace(Some((runtime.identity.clone(), runtime.plane.clone())));
    }
    loop {
        let command = tokio::select! { biased; () = shutdown.cancelled() => break, command = commands.recv() => match command { Some(command) => command, None => break } };
        if let Err(error) = provision(
            &config,
            &control,
            &command,
            &mut engine,
            &mut identity,
            &mut router,
        )
        .await
        {
            log::warn!(
                "Independent Create owner=device state=unfinished error_kind={:?}",
                error.kind()
            );
            control.unfinished().await;
        }
        if let (Some(serving), Some(runtime)) = (&serving, &router) {
            serving.send_replace(Some((runtime.identity.clone(), runtime.plane.clone())));
        }
    }
    drop(router);
    if let Some(identity) = identity {
        identity.endpoint().close().await;
    }
    Ok(())
}
async fn open_identity(
    control: &IndependentCreateControl,
    record: &Record,
) -> io::Result<Arc<DeviceIdentity>> {
    let secret: iroh::SecretKey = load_setup_secret(&service(control), "endpoint")?
        .parse()
        .map_err(io::Error::other)?;
    if record.endpoint.as_deref() != Some(secret.public().to_string().as_str()) {
        return Err(io::Error::other(
            "Management endpoint private material changed",
        ));
    }
    let endpoint = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
        .secret_key(secret.clone())
        .bind()
        .await
        .map_err(io::Error::other)?;
    Ok(Arc::new(DeviceIdentity::new(endpoint, secret)?))
}
async fn open_existing(config: &AppConfig) -> io::Result<DeviceStore> {
    if config.device_database.is_none()
        && !Path::new(&config.data_dir).join("devices.redb").is_file()
    {
        return Err(io::Error::other("attempted Management store missing"));
    }
    DeviceStore::open(config).await
}
async fn verify_identity(engine: &DeviceStore, record: &Record) -> io::Result<bool> {
    let endpoint = record
        .endpoint
        .as_deref()
        .ok_or_else(|| io::Error::other("endpoint missing"))?;
    let device = DbDeviceRepo::new(engine.client.clone())
        .find_approved_by_public_key(endpoint)
        .await
        .map_err(io::Error::other)?
        .ok_or_else(|| io::Error::other("current approved Installation Device missing"))?;
    if device.id != record.device {
        return Err(io::Error::other("Installation endpoint binding changed"));
    }
    Ok(device.admin_allowed)
}
async fn verify(engine: &DeviceStore, record: &Record) -> io::Result<()> {
    if !verify_identity(engine, record).await? {
        return Err(io::Error::other(
            "current Device restriction denies administration",
        ));
    }
    Ok(())
}
fn observe(
    control: &IndependentCreateControl,
    engine: DeviceStore,
    record: &Record,
) -> io::Result<()> {
    let record = record.clone();
    let expected = serde_json::to_value(&record)?;
    let secret = load_setup_secret(&service(control), &record.client.to_string())?;
    control.set_readiness(move |control| {
        let (engine, record, expected, secret) = (
            engine.clone(),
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
            verify(&engine, &record).await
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
    engine: DeviceStore,
    identity: Arc<DeviceIdentity>,
) -> io::Result<IndependentDeviceRuntime> {
    let plane = HostedControlPlane::new_with_services(&intent.idp, &intent.storage, &intent.issuer)
        .and_then(|p| {
            p.with_idp_service_client(
                record.client.to_string(),
                load_setup_secret(&service(control), &record.client.to_string())
                    .map_err(|_| "protected Management Client missing")?,
                &intent.idp,
            )
        })
        .and_then(|p| {
            p.with_permission_evaluator(
                &record
                    .evaluator
                    .ok_or("permission evaluator binding missing")?
                    .to_string(),
            )
        })
        .map_err(io::Error::other)?
        .with_device_identity(identity.clone())
        .with_http_client(control.http_client());
    let identity = identity_client(config, control, intent).await?;
    let plane =
        Arc::new(plane.with_local_devices(Arc::new(DbDeviceRepo::new(engine.client.clone()))));
    let router = crate::runtime::build_router(
        identity.clone(),
        engine.client,
        &intent.device,
        config.server.prefix(),
        &intent.storage,
        plane.clone(),
    )
    .await
    .map_err(io::Error::other)?;
    Ok(IndependentDeviceRuntime {
        router,
        identity,
        plane,
    })
}
async fn provision(
    config: &AppConfig,
    control: &IndependentCreateControl,
    command: &IndependentCreateCommand,
    engine: &mut Option<DeviceStore>,
    identity: &mut Option<Arc<DeviceIdentity>>,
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
        return control
            .finish(
                command,
                router
                    .as_ref()
                    .ok_or_else(|| io::Error::other("completed Management runtime not reopened"))?
                    .router(),
                &record,
            )
            .await;
    }
    let protected_at = Instant::now();
    if !record.secret_attempted {
        record.secret_attempted = true;
        control.write_record(&record)?;
        create_setup_secret(&service(control), &record.client.to_string())?;
    }
    load_setup_secret(&service(control), &record.client.to_string())?;
    if !record.endpoint_attempted {
        record.endpoint_attempted = true;
        control.write_record(&record)?;
        create_setup_secret(&service(control), "endpoint")?;
    }
    let secret: iroh::SecretKey = load_setup_secret(&service(control), "endpoint")?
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
    control.write_record(&record)?;
    if identity.is_none() {
        *identity = Some(open_identity(control, &record).await?);
    }
    log::debug!(
        "Independent setup owner=device purpose={} phase=consumer-endpoint-keys elapsed_ms={}",
        command.intent.purpose,
        protected_at.elapsed().as_millis()
    );
    public(control, &command.intent, &record).await?;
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
    control.write_record(&record)?;
    let opened_at = Instant::now();
    if engine.is_none() {
        if !record.domain_attempted {
            if Path::new(&config.data_dir).exists() {
                return Err(io::Error::other("unattempted Management store exists"));
            }
            record.domain_attempted = true;
            control.write_record(&record)?;
            *engine = Some(DeviceStore::open(config).await?);
        } else {
            *engine = Some(open_existing(config).await?);
        }
    }
    log::debug!(
        "Independent setup owner=device purpose=create phase=schema-open elapsed_ms={}",
        opened_at.elapsed().as_millis()
    );
    if command.cancellation.is_cancelled() {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Create cancelled",
        ));
    }
    let opened = engine.as_ref().expect("opened Management");
    let seeded_at = Instant::now();
    let identity_client = identity_client(config, control, &command.intent).await?;
    management_service::ofdb::up(&identity_client)
        .await
        .map_err(io::Error::other)?;
    management_service::ofdb::provision_initial_operator(
        &identity_client,
        user,
        management_application,
    )
    .await
    .map_err(io::Error::other)?;
    record.device = crate::provisioning::provision_initial_device(
        opened.client.clone(),
        (!record.device.is_nil()).then_some(record.device),
        record.endpoint.as_deref().expect("endpoint"),
        &command.intent.node,
    )
    .await?;
    control.write_record(&record)?;
    verify(opened, &record).await?;
    log::debug!(
        "Independent setup owner=device purpose=create phase=semantic-seed elapsed_ms={}",
        seeded_at.elapsed().as_millis()
    );
    let serving_at = Instant::now();
    if router.is_none() {
        *router = Some(
            build(
                config,
                control,
                &command.intent,
                &record,
                opened.clone(),
                identity.as_ref().expect("identity").clone(),
            )
            .await?,
        );
    }
    log::debug!(
        "Independent setup owner=device purpose=create phase=serving elapsed_ms={}",
        serving_at.elapsed().as_millis()
    );
    record.complete = true;
    observe(control, opened.clone(), &record)?;
    control
        .finish(
            command,
            router.as_ref().expect("Management router").router(),
            &record,
        )
        .await
}

async fn identity_client(
    config: &AppConfig,
    control: &IndependentCreateControl,
    intent: &IndependentCreateIntent,
) -> io::Result<ofdb_sql::Client> {
    if config.identity_database.is_some() || config.identity_database_path.is_some() {
        return crate::database_client::identity_client(config).await;
    }
    let shutdown = control.shutdown_token();
    let idp = control.wait_peer(intent, "idp", &shutdown).await?;
    let path = idp.facts["identity_socket"].as_str().ok_or_else(|| io::Error::other("local independent Device requires the IdP-owned identity socket or explicit remote identity SQL"))?;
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
            "configure remote identity SQL on this platform",
        ))
    }
}
