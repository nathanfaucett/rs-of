use std::{
    collections::BTreeMap,
    env, fs,
    io::stdin,
    net::{SocketAddr, TcpListener},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

use db::Database;
use idp_server::{AppConfig, SIGNING_SECRET, SigningDeployment, rewrap_signing_keys};
use idp_service::{
    ofdb::{DbApplicationRepo, DbClientRepo, DbKeyRepo},
    repo::{ApplicationRepo, ClientRepo, KeyService},
};
use iroh::SecretKey;
use ofdb_sql::Value as SqlValue;
use reqwest::StatusCode;
use serde_json::{Value, json};
use tokio::{net::TcpStream, time::sleep};

use super::{
    PROCESS, executable,
    node::{Credentials, Node, provision},
    signed_in::{Browser, SqlSocket, exchange, file_replica},
    support::identity::{PermissionFixture, seed_idp_with_config, seed_permissions_at, user_token},
};
use of_model::{
    id::Id,
    idp::contract::{TokenEndpointAuthMethod, grant_type::GrantType},
};
use setup::operator_login_registration;

const SERVICES: [&str; 4] = ["idp", "management", "device", "storage"];
const AUDIENCES: [&str; 3] = ["storage:databases", "storage:filesystems", "storage:sync"];
const LOGIN_CLIENT: Id = Id::from_u128(7);
const BYTES: &[u8] = b"kept on the Node";

struct Service(Child);

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The origins that a real browser uses. An ingress forwards them to the services.
struct Public {
    services: String,
    ui: String,
}

/// The services of one Installation. Nothing in here belongs to a Node.
struct Deployment {
    root: PathBuf,
    public: Option<Public>,
    credentials: Credentials,
    addresses: BTreeMap<&'static str, SocketAddr>,
    http: reqwest::Client,
    running: BTreeMap<&'static str, Service>,
}

impl Deployment {
    fn new(root: &Path, public: Option<Public>) -> Self {
        let directory = |name: &str| {
            let path = root.join(name);
            fs::create_dir(&path).expect("directory");
            path
        };
        let credentials = Credentials::issue(&directory("credentials"));
        directory("config");
        // The services start here. Anything that they write to disk shows up.
        directory("empty");
        Self {
            root: root.to_owned(),
            public,
            credentials,
            addresses: SERVICES.map(|name| (name, free())).into(),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(60))
                .build()
                .expect("HTTP client"),
            running: BTreeMap::new(),
        }
    }

    fn origin(&self, service: &str) -> String {
        format!("http://{}", self.addresses[service])
    }

    /// The address of one API as its callers outside the deployment see it.
    fn api(&self, service: &str) -> String {
        let origin = self.public.as_ref().map(|public| public.services.clone());
        format!(
            "{}/{service}",
            origin.unwrap_or_else(|| self.origin(service))
        )
    }

    fn issuer(&self) -> String {
        self.api("idp")
    }

    fn device_api(&self) -> String {
        self.api("device")
    }

    /// The sign-in page asks for the public address of the `IdP`.
    fn idp_audience(&self) -> String {
        if self.public.is_some() {
            self.issuer()
        } else {
            "idp-services".into()
        }
    }

    fn secret(&self) -> PathBuf {
        self.root.join("credentials").join(SIGNING_SECRET)
    }

    fn config_file(&self, service: &str) -> PathBuf {
        self.root
            .join("config")
            .join(service)
            .with_extension("yaml")
    }

    /// Writes the configuration of every service. Only `node` says where the data is.
    fn use_node(&self, node: SocketAddr) {
        let (issuer, management) = (self.issuer(), self.origin("management"));
        let idp = format!("{}/idp", self.origin("idp"));
        let ui = self.public.as_ref().map_or(&issuer, |public| &public.ui);
        for (service, mut config) in [
            (
                "idp",
                json!({
                    "api_public_uri": issuer,
                    "ui_public_uri": ui,
                    "oauth2": { "issuer": issuer },
                    "service_audience": self.idp_audience(),
                    "signing_secret": self.secret(),
                    "management_permissions": {
                        "api_base_uri": format!("{management}/management"),
                        "client_id": "idp-evaluator",
                        "client_secret": "idp-evaluator-secret",
                    },
                }),
            ),
            (
                "management",
                json!({
                    "api_public_uri": self.api("management"),
                    "idp_api_base": idp,
                    "expected_issuer": issuer,
                    "idp_permission_evaluator_client_id": "idp-evaluator",
                    "device_permission_evaluator_client_id": "device-evaluator",
                }),
            ),
            (
                "device",
                json!({
                    "api_public_uri": self.device_api(),
                    "idp_api_base": idp,
                    "expected_issuer": issuer,
                    "storage_api_base": self.origin("storage"),
                    "management_permissions": {
                        "api_base_uri": format!("{management}/management"),
                        "client_id": "device-evaluator",
                    },
                }),
            ),
            (
                "storage",
                json!({
                    "api_public_uri": self.origin("storage"),
                    "idp_api_base_uri": idp,
                    "idp_issuer_uri": issuer,
                    "idp_service_audience": self.idp_audience(),
                    "idp_oauth_client_id": "storage-idp",
                    "idp_oauth_client_secret": "storage-idp-secret",
                }),
            ),
        ] {
            config["server"] = json!({
                "host": "127.0.0.1",
                "port": self.addresses[service].port(),
                "prefix": format!("/{service}"),
            });
            config["data_dir"] = json!(self.root.join("empty/data"));
            config["node"] = serde_json::to_value(self.credentials.connection(service, node))
                .expect("Node connection");
            fs::write(self.config_file(service), config.to_string()).expect("configuration");
        }
    }

    /// Starts new processes. They find no state of earlier ones on disk.
    async fn start(&mut self) {
        for service in SERVICES {
            self.start_service(service).await;
        }
    }

    async fn start_service(&mut self, service: &'static str) {
        let log = fs::File::create(self.root.join(format!("{service}.log"))).expect("log");
        let mut command = Command::new(executable());
        for (key, _) in env::vars_os() {
            if ["SERVER_", "LIDP_", "STORAGE_"]
                .iter()
                .any(|prefix| key.to_string_lossy().starts_with(prefix))
            {
                command.env_remove(key);
            }
        }
        command
            .arg("--config")
            .arg(self.config_file(service))
            .arg("serve")
            .env(PROCESS, service)
            .env("SERVER_IDP_OAUTH_CLIENT_ID", "management-idp")
            .env("SERVER_IDP_OAUTH_CLIENT_SECRET", "management-idp-secret")
            .env("SERVER_IDP_SERVICE_AUDIENCE", self.idp_audience())
            .env(
                "SERVER_MANAGEMENT_PERMISSIONS__CLIENT_SECRET",
                "device-evaluator-secret",
            )
            .env_remove("PORT")
            .env_remove("PUBLIC_BASE_URL")
            .current_dir(self.root.join("empty"))
            .stdin(Stdio::null())
            .stdout(log.try_clone().expect("log"))
            .stderr(log);
        let process = Service(command.spawn().expect("start service"));
        self.running.insert(service, process);
        self.ready(service).await;
    }

    async fn ready(&mut self, service: &'static str) {
        let deadline = Instant::now() + Duration::from_secs(120);
        while TcpStream::connect(self.addresses[service]).await.is_err() {
            let process = self.running.get_mut(service).expect("running service");
            let exited = process.0.try_wait().expect("process status");
            assert!(
                exited.is_none() && Instant::now() < deadline,
                "{service} did not start: {}",
                fs::read_to_string(self.root.join(format!("{service}.log"))).expect("log")
            );
            sleep(Duration::from_millis(50)).await;
        }
    }

    fn stop(&mut self) {
        self.running.clear();
        let written = fs::read_dir(self.root.join("empty"))
            .expect("working directory")
            .count();
        assert_eq!(written, 0, "a service wrote local state");
    }

    async fn sign_in(&self, user: &str) -> Browser {
        let form = json!({
            "grant_type": "password", "client_id": "human-client", "username": user,
            "password": "user-password", "scope": "openid",
        });
        let subject = self.token(&form).await;
        let mut tokens = Vec::new();
        for audience in AUDIENCES {
            let form = json!({
                "grant_type": "urn:ietf:params:oauth:grant-type:token-exchange",
                "subject_token": subject,
                "subject_token_type": "urn:ietf:params:oauth:token-type:access_token",
                "resource": audience,
                "authorization_details": r#"[{"type":"storage","actions":["read","write"]}]"#,
            });
            tokens.push(self.token(&form).await);
        }
        let [databases, files, sync] = tokens.try_into().expect("one token per audience");
        Browser {
            http: self.http.clone(),
            storage: self.origin("storage"),
            databases,
            files,
            sync,
        }
    }

    async fn token(&self, form: &Value) -> String {
        let response = self
            .http
            .post(format!("{}/oauth2/token", self.issuer()))
            .basic_auth("human-client", Some("human-secret"))
            .form(form)
            .send()
            .await
            .expect("token request");
        let status = response.status();
        let body = response.text().await.expect("token response");
        assert_eq!(status, StatusCode::OK, "{body}");
        serde_json::from_str::<Value>(&body).expect("token")["access_token"]
            .as_str()
            .expect("access token")
            .to_owned()
    }

    /// Sends one administration request and returns its status.
    async fn admin(
        &self,
        method: &str,
        url: &str,
        token: &str,
        body: &Value,
    ) -> (StatusCode, Value) {
        let response = self
            .http
            .request(method.parse().expect("method"), url)
            .bearer_auth(token)
            .json(body)
            .send()
            .await
            .expect("administration request");
        let status = response.status();
        let body = response.text().await.expect("response");
        (
            status,
            serde_json::from_str(&body).unwrap_or_else(|_| json!(body)),
        )
    }

    /// Storage still answers while only the `IdP` is down.
    async fn check_idp_outage(&mut self, owner: &Browser, database: Id) {
        let open = owner.attach(database, true).await.expect("open sync");
        self.running.remove("idp");
        assert_outage(open).await;
        let (status, _) = owner.sql(database, "SELECT name FROM notes").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        self.start_service("idp").await;
        assert_eq!(owner.names(database).await, NAMES);
        let laptop = replica("laptop").await;
        owner
            .sync_database(database, &laptop)
            .await
            .expect("the same sign-in works after the outage");
    }

    /// A new issuer key ends every earlier sign-in at once. No service keeps the old key.
    async fn check_key_rotation(&self, owner: &Browser, database: Id, fixture: &PermissionFixture) {
        let base = self.origin("idp");
        let api = self.device_api();
        let management = management_service::MANAGEMENT_APPLICATION_URI;
        let session = user_token(&self.http, &base, "administrator", "idp-services").await;
        let old = [
            (
                format!("{}/userinfo", self.issuer()),
                user_token(&self.http, &base, "administrator", "idp-services").await,
            ),
            (
                format!(
                    "{}/applications/{}/permissions",
                    self.api("management"),
                    fixture.application_id
                ),
                user_token(&self.http, &base, "administrator", management).await,
            ),
            (
                format!("{api}/devices"),
                user_token(&self.http, &base, "administrator", &api).await,
            ),
        ];
        for (url, token) in &old {
            let (status, body) = self.admin("GET", url, token, &Value::Null).await;
            assert_eq!(status, StatusCode::OK, "{url}: {body}");
        }
        let open = owner.attach(database, true).await.expect("open sync");
        let rotate = format!("{}/issuer-keys/rotate", self.issuer());
        let (status, body) = self.admin("POST", &rotate, &session, &Value::Null).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        for (url, token) in &old {
            let (status, body) = self.admin("GET", url, token, &Value::Null).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{url}: {body}");
        }
        let read = "SELECT name FROM notes";
        assert_eq!(owner.sql(database, read).await.0, StatusCode::UNAUTHORIZED);
        assert!(owner.attach(database, false).await.is_none());
        let stopped = exchange(&replica("old key").await, open)
            .await
            .expect_err("the open sync ends with the old key");
        // Public v1 tags: Abort=4, Unauthorized=0.
        assert!(stopped.contains("[4, 0]"), "{stopped}");
        let owner = self.sign_in("administrator").await;
        assert_eq!(owner.names(database).await, NAMES);
    }

    /// Requests tokens from the `IdP` as the login Client of a User.
    async fn grant(&self, form: &Value) -> (StatusCode, Value) {
        let response = self
            .http
            .post(format!("{}/oauth2/token", self.issuer()))
            .basic_auth("human-client", Some("human-secret"))
            .form(form)
            .send()
            .await
            .expect("token request");
        let status = response.status();
        let body = response.text().await.expect("token response");
        (
            status,
            serde_json::from_str(&body).unwrap_or_else(|_| json!(body)),
        )
    }

    async fn user_info(&self, token: &str) -> StatusCode {
        let url = format!("{}/userinfo", self.issuer());
        self.admin("GET", &url, token, &Value::Null).await.0
    }

    /// Signs in once and returns the refresh token of this login.
    async fn login(&self) -> String {
        let (status, tokens) = self
            .grant(&json!({
                "grant_type": "password", "client_id": "human-client", "username": "administrator",
                "password": "user-password", "scope": "openid",
            }))
            .await;
        assert_eq!(status, StatusCode::OK, "{tokens}");
        refresh_token(&tokens)
    }

    async fn refresh(&self, token: &str) -> (StatusCode, Value) {
        let form = json!({
            "grant_type": "refresh_token", "client_id": "human-client", "refresh_token": token,
        });
        self.grant(&form).await
    }

    async fn revoke(&self, token: &str) {
        let response = self
            .http
            .post(format!("{}/oauth2/revoke", self.issuer()))
            .basic_auth("human-client", Some("human-secret"))
            .form(&json!({ "token": token }))
            .send()
            .await
            .expect("revocation");
        assert_eq!(response.status(), StatusCode::OK);
    }

    /// Adds a Node without a rule, and waits until the operator sees that it holds all accounts.
    async fn add_node(&self, root: &Path) -> Node {
        let api = self.device_api();
        let devices = format!("{api}/devices");
        let token = user_token(&self.http, &self.origin("idp"), "administrator", &api).await;
        let (status, invitation) = self.admin("POST", &devices, &token, &Value::Null).await;
        assert_eq!(status, StatusCode::OK, "{invitation}");
        let id = invitation["id"].as_str().expect("invitation ID");
        let mut joining = super::node_command()
            .arg("join")
            .arg(root)
            .arg(invitation["invitation"].as_str().expect("invitation"))
            .arg("Second server")
            .stdout(Stdio::null())
            .spawn()
            .expect("join");
        let find = async |kind: &str| {
            let (_, list) = self.admin("GET", &devices, &token, &Value::Null).await;
            let mut found = list[kind].as_array().expect("list").iter();
            found
                .find(|entry| entry["id"] == id)
                .cloned()
                .unwrap_or_default()
        };
        let deadline = Instant::now() + Duration::from_secs(60);
        let key = loop {
            let open = find("invitations").await;
            if open["request"].is_object() {
                break open["request"]["publicKey"].clone();
            }
            assert!(Instant::now() < deadline, "the Node did not ask to join");
            sleep(Duration::from_millis(100)).await;
        };
        let confirmed = json!({
            "publicKey": key, "rule": { "applications": [], "users": [] },
        });
        let (status, body) = self
            .admin(
                "POST",
                &format!("{devices}/{id}/confirm"),
                &token,
                &confirmed,
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        assert!(joining.wait().expect("join").success());
        let node = Node::start(root);
        let deadline = Instant::now() + Duration::from_secs(60);
        while find("devices").await["hasCurrentAccounts"] != true {
            assert!(Instant::now() < deadline, "the accounts did not arrive");
            sleep(Duration::from_millis(100)).await;
        }
        node
    }

    /// Returns the ID of the Node that holds the group.
    async fn check_group(&self, nodes: usize) -> Value {
        let base = self.origin("idp");
        let api = self.device_api();
        let devices = format!("{api}/devices");
        let administrator = user_token(&self.http, &base, "administrator", &api).await;
        let other = user_token(&self.http, &base, "unassigned", &api).await;
        for method in ["GET", "POST"] {
            let (status, _) = self.admin(method, &devices, &other, &Value::Null).await;
            assert_eq!(status, StatusCode::FORBIDDEN);
        }
        let (status, invitation) = self
            .admin("POST", &devices, &administrator, &Value::Null)
            .await;
        assert_eq!(status, StatusCode::OK, "{invitation}");
        let (status, mut list) = self
            .admin("GET", &devices, &administrator, &Value::Null)
            .await;
        assert_eq!(status, StatusCode::OK, "{list}");
        assert_eq!(list["devices"].as_array().map(Vec::len), Some(nodes));
        assert_eq!(list["devices"][0]["servicesNode"], true);
        assert!(
            list["invitations"]
                .as_array()
                .is_some_and(|open| open.iter().any(|open| open["id"] == invitation["id"]))
        );
        list["devices"][0]["id"].take()
    }

    /// Management changes its policy store. The `IdP` must enforce the change at once.
    async fn check_policy(&self, fixture: &PermissionFixture) {
        let base = self.origin("idp");
        let management = management_service::MANAGEMENT_APPLICATION_URI;
        let actor = user_token(&self.http, &base, "administrator", management).await;
        let subject = user_token(&self.http, &base, "unassigned", "idp-services").await;
        let registration = format!("{}/oauth2/register/human-client", self.issuer());
        let read = || self.admin("GET", &registration, &subject, &Value::Null);
        assert_eq!(read().await.0, StatusCode::FORBIDDEN);
        let assignment = format!(
            "{}/management/applications/{}/users/{}/roles/{}",
            self.origin("management"),
            fixture.application_id,
            fixture.unassigned_user,
            fixture.application_role,
        );
        let (status, body) = self.admin("POST", &assignment, &actor, &Value::Null).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, body) = read().await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, body) = self
            .admin("DELETE", &assignment, &actor, &Value::Null)
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(read().await.0, StatusCode::FORBIDDEN);
    }
}

/// Storage must apply nothing and must not call an outage a rejection.
async fn assert_outage(open: SqlSocket) {
    let stopped = exchange(&replica("outage").await, open)
        .await
        .expect_err("no sync during an outage");
    // Public v1 tags: Abort=4, BackendUnavailable=1.
    assert!(stopped.contains("[4, 1]"), "{stopped}");
}

fn free() -> SocketAddr {
    TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("free address")
}

/// Sets up accounts and policy without a Node, then moves the stopped deployment to one.
async fn move_to_node(deployment: &Deployment, node: &Path) -> PermissionFixture {
    let source = deployment.root.join("source");
    fs::create_dir(&source).expect("source");
    let mut config = AppConfig {
        data_dir: source.join("idp").to_string_lossy().into_owned(),
        ..Default::default()
    };
    config.oauth2.issuer = deployment.issuer();
    let mut fixture =
        seed_idp_with_config(&config, &SecretKey::generate().public().to_string()).await;
    let accounts = source.join("idp/idp.redb");
    allow_audiences(deployment, &accounts, &config).await;
    add_login_client(deployment, &accounts, &config).await;
    seed_permissions_at(&accounts, &mut fixture).await;
    let services = node.join("services");
    fs::create_dir(&services).expect("service stores");
    for (from, to) in [
        ("idp.redb", "identity.redb"),
        ("idp.redb", "policy.redb"),
        ("idp-keys.redb", "signing-keys.redb"),
    ] {
        let to = services.join(to);
        fs::copy(source.join("idp").join(from), &to).expect("move store");
        fs::set_permissions(to, fs::Permissions::from_mode(0o600)).expect("private store");
    }
    fs::rename(source.join("idp").join(SIGNING_SECRET), deployment.secret())
        .expect("keep the signing secret with the services");
    fs::remove_dir_all(source).expect("retire the old deployment");
    fixture
}

/// Adds the Client of the sign-in page, which setup creates in a real deployment.
async fn add_login_client(deployment: &Deployment, accounts: &Path, config: &AppConfig) {
    let database = Database::open(accounts).expect("accounts");
    let login = operator_login_registration(
        LOGIN_CLIENT,
        &deployment.issuer(),
        &deployment.device_api(),
        &deployment.api("storage"),
    );
    DbApplicationRepo::new(database.client())
        .create_application("Management".into(), login.application.uri.clone(), None)
        .await
        .expect("Management Application");
    clients(&database, config)
        .create_client(login)
        .await
        .expect("login Client");
}

fn clients(database: &Database, config: &AppConfig) -> DbClientRepo {
    let keys = KeyService::new(
        DbKeyRepo::new(database.client()),
        idp_server::private_key_repo(config).expect("issuer keys"),
        config.key_namespace.clone(),
    );
    DbClientRepo::new(database.client(), Arc::new(keys))
}

async fn allow_audiences(deployment: &Deployment, accounts: &Path, config: &AppConfig) {
    let database = Database::open(accounts).expect("accounts");
    let clients = clients(&database, config);
    for name in [
        "human-client",
        "storage-idp",
        "management-idp",
        "idp-evaluator",
    ] {
        let mut client = clients
            .find_client_by_client_id(name)
            .await
            .expect("read Client")
            .expect("fixture Client");
        match name {
            "idp-evaluator" => {
                client.token_endpoint_auth_method = TokenEndpointAuthMethod::ClientSecretBasic;
            }
            "management-idp" => {}
            _ => {
                client
                    .allowed_audiences
                    .extend(AUDIENCES.map(str::to_owned));
                if name == "human-client" {
                    client.allowed_grant_types.push(GrantType::RefreshToken);
                }
            }
        }
        client
            .allowed_audiences
            .extend([deployment.issuer(), deployment.device_api()]);
        clients
            .update_client(client, None)
            .await
            .expect("update Client");
    }
}

fn refresh_token(tokens: &Value) -> String {
    let token = tokens["refresh_token"].as_str();
    token.expect("refresh token").to_owned()
}

/// The `data-node status` command, which works when no service runs.
fn assert_same_accounts(node: &Path) {
    let status = data_node::status(node).expect("status");
    assert!(status.contains("the same accounts and keys"), "{status}");
}

fn contains(directory: &Path, secret: &[u8]) -> bool {
    fs::read_dir(directory).expect("directory").any(|entry| {
        let entry = entry.expect("entry");
        if entry.file_type().expect("type").is_dir() {
            return contains(&entry.path(), secret);
        }
        fs::read(entry.path())
            .expect("file")
            .windows(secret.len())
            .any(|window| window == secret)
    })
}

/// A local SQL Replica with one row, like a browser that wrote while it was offline.
async fn replica(name: &str) -> Database {
    let replica = Database::in_memory();
    for sql in [
        "CREATE TABLE notes (name TEXT PRIMARY KEY)",
        &format!("INSERT INTO notes (name) VALUES ('{name}')"),
    ] {
        replica
            .client()
            .execute_sql(sql, None)
            .await
            .expect("local write");
    }
    replica
}

#[allow(clippy::too_many_lines, reason = "one deployment history")]
pub async fn services_keep_their_data_on_a_node() {
    let directory = tempfile::tempdir().expect("test root");
    let root = directory.path();
    let mut deployment = Deployment::new(root, None);
    let first = root.join("node");
    let address = provision(&first, &deployment.credentials).await;
    let fixture = move_to_node(&deployment, &first).await;
    let node = Node::start(&first);
    deployment.use_node(address);
    deployment.start().await;

    deployment.check_policy(&fixture).await;
    let member_id = deployment.check_group(1).await;
    let owner = deployment.sign_in("administrator").await;
    let member = deployment.sign_in("unassigned").await;

    // SQL: two local Replicas converge through Storage, and the API sees the same rows.
    let database = owner.create_database("notes").await;
    let laptop = replica("laptop").await;
    owner
        .sync_database(database, &laptop)
        .await
        .expect("SQL sync");
    assert_eq!(owner.names(database).await, ["laptop"]);
    let (status, body) = owner
        .sql(database, "INSERT INTO notes (name) VALUES ('api')")
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    owner
        .sync_database(database, &laptop)
        .await
        .expect("incremental SQL sync");
    assert_eq!(local_names(&laptop).await, ["api", "laptop"]);

    check_grants(&owner, &member, database, &fixture).await;

    deployment.check_idp_outage(&owner, database).await;

    // File System: one Replica uploads, and an empty one restores the bytes.
    let files = owner.create_file_system("Pictures").await;
    let desktop = file_replica(root.join("desktop")).await;
    desktop
        .client()
        .write("photo", BYTES)
        .await
        .expect("local file");
    owner.upload(files, &desktop, "photo").await;
    let phone = file_replica(root.join("phone")).await;
    assert_eq!(
        owner
            .download(files, &phone, "photo")
            .await
            .expect("restore"),
        BYTES
    );
    owner
        .download(files, &phone, "missing")
        .await
        .expect_err("no such content");

    // New processes with the same configuration keep everything, including open sign-ins.
    deployment.stop();
    deployment.start().await;
    assert_eq!(owner.names(database).await, NAMES);

    // The Node never gets the signing secret. A new secret keeps the issuer key.
    deployment.stop();
    let old = fs::read(deployment.secret()).expect("signing secret");
    let config = AppConfig::try_from(deployment.config_file("idp").as_path()).expect("IdP config");
    let signing = SigningDeployment::on_node(&config)
        .await
        .expect("signing stores");
    rewrap_signing_keys(&signing).expect("replace the signing secret");
    drop(signing);
    let new = fs::read(deployment.secret()).expect("signing secret");
    assert_ne!(old, new);
    deployment.start().await;
    assert_eq!(owner.names(database).await, NAMES);

    // Without its Node, a service denies. It has no other copy. A browser can retry later.
    let open = owner.attach(database, true).await.expect("open sync");
    let session = user_token(
        &deployment.http,
        &deployment.origin("idp"),
        "administrator",
        "idp-services",
    )
    .await;
    assert_eq!(deployment.user_info(&session).await, StatusCode::OK);
    assert_eq!(
        deployment.user_info("forged").await,
        StatusCode::UNAUTHORIZED
    );
    // Another Node gets a copy of everything while the services use the first one.
    let second = root.join("second-node");
    let other = deployment.add_node(&second).await;
    let [revoked, used, kept] = [
        deployment.login().await,
        deployment.login().await,
        deployment.login().await,
    ];
    deployment.revoke(&revoked).await;
    let (status, tokens) = deployment.refresh(&used).await;
    assert_eq!(status, StatusCode::OK, "{tokens}");
    let renewed = refresh_token(&tokens);
    for text in [BYTES, b"laptop"] {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !contains(&second.join("replicas"), text) {
            assert!(Instant::now() < deadline, "the Resources did not arrive");
            sleep(Duration::from_millis(200)).await;
        }
    }
    // A Node compares the accounts each second.
    sleep(Duration::from_secs(10)).await;
    assert_same_accounts(&second);
    node.stop();
    assert_eq!(
        deployment.user_info(&session).await,
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_outage(open).await;
    for secret in [&old, &new] {
        assert!(!contains(&first, secret), "signing secret on the Node");
    }
    assert!(
        contains(&first, b"administrator"),
        "the search finds stored text"
    );
    let (status, _) = owner.sql(database, "SELECT name FROM notes").await;
    assert!(!status.is_success(), "{status}");

    // The services need only the address of the other Node. They keep the signing secret.
    deployment.stop();
    fs::remove_dir_all(&first).expect("lose the first Node");
    other.stop();
    let moved = super::node::configure_services(
        &second,
        &deployment.credentials,
        free(),
        &super::node::SERVICES,
    );
    let node = Node::start(&second);
    deployment.use_node(moved);
    deployment.start().await;
    // Tokens from before the move still work, and a used or revoked login stays invalid.
    assert_eq!(owner.names(database).await, NAMES);
    assert_eq!(deployment.user_info(&session).await, StatusCode::OK);
    for invalid in [&revoked, &used] {
        let (status, body) = deployment.refresh(invalid).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    }
    for valid in [&kept, &renewed] {
        let (status, body) = deployment.refresh(valid).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    for secret in [&old, &new] {
        assert!(!contains(&second, secret), "signing secret on the Node");
    }
    deployment.check_policy(&fixture).await;
    assert_ne!(deployment.check_group(2).await, member_id);
    let owner = deployment.sign_in("administrator").await;
    owner
        .sync_database(database, &laptop)
        .await
        .expect("SQL sync with the second Node");
    assert_eq!(local_names(&laptop).await, NAMES);
    let tablet = file_replica(root.join("tablet")).await;
    assert_eq!(
        owner
            .download(files, &tablet, "photo")
            .await
            .expect("restore"),
        BYTES
    );
    deployment
        .check_key_rotation(&owner, database, &fixture)
        .await;
    deployment.stop();
    node.stop();
}

/// Runs the services and their Node for a browser test. Each line on standard input is
/// `stop SERVICE`, `start SERVICE` or the same for `node`. The end of the input ends the run.
pub async fn serve_a_browser() {
    let origin = |name| env::var(name).expect("browser origin");
    let public = Public {
        services: origin("OF_PUBLIC_ORIGIN"),
        ui: origin("OF_UI_ORIGIN"),
    };
    let directory = tempfile::tempdir().expect("deployment root");
    let mut deployment = Deployment::new(directory.path(), Some(public));
    let root = directory.path().join("node");
    let address = provision(&root, &deployment.credentials).await;
    move_to_node(&deployment, &root).await;
    let mut node = Some(Node::start(&root));
    deployment.use_node(address);
    deployment.start().await;
    println!(
        "ready {}",
        json!({ "addresses": deployment.addresses, "loginClient": LOGIN_CLIENT })
    );
    let mut line = String::new();
    while stdin().read_line(&mut line).expect("command") > 0 {
        let command = line.trim_end();
        let (action, name) = command.split_once(' ').expect("action and name");
        let service = SERVICES.into_iter().find(|service| *service == name);
        match (action, service) {
            ("stop", Some(service)) => drop(deployment.running.remove(service)),
            ("start", Some(service)) => deployment.start_service(service).await,
            ("stop", None) => node.take().expect("running Node").stop(),
            ("start", None) => node = Some(Node::start(&root)),
            _ => panic!("unknown command: {command}"),
        }
        println!("done {command}");
        line.clear();
    }
    deployment.stop();
}

/// The rows after every allowed write.
const NAMES: [&str; 3] = ["api", "laptop", "member"];

/// Storage decides what another User can do, also while a sync is open.
async fn check_grants(
    owner: &Browser,
    member: &Browser,
    database: Id,
    fixture: &PermissionFixture,
) {
    let user = fixture.unassigned_user;
    let read = "SELECT name FROM notes";
    let write = "INSERT INTO notes (name) VALUES ('denied')";
    assert_eq!(member.sql(database, read).await.0, StatusCode::NOT_FOUND);
    assert!(member.attach(database, false).await.is_none());

    owner.share(database, user, "read-only").await;
    assert_eq!(member.sql(database, read).await.0, StatusCode::OK);
    assert_eq!(member.sql(database, write).await.0, StatusCode::FORBIDDEN);
    assert!(member.attach(database, false).await.is_some());
    assert!(member.attach(database, true).await.is_none());

    owner.share(database, user, "read-write").await;
    let phone = replica("member").await;
    member
        .sync_database(database, &phone)
        .await
        .expect("shared SQL sync");
    assert_eq!(owner.names(database).await, NAMES);

    // The grant ends while an accepted sync is open. Its history must not arrive.
    let late = replica("withdrawn").await;
    let open = member.attach(database, true).await.expect("open sync");
    owner.withdraw(database, user).await;
    exchange(&late, open)
        .await
        .expect_err("a withdrawn grant ends the open sync");
    assert_eq!(owner.names(database).await, NAMES);
    assert_eq!(member.sql(database, read).await.0, StatusCode::NOT_FOUND);
}

async fn local_names(replica: &Database) -> Vec<String> {
    let result = replica
        .client()
        .execute_sql("SELECT name FROM notes ORDER BY name", None)
        .await
        .expect("local read");
    result[0]
        .rows
        .iter()
        .map(|row| match &row.values[0] {
            SqlValue::Text(name) => name.clone(),
            other => panic!("{other:?}"),
        })
        .collect()
}
