#![allow(
    clippy::absolute_paths,
    clippy::cast_possible_wrap,
    clippy::clone_on_ref_ptr,
    clippy::large_futures,
    clippy::renamed_function_params,
    clippy::too_many_lines,
    dead_code,
    reason = "integration scenarios exercise generated client APIs end to end"
)]
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use storage_server::fs::FileSystem;

use axum::Router;
use db::Database;
use futures_util::{SinkExt, StreamExt};
use idp_service::{
    oauth2::NodeSignerBinding,
    ofdb::{DbClientRepo, DbKeyRepo},
    repo::{ClientRepo, KeyService, PrivateKeyKeyringRepo},
};
use iroh::{SecretKey, endpoint::presets};
use iroh_chain::{EndpointIdStore, Server};
use management_service::LocalPermissions;
use of_model::contract::{
    authorization_details::{
        AuthorizationDetail, StorageAuthorizationAction, StorageAuthorizationDetail,
    },
    token_response::TokenResponse,
};
use of_model::idp::{
    contract::{
        ApplicationRegistration, ClientProfile, ClientRegistration, ClientType, GrantType,
        TokenEndpointAuthMethod,
    },
    model::Id,
};
use of_model::storage::contract::{StorageRequest, StorageResponse};
use of_model::storage::session::StorageSession;
use storage_service::{DatabaseRuntime, FileSystemId, ScopedFileSystemRuntime};
use tokio::{
    net::{TcpListener, TcpStream},
    task::JoinHandle,
};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, tungstenite::Message};
use tokio_util::sync::CancellationToken;

use storage_server::{
    IdpClient, RouterState, StorageSocketAccess, StorageSocketAuthorizationError,
    StorageSocketAuthorizer, resource_router, scoped_file_system_socket_authorizer, storage_router,
};

pub struct StorageNamespace {
    pub(crate) user_sub: String,
    pub(crate) application_id: Id,
}
impl of_model::storage::namespace::StorageNamespace for StorageNamespace {
    fn user_sub(&self) -> &str {
        &self.user_sub
    }
    fn application_id(&self) -> Id {
        self.application_id
    }
}

pub struct TestDirectory(pub(crate) std::path::PathBuf);
impl TestDirectory {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("native-api-{}", Id::now_v7()));
        std::fs::create_dir_all(&root).expect("isolated owner stores");
        Self(root)
    }
}
impl Drop for TestDirectory {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).expect("remove isolated owner stores");
    }
}

#[derive(Clone, Default)]
pub struct Gate {
    pub(crate) reached: Arc<tokio::sync::Notify>,
    pub(crate) resume: Arc<tokio::sync::Notify>,
}
impl Gate {
    pub(crate) async fn pause(&self) {
        self.reached.notify_one();
        self.resume.notified().await;
    }
    pub(crate) async fn reached(&self) {
        self.reached.notified().await;
    }
    pub(crate) fn release(&self) {
        self.resume.notify_one();
    }
}

pub fn registration(
    name: &str,
    grants: Vec<GrantType>,
    scopes: Vec<String>,
    audiences: Vec<String>,
    method: TokenEndpointAuthMethod,
) -> ClientRegistration {
    ClientRegistration {
        application: ApplicationRegistration {
            name: Some(name.into()),
            uri: format!("https://{name}.test"),
            description: None,
        },
        client_id: Some(name.into()),
        client_secret: Some(format!("{name}-secret")),
        client_id_issued_at: None,
        client_secret_expires_at: None,
        client_name: name.into(),
        client_uri: None,
        logo_uri: None,
        contacts: vec![],
        terms_of_service_uri: None,
        policy_uri: None,
        client_type: ClientType::Confidential,
        profile: ClientProfile::Web,
        redirect_uris: vec![],
        allowed_grant_types: grants,
        response_types: vec![],
        allowed_scopes: scopes,
        allowed_audiences: audiences,
        token_endpoint_auth_method: method,
        software_statement: None,
        software_id: None,
        software_version: None,
    }
}

pub struct Listener {
    pub(crate) base: String,
    pub(crate) cancellation: CancellationToken,
    pub(crate) task: Option<JoinHandle<()>>,
}
impl Listener {
    pub(crate) async fn start(router: Router) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("isolated local listener");
        let base = format!(
            "http://{}",
            listener.local_addr().expect("listener address")
        );
        let cancellation = CancellationToken::new();
        let stop = cancellation.clone();
        let task = tokio::spawn(async move {
            axum::serve(listener, router)
                .with_graceful_shutdown(stop.cancelled_owned())
                .await
                .expect("serve native local APIs");
        });
        Self {
            base,
            cancellation,
            task: Some(task),
        }
    }
    pub(crate) async fn stop(&mut self) {
        self.cancellation.cancel();
        if let Some(task) = self.task.take() {
            task.await.expect("local listener joins");
        }
    }
}

pub type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub struct Fixture {
    pub(crate) control: Arc<device_service::HostedControlPlane>,
    pub(crate) issuer: String,
    pub(crate) binding: NodeSignerBinding,
    pub(crate) keys: Arc<KeyService<DbKeyRepo, PrivateKeyKeyringRepo>>,
    pub(crate) idp: Arc<Database>,
    pub(crate) devices: Arc<Database>,
    pub(crate) clients: DbClientRepo,
    pub(crate) device: device_service::DeviceEndpointIdentity,
    pub(crate) owner: Id,
    pub(crate) scope: StorageNamespace,
    pub(crate) resource: FileSystemId,
    pub(crate) files: Arc<ScopedFileSystemRuntime<iroh::EndpointId>>,
    pub(crate) databases: Arc<DatabaseRuntime>,
    pub(crate) client: IdpClient,
    pub(crate) http: reqwest::Client,
    pub(crate) identity: Server,
    pub(crate) idp_listener: Listener,
    pub(crate) storage_listener: Listener,
    pub(crate) _directory: TestDirectory,
}
impl Fixture {
    pub(crate) async fn new(gate: Gate) -> Self {
        Self::with_catalog_gate(gate, None).await
    }
    pub(crate) async fn with_catalog_gate(gate: Gate, catalog_gate: Option<Gate>) -> Self {
        Self::with_idp_backend(gate, catalog_gate, false).await
    }
    pub(crate) async fn with_idp_backend(
        gate: Gate,
        catalog_gate: Option<Gate>,
        remote: bool,
    ) -> Self {
        let directory = TestDirectory::new();
        let secret = SecretKey::generate();
        let identity = Server::bind_with_secret_key(
            presets::Minimal,
            secret.clone(),
            EndpointIdStore::default(),
        )
        .await
        .expect("Node endpoint");
        let mut config = idp_server::AppConfig {
            data_dir: directory.0.join("idp").to_string_lossy().into_owned(),
            ..Default::default()
        };
        config.oauth2.issuer = format!("https://installation-{}.test/idp", Id::now_v7());
        config.service_audience = Some("idp-services".into());
        let binding = NodeSignerBinding {
            member_id: Id::now_v7(),
            key_id: Id::now_v7(),
            endpoint_id: identity.endpoint().id().to_string(),
        };
        config.oauth2.local_signer = Some(binding.clone());
        let store = crate::support::identity::test_keyring_store();
        let private = PrivateKeyKeyringRepo::new_with_store(&config.oauth2.issuer, store.clone());
        let provisioner = idp_server::OwnerProvisioner::open_with_private_keys(&config, private)
            .await
            .expect("native owner provisioning");
        let owner = Id::now_v7();
        let service_client = Id::now_v7();
        provisioner.prepare_node_signer(&binding).unwrap_err();
        provisioner
            .prepare_fresh_setup_secret_inventory(owner, &[service_client])
            .await
            .expect("fresh exact User and service Client inventory");
        provisioner
            .prepare_setup_client_slots(&[service_client])
            .await
            .expect("complete inventory before private production");
        assert!(provisioner.prepare_setup_client_slots(&[]).await.is_err());
        provisioner
            .ensure_initial_user(owner, "administrator", "valid-password")
            .await
            .expect("real local User");
        provisioner
            .ensure_initial_user_root(owner)
            .await
            .expect("captured initial User signing key");
        provisioner
            .ensure_initial_node(&binding, owner, "API Node")
            .await
            .expect("independent locally trusted signer");
        let mut service_registration = registration(
            "storage-service",
            vec![GrantType::ClientCredentials],
            vec!["idp.token.validate".into()],
            vec![
                "idp-services".into(),
                "storage:filesystems".into(),
                "storage:databases".into(),
            ],
            TokenEndpointAuthMethod::ClientSecretPost,
        );
        service_registration.client_id = Some(service_client.to_string());
        provisioner
            .ensure_setup_infrastructure_client(service_registration.clone())
            .await
            .expect("captured least-privilege service OAuth");
        let public = provisioner
            .verify_node_signer(&binding)
            .await
            .expect("initial signer");
        drop(provisioner);
        let provisioner = idp_server::OwnerProvisioner::open(&config)
            .await
            .expect("existing native owner reopen");
        provisioner
            .prepare_setup_client_slots(&[service_client])
            .await
            .expect("retained exact inventory");
        assert!(
            provisioner
                .prepare_fresh_setup_secret_inventory(owner, &[service_client])
                .await
                .is_err()
        );
        assert_eq!(
            provisioner
                .verify_node_signer(&binding)
                .await
                .expect("retained signer"),
            public
        );
        provisioner
            .ensure_setup_infrastructure_client(service_registration)
            .await
            .expect("exact captured Client retry");
        drop(provisioner);
        let idp = Arc::new(
            Database::open(directory.0.join("idp/idp.redb")).expect("reopen native IdP owner"),
        );
        let keys = Arc::new(KeyService::new(
            DbKeyRepo::new(idp.client()),
            PrivateKeyKeyringRepo::new(&config.oauth2.issuer).expect("retained local private keys"),
            config.key_namespace.clone(),
        ));

        let clients = DbClientRepo::new(idp.client(), Arc::clone(&keys));
        let human = clients
            .create_client(registration(
                "human",
                vec![GrantType::Password, GrantType::TokenExchange],
                vec!["openid".into()],
                vec!["storage:filesystems".into(), "storage:databases".into()],
                TokenEndpointAuthMethod::ClientSecretBasic,
            ))
            .await
            .expect("native human Application client");
        let device_database = Arc::new(
            Database::open(directory.0.join("devices.redb")).expect("separate Device store"),
        );
        device_service::ofdb::up(&device_database)
            .await
            .expect("native policy schema");
        let devices = Arc::new(device_service::ofdb::DbDeviceRepo::new(
            device_database.clone().client(),
        ));
        crate::support::seed_approved_device(devices.as_ref(), "API Node", &binding.endpoint_id)
            .await;
        let runtime = idp_server::build_runtime(
            &config,
            idp.client(),
            Some(devices.clone()),
            Arc::new(
                device_service::device_identity_from_server(&identity, secret)
                    .expect("injected endpoint identity"),
            ),
            identity.clone(),
            Some(LocalPermissions::new(idp.client())),
        )
        .await
        .expect("integrated owner-local IdP runtime");
        let runtime = Arc::new(runtime);
        let control = Arc::new(
            crate::support::owner_adapters::build_control_plane(
                runtime.clone(),
                devices,
                "http://127.0.0.1:1",
                "http://127.0.0.1:1",
                &config.oauth2.issuer,
            )
            .expect("bound Device owner"),
        );
        let device = control
            .get_storage_endpoint_identity(&identity.endpoint().id().to_string())
            .await
            .expect("current Device owner");
        let mut idp_router = runtime.router();
        if let Some(gate) = catalog_gate.clone().filter(|_| remote) {
            let calls = Arc::new(AtomicUsize::new(0));
            idp_router = idp_router.layer(axum::middleware::from_fn(
                move |request: axum::extract::Request, next: axum::middleware::Next| {
                    let calls = calls.clone();
                    let gate = gate.clone();
                    async move {
                        if request.uri().path() == "/oauth2/introspect"
                            && calls.fetch_add(1, Ordering::SeqCst) == 1
                        {
                            gate.pause().await;
                        }
                        next.run(request).await
                    }
                },
            ));
        }
        let idp_listener = Listener::start(idp_router).await;
        let client = if remote {
            IdpClient::new(
                &idp_listener.base,
                &service_client.to_string(),
                "storage-service-secret",
                &config.oauth2.issuer,
                "idp-services",
            )
            .expect("independent HTTPS-capable IdP client")
        } else if let Some(gate) = catalog_gate {
            let inspect = Arc::clone(&runtime);
            let calls = Arc::new(AtomicUsize::new(0));
            IdpClient::local(move |token| {
                let runtime = Arc::clone(&inspect);
                let gate = gate.clone();
                let calls = Arc::clone(&calls);
                async move {
                    if calls.fetch_add(1, Ordering::SeqCst) == 1 {
                        gate.pause().await;
                    }
                    runtime
                        .authorize_storage_bearer(&token)
                        .await
                        .map_err(crate::support::owner_adapters::storage_introspection_error)
                }
            })
        } else {
            crate::support::owner_adapters::local_storage_idp_client(Arc::clone(&runtime))
        };
        let replica_root = directory.0.join("replicas");
        std::fs::create_dir(&replica_root).expect("test Replica root");
        let files = Arc::new(
            ScopedFileSystemRuntime::new(
                directory.0.join("files"),
                &replica_root.clone(),
                identity.endpoint().id(),
            )
            .expect("native filesystems"),
        );
        let databases = Arc::new(
            DatabaseRuntime::new(&directory.0.join("databases"), &replica_root)
                .expect("native databases"),
        );
        let scope = StorageNamespace {
            user_sub: owner.to_string(),
            application_id: human.application_id,
        };
        let resource = files
            .create_resource(&scope, None)
            .await
            .expect("real resource")
            .id;
        let actual = scoped_file_system_socket_authorizer(
            client.clone(),
            files.clone(),
            Some(databases.clone()),
        );
        let gated = storage_router(Arc::new(GatedAuthorizer { actual, gate }));
        let router = resource_router(
            RouterState::new("https://storage.test", identity.endpoint().id().to_string())
                .with_idp_client(client.clone()),
            Some(databases.clone()),
            Some(files.clone()),
        )
        .nest("/gated", gated);
        let storage_listener = Listener::start(router).await;
        Self {
            control,
            issuer: config.oauth2.issuer,
            binding,
            keys,
            idp,
            devices: device_database,
            clients,
            device,
            owner,
            scope,
            resource,
            files,
            databases,
            client,
            http: reqwest::Client::new(),
            identity,
            idp_listener,
            storage_listener,
            _directory: directory,
        }
    }
    pub(crate) async fn token(
        &self,
        resource: &str,
        actions: Vec<StorageAuthorizationAction>,
    ) -> String {
        self.token_for_client(resource, actions, "human").await
    }

    pub(crate) async fn token_for_client(
        &self,
        resource: &str,
        actions: Vec<StorageAuthorizationAction>,
        client_id: &str,
    ) -> String {
        self.token_for_user(resource, actions, client_id, "administrator")
            .await
    }

    pub(crate) async fn token_for_user(
        &self,
        resource: &str,
        actions: Vec<StorageAuthorizationAction>,
        client_id: &str,
        username: &str,
    ) -> String {
        let url = format!("{}/oauth2/token", self.idp_listener.base);
        let response = self
            .http
            .post(&url)
            .basic_auth(client_id, Some(format!("{client_id}-secret")))
            .form(&[
                ("grant_type", "password"),
                ("client_id", client_id),
                ("username", username),
                ("password", "valid-password"),
                ("scope", "openid"),
            ])
            .send()
            .await
            .expect("local password token request");
        let status = response.status();
        let body = response.text().await.expect("token body");
        assert!(status.is_success(), "native User token: {status} {body}");
        let subject: TokenResponse = serde_json::from_str(&body).expect("User token response");
        let details =
            serde_json::to_string(&[AuthorizationDetail::Storage(StorageAuthorizationDetail {
                actions,
            })])
            .expect("exact actions");
        let response = self
            .http
            .post(url)
            .basic_auth(client_id, Some(format!("{client_id}-secret")))
            .form(&[
                (
                    "grant_type",
                    "urn:ietf:params:oauth:grant-type:token-exchange",
                ),
                ("subject_token", &subject.access_token.0),
                (
                    "subject_token_type",
                    "urn:ietf:params:oauth:token-type:access_token",
                ),
                ("resource", resource),
                ("authorization_details", &details),
            ])
            .send()
            .await
            .expect("native local exchange");
        let status = response.status();
        let body = response.text().await.expect("exchange body");
        assert!(status.is_success(), "native storage token: {status} {body}");
        serde_json::from_str::<TokenResponse>(&body)
            .expect("Storage token response")
            .access_token
            .0
    }
    pub(crate) fn socket_url(&self, token: &str, gated: bool) -> String {
        let mut url = reqwest::Url::parse(&self.storage_listener.base.replace("http:", "ws:"))
            .expect("WebSocket URL");
        url.set_path(if gated { "/gated/storage" } else { "/storage" });
        url.query_pairs_mut()
            .append_pair("access_token", token)
            .append_pair("filesystem_id", &self.resource.as_uuid().to_string());
        url.to_string()
    }
    pub(crate) async fn socket(&self, token: &str, gated: bool) -> Socket {
        tokio_tungstenite::connect_async(self.socket_url(token, gated))
            .await
            .expect("real authorized WebSocket upgrade")
            .0
    }
    pub(crate) async fn file(&self) -> Arc<FileSystem<iroh::EndpointId>> {
        self.files
            .open_resource(&self.scope, self.resource)
            .await
            .expect("public local resource observation")
    }
    pub(crate) async fn withdraw_issuer_key(&self) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("valid test clock")
            .as_secs() as i64;
        idp_service::ofdb::DbIssuerKeyRepo::new(self.idp.client())
            .withdraw(&self.issuer, self.binding.key_id, now)
            .await
            .expect("learn issuer key withdrawal");
    }
    pub(crate) async fn request(
        &self,
        method: reqwest::Method,
        path: &str,
        token: &str,
    ) -> reqwest::Response {
        self.http
            .request(method, format!("{}{path}", self.storage_listener.base))
            .bearer_auth(token)
            .json(&serde_json::json!({"name": "non-unique name"}))
            .send()
            .await
            .expect("native Storage API request")
    }
    pub(crate) async fn stop(mut self) {
        self.storage_listener.stop().await;
        self.idp_listener.stop().await;
        self.identity.endpoint().close().await;
    }
}

pub struct GatedAuthorizer<A> {
    actual: A,
    gate: Gate,
}
pub struct GatedSession<S> {
    actual: S,
    gate: Gate,
}
impl<A: StorageSocketAuthorizer> StorageSocketAuthorizer for GatedAuthorizer<A> {
    type Session = GatedSession<A::Session>;
    async fn authorize(
        &self,
        token: String,
        resource: String,
    ) -> Result<StorageSocketAccess<Self::Session>, StorageSocketAuthorizationError> {
        let access = self.actual.authorize(token, resource).await?;
        Ok(StorageSocketAccess {
            subject: access.subject,
            application_id: access.application_id,
            read: access.read,
            write: access.write,
            expires_at: access.expires_at,
            session: GatedSession {
                actual: access.session,
                gate: self.gate.clone(),
            },
        })
    }
}
impl<S: StorageSession> StorageSession for GatedSession<S> {
    async fn execute_session(&self, request: StorageRequest) -> StorageResponse {
        let result = self.actual.execute_session(request).await;
        self.gate.pause().await;
        result
    }
}
pub async fn send(socket: &mut Socket, request: StorageRequest) {
    socket
        .send(Message::Text(
            serde_json::to_string(&request).expect("request").into(),
        ))
        .await
        .expect("send established socket request");
}
pub async fn response(socket: &mut Socket) -> StorageResponse {
    let message = socket
        .next()
        .await
        .expect("socket response")
        .expect("valid response frame");
    serde_json::from_str(message.to_text().expect("text response")).expect("resource response")
}
pub async fn assert_no_response(socket: &mut Socket) {
    while let Some(message) = socket.next().await {
        match message {
            Ok(Message::Text(_) | Message::Binary(_)) => {
                panic!("learned denial must prevent resource response transmission: {message:?}");
            }
            Ok(Message::Close(_)) | Err(_) => return,
            Ok(_) => {}
        }
    }
}
