#![allow(
    clippy::absolute_paths,
    clippy::too_many_lines,
    reason = "system scenarios use generated client paths and full flows"
)]
use std::{
    fs,
    io::{Read, Write},
    net::{SocketAddr, TcpListener},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use of_device_client::{
    apis::{configuration::Configuration as DeviceConfiguration, default_api as device_api},
    models as device_models,
};
use of_idp_client::{
    apis::{
        configuration::{ApiKey, Configuration},
        default_api as idp, owner_setup_api as owner_setup,
    },
    models,
};
use of_management_client::{
    apis::{
        configuration::Configuration as ManagementConfiguration, default_api as management_api,
    },
    models::PermissionEvaluationRequest,
};
use of_storage_api_client::{apis::resources_api as storage, models::CreateResourceRequest};
use serde_json::json;

#[path = "authorization.rs"]
mod authorization;
#[path = "filesystem.rs"]
mod filesystem;
pub use authorization::denial_scenario;
#[path = "shared_sql.rs"]
mod shared_sql;
pub use shared_sql::scenario as shared_sql_scenario;

const PASSWORD: &str = "system-test-initial-password";
const NONCE: &str = "0123456789abcdef0123456789abcdef";

struct Process {
    child: Child,
    name: String,
    log: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(log) = self.log.take() {
            let _ = log.join();
        }
    }
}

struct Node {
    processes: Vec<Process>,
    commands: Vec<(String, Command)>,
    sql: Option<SocketAddr>,
    root: tempfile::TempDir,
    http: reqwest::Client,
    idp: String,
    management: String,
    device: String,
    storage: String,
    issuer: String,
    login: String,
    management_application: String,
    deleted: Vec<String>,
}

impl Drop for Node {
    fn drop(&mut self) {
        while let Some(process) = self.processes.pop() {
            drop(process);
        }
        if std::thread::panicking() {
            self.root.disable_cleanup(true);
            eprintln!(
                "private system-test failure diagnostics retained at {}",
                self.root.path().display()
            );
        }
    }
}

fn address() -> SocketAddr {
    TcpListener::bind("127.0.0.1:0")
        .expect("reserve loopback port")
        .local_addr()
        .expect("loopback address")
}

fn binaries() -> PathBuf {
    std::env::current_exe()
        .expect("test executable")
        .ancestors()
        .find(|path| {
            path.join("identity-database").is_file()
                && path.join("examples/system-test-service").is_file()
        })
        .expect("shared Cargo target profile with built system-test binaries")
        .to_owned()
}

#[test]
fn root_is_private() {
    const CHILD: &str = "OF_SYSTEM_ROOT_PERMISSIONS_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let node = Node::new();
        let mode = fs::metadata(node.root.path())
            .expect("system-test root metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "system-test root must exclude group/other");
        return;
    }

    let status = Command::new("sh")
        .arg("-c")
        .arg("umask 000; exec \"$0\" --exact create::root_is_private --nocapture")
        .arg(std::env::current_exe().expect("test executable"))
        .env(CHILD, "1")
        .status()
        .expect("run root permission regression with permissive child umask");
    assert!(status.success(), "root permission regression child failed");
}

impl Node {
    fn new() -> Self {
        let root = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .expect("private system-test root");
        let tools = root.path().join("tools");
        fs::create_dir(&tools).expect("private test tools");
        for name in ["trust", "pkexec"] {
            let file = tools.join(name);
            fs::write(&file, "#!/bin/sh\nexit 0\n").expect("mock OS trust command");
            fs::set_permissions(file, fs::Permissions::from_mode(0o700)).expect("test tool mode");
        }
        fs::create_dir(root.path().join("empty-certs")).expect("isolated native roots");
        Self {
            processes: Vec::new(),
            commands: Vec::new(),
            sql: None,
            root,
            http: client(None),
            idp: String::new(),
            management: String::new(),
            device: String::new(),
            storage: String::new(),
            issuer: String::new(),
            login: String::new(),
            management_application: String::new(),
            deleted: Vec::new(),
        }
    }

    fn start(&mut self, name: &str, executable: &Path, args: &[String], env: &[(&str, String)]) {
        assert!(
            executable.is_file(),
            "build prerequisite missing: {}",
            executable.display()
        );
        let mut command = Command::new(executable);
        command
            .args(args)
            .current_dir(self.root.path())
            .env("OF_SYSTEM_SERVICE", name)
            .env(
                "OF_SYSTEM_PROVIDER",
                self.root.path().join(format!("{name}.provider")),
            )
            .env("RUST_MIN_STACK", "67108864")
            .env("RUST_LOG", "warn,idp_server::independent_create=debug,device_server::independent_create=debug,storage_server::idp_client=debug")
            .env("SSL_CERT_FILE", self.root.path().join("roots.pem"))
            .env("SSL_CERT_DIR", self.root.path().join("empty-certs"))
            .env(
                "PATH",
                format!(
                    "{}:{}",
                    self.root.path().join("tools").display(),
                    std::env::var("PATH").expect("PATH")
                ),
            )
            .env_remove("PORTLESS_URL")
            .env_remove("PORT")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        for (key, _) in std::env::vars_os() {
            if ["SERVER_", "LIDP_", "STORAGE_", "UNIFIED_"]
                .iter()
                .any(|prefix| key.to_string_lossy().starts_with(prefix))
            {
                command.env_remove(key);
            }
        }
        for (key, value) in env {
            command.env(key, value);
        }
        self.processes
            .push(Self::spawn(name, &mut command, self.root.path()));
        self.commands.push((name.into(), command));
    }

    fn spawn(name: &str, command: &mut Command, root: &Path) -> Process {
        let mut log =
            fs::File::create(root.join(format!("{name}.log"))).expect("private child log");
        let mut child = command.spawn().expect("start production service");
        let mut stderr = child.stderr.take().expect("piped service diagnostics");
        let reader = std::thread::spawn(move || {
            let mut remaining = 16 * 1024;
            let mut buffer = [0; 1024];
            while let Ok(count) = stderr.read(&mut buffer) {
                if count == 0 {
                    break;
                }
                let kept = count.min(remaining);
                let _ = log.write_all(&buffer[..kept]);
                remaining -= kept;
            }
        });
        Process {
            child,
            name: name.into(),
            log: Some(reader),
        }
    }

    async fn restart(&mut self) {
        let bases = [self.idp.clone(), self.device.clone(), self.storage.clone()];
        let mut retained = Vec::new();
        for base in &bases {
            retained.push(
                owner_setup::owner_setup_owner_public(&self.config(base))
                    .await
                    .expect("completed owner evidence before restart"),
            );
        }
        while let Some(process) = self.processes.pop() {
            drop(process);
        }
        for i in 0..self.commands.len() {
            if self.commands[i].0 == "management" && self.sql.is_none() {
                let deadline = Instant::now() + Duration::from_secs(60);
                loop {
                    self.alive();
                    if owner_setup::owner_setup_status(&self.config(&self.idp))
                        .await
                        .is_ok_and(|s| s.ready)
                    {
                        let public = owner_setup::owner_setup_owner_public(&self.config(&self.idp))
                            .await
                            .expect("reopened local IdP evidence");
                        let facts = public.facts.expect("reopened local IdP facts");
                        if tokio::net::UnixStream::connect(
                            facts["identity_socket"]
                                .as_str()
                                .expect("retained explicit owner socket"),
                        )
                        .await
                        .is_ok()
                        {
                            break;
                        }
                    }
                    assert!(
                        Instant::now() < deadline,
                        "retained IdP socket startup timeout"
                    );
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
            let (name, command) = &mut self.commands[i];
            self.processes
                .push(Self::spawn(name, command, self.root.path()));
            if name == "identity-database" {
                let deadline = Instant::now() + Duration::from_secs(30);
                while tokio::net::TcpStream::connect(self.sql.expect("SQL address"))
                    .await
                    .is_err()
                {
                    assert!(
                        Instant::now() < deadline,
                        "retained SQL-owner startup timeout"
                    );
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        }
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            self.alive();
            let mut ready = true;
            for base in &bases {
                ready &= owner_setup::owner_setup_status(&self.config(base))
                    .await
                    .is_ok_and(|s| s.ready);
            }
            if ready {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "retained restart readiness timeout"
            );
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        for (base, before) in bases.iter().zip(retained) {
            let after = owner_setup::owner_setup_owner_public(&self.config(base))
                .await
                .expect("retained owner evidence after restart");
            assert_eq!(
                after.operation, before.operation,
                "restart retains exact owner operation"
            );
            assert_eq!(
                after.facts.as_ref().expect("reopened facts")["endpoint"],
                before.facts.as_ref().expect("completed facts")["endpoint"]
            );
        }
    }

    fn alive(&mut self) {
        for process in &mut self.processes {
            assert!(
                process.child.try_wait().expect("child status").is_none(),
                "{} exited; private diagnostics: {}",
                process.name,
                self.root.path().display()
            );
        }
    }

    fn config(&self, base: &str) -> Configuration {
        Configuration {
            client: self.http.clone(),
            base_path: base.into(),
            ..Configuration::default()
        }
    }

    fn write_config(&self, owner: &str, value: &serde_json::Value) -> String {
        let file = self.root.path().join(format!("{owner}.yaml"));
        fs::write(
            &file,
            serde_json::to_vec(&value).expect("configuration JSON is valid YAML"),
        )
        .expect("write configuration");
        file.to_string_lossy().into_owned()
    }

    async fn start_independent(&mut self, local: bool, source_roots: &[u8]) -> Vec<ApiKey> {
        let sql = address();
        self.sql = (!local).then_some(sql);
        let addrs = [address(), address(), address()];
        self.idp = format!("https://{}", addrs[0]);
        self.device = format!("https://{}/device", addrs[1]);
        self.storage = format!("https://{}/storage", addrs[2]);
        self.issuer = self.idp.clone();
        let mut roots = source_roots.to_vec();
        let mut capabilities = Vec::new();
        for ((owner, prefix), addr) in [("idp", ""), ("device", "/device"), ("storage", "/storage")]
            .into_iter()
            .zip(addrs)
        {
            let host = server_common::IndependentSetupHost::prepare(
                owner,
                &self.root.path().join(owner),
                addr,
                "https://localhost:5173",
                prefix,
                false,
            )
            .expect("prepare protected host")
            .expect("fresh owner");
            roots.extend(fs::read(host.tls().ca_path()).expect("test CA"));
            capabilities.push(capability(&host.admission_path()));
        }
        fs::write(self.root.path().join("roots.pem"), &roots).expect("isolated native CA bundle");
        self.http = client(Some(&roots));
        if !local {
            self.start(
                "identity-database",
                &binaries().join("identity-database"),
                &[
                    "--database".into(),
                    self.root
                        .path()
                        .join("identity.redb")
                        .to_string_lossy()
                        .into_owned(),
                    "--listen".into(),
                    sql.to_string(),
                ],
                &[],
            );
            let deadline = Instant::now() + Duration::from_secs(30);
            while tokio::net::TcpStream::connect(sql).await.is_err() {
                self.alive();
                assert!(Instant::now() < deadline, "SQL-owner startup timeout");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
        for (i, (owner, prefix, base)) in [
            ("idp", "", self.idp.clone()),
            ("device", "/device", self.device.clone()),
            ("storage", "/storage", self.storage.clone()),
        ]
        .into_iter()
        .enumerate()
        {
            let mut value = json!({"data_dir":self.root.path().join(owner), "log_level":"warn", "server":{"host":"127.0.0.1", "port":addrs[i].port(), "prefix":prefix, "setup_ui_origin":"https://localhost:5173"}, "api_public_uri":base});
            if owner != "storage" && !local {
                value["identity_database"] =
                    json!({"endpoint":format!("http://{sql}"), "deadline_ms":20000});
            }
            if owner == "idp" {
                value["ui_public_uri"] = json!("https://localhost:5173");
                value["password"] = json!({"memory_mib":1, "iterations":1});
            }
            let file = self.write_config(owner, &value);
            self.start(
                owner,
                &binaries().join("examples/system-test-service"),
                &["--config".into(), file, "serve".into()],
                &[],
            );
        }
        capabilities
    }

    async fn independent(&mut self) {
        self.independent_create(false).await;
    }

    async fn independent_create(&mut self, local: bool) {
        self.owner_create(local).await;
    }

    async fn owner_create(&mut self, local: bool) {
        let capabilities = self.start_independent(local, &[]).await;
        let request = models::IndependentCreateRequest::new(
            "operator".into(),
            self.device.clone(),
            self.idp.clone(),
            self.issuer.clone(),
            "System Node".into(),
            NONCE.into(),
            "create".into(),
            self.storage.clone(),
        );
        for (i, base) in [self.idp.clone(), self.device.clone(), self.storage.clone()]
            .into_iter()
            .enumerate()
        {
            let mut config = self.config(&base);
            config.api_key = Some(capabilities[i].clone());
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                self.alive();
                if let Ok(status) = owner_setup::owner_setup_status(&config).await {
                    assert!(!status.ready);
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "independent owner startup timeout"
                );
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            let mut owner_request = request.clone();
            if i == 0 {
                owner_request.password = Some(Some(PASSWORD.into()));
            }
            owner_setup::owner_setup_create(
                &config,
                owner_setup::OwnerSetupCreateParams {
                    independent_create_request: owner_request.clone(),
                },
            )
            .await
            .unwrap_or_else(|_| panic!("independent owner {i} rejected Create"));
            owner_setup::owner_setup_create(
                &config,
                owner_setup::OwnerSetupCreateParams {
                    independent_create_request: owner_request.clone(),
                },
            )
            .await
            .unwrap_or_else(|_| panic!("owner {i} exact Create retry"));
            owner_request.node = "Conflicting Node".into();
            assert!(
                matches!(owner_setup::owner_setup_create(&config, owner_setup::OwnerSetupCreateParams {
            independent_create_request: owner_request,
        }).await, Err(of_idp_client::apis::Error::ResponseError(r)) if r.status.as_u16() == 409),
                "owner {i} must reject conflicting Create"
            );
        }
        let mut evidence = Vec::new();
        for (owner, base) in [
            ("idp", self.idp.clone()),
            ("device", self.device.clone()),
            ("storage", self.storage.clone()),
        ] {
            let config = self.config(&base);
            let deadline = Instant::now() + Duration::from_secs(180);
            loop {
                self.alive();
                let observed = owner_setup::owner_setup_status(&config).await;
                if let Ok(status) = &observed
                    && status.ready
                {
                    assert_eq!(status.owners, [owner]);
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "{owner} readiness timeout: {observed:?}"
                );
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            let public = owner_setup::owner_setup_owner_public(&config)
                .await
                .expect("public correlated owner evidence");
            assert_eq!(public.owner, owner);
            assert_eq!(public.operation.operation_nonce, NONCE);
            assert_eq!(public.operation.issuer, self.issuer);
            assert_eq!(public.operation.idp, self.idp);
            assert_eq!(public.operation.device, self.device);
            assert_eq!(public.operation.storage, self.storage);
            assert_eq!(public.operation.administrator, "operator");
            assert_eq!(public.operation.node, "System Node");
            assert_eq!(public.operation.purpose, "create");
            evidence.push(public.facts.expect("current public owner facts"));
        }
        assert_eq!(evidence[0]["endpoint"], evidence[1]["endpoint"]);
        assert_eq!(evidence[1]["endpoint"], evidence[2]["endpoint"]);
        assert!(
            evidence[0]["endpoint"]
                .as_str()
                .is_some_and(|s| !s.is_empty())
        );
        self.login = evidence[0]["login_client"]
            .as_str()
            .expect("published operator Client")
            .into();
        self.management_application = evidence[0]["management_application"]
            .as_str()
            .expect("published Management Application")
            .into();
        self.start_management(None).await;
        self.management_ready().await;
    }

    async fn start_management(&mut self, authority: Option<&str>) {
        let bearer = if let Some(authority) = authority {
            authority.to_owned()
        } else {
            let login = self.login().await;
            self.exchange(&login, &self.idp, "").await
        };
        let mut config = self.config(&self.idp);
        config.bearer_access_token = Some(bearer);
        let application = models::ApplicationRegistration {
            uri: format!("{}/system-test-policy", self.idp),
            name: Some(Some("System-test policy relationship".into())),
            ..Default::default()
        };
        idp::create_application(
            &config,
            idp::CreateApplicationParams {
                application_registration: application.clone(),
            },
        )
        .await
        .unwrap_or_else(|_| panic!("ordinary relationship Application registration failed"));
        let registration = models::ClientRegistration {
            application: Box::new(application),
            client_name: "system-test Management relationship".into(),
            profile: models::ClientProfile::WebApplication,
            client_type: Some(models::ClientType::Confidential),
            allowed_grant_types: Some(vec![models::GrantType::ClientCredentials]),
            allowed_scopes: Some(vec!["idp.token.validate".into(), "idp.user.lookup".into()]),
            allowed_audiences: Some(vec![self.idp.clone(), "idp-management".into()]),
            token_endpoint_auth_method: models::TokenEndpointAuthMethod::ClientSecretPost,
            ..Default::default()
        };
        let registration = idp::register(
            &config,
            idp::RegisterParams {
                client_registration: registration,
            },
        )
        .await
        .unwrap_or_else(|_| panic!("ordinary Management service-client registration failed"));
        let addr = address();
        self.management = format!("http://{addr}/policy");
        let mut value = json!({"data_dir":self.root.path().join("management"), "server":{"host":"127.0.0.1", "port":addr.port(), "prefix":"/policy"}, "api_public_uri":self.management, "idp_api_base":self.idp, "storage_api_base":self.storage, "expected_issuer":self.issuer});
        if let Some(sql) = self.sql {
            value["identity_database"] =
                json!({"endpoint":format!("http://{sql}"), "deadline_ms":20000});
        } else {
            let public = owner_setup::owner_setup_owner_public(&self.config(&self.idp))
                .await
                .expect("local IdP public connection evidence");
            assert_eq!(public.owner, "idp");
            assert_eq!(public.operation.issuer, self.issuer);
            assert_eq!(public.operation.idp, self.idp);
            let facts = public.facts.expect("local IdP facts");
            value["identity_socket"] = json!(
                facts["identity_socket"]
                    .as_str()
                    .expect("explicit local-owner socket")
            );
            value["identity_socket_deadline_ms"] = json!(20000);
        }
        let file = self.write_config("management", &value);
        self.start(
            "management",
            &binaries().join("examples/system-test-service"),
            &["--config".into(), file, "serve".into()],
            &[
                (
                    "SERVER_IDP_OAUTH_CLIENT_ID",
                    registration
                        .client_id
                        .flatten()
                        .expect("registered Client ID"),
                ),
                (
                    "SERVER_IDP_OAUTH_CLIENT_SECRET",
                    registration
                        .client_secret
                        .flatten()
                        .expect("registered Client secret"),
                ),
                ("SERVER_IDP_SERVICE_AUDIENCE", self.idp.clone()),
            ],
        );
        self.management_ready().await;
    }

    async fn policy_permission(&self, authority: &str, subject: &str) {
        let config = of_management_client::apis::configuration::Configuration {
            client: self.http.clone(),
            base_path: self.management.clone(),
            bearer_access_token: Some(authority.into()),
            ..Default::default()
        };
        let request: of_management_client::models::PermissionEvaluationRequest = serde_json::from_value(json!({
            "requestId":"01234567-89ab-4cde-8fab-0123456789ab", "action":"devices_read", "subject":{"type":"user","id":subject}, "target":{"scope":"installation","resource":{"type":"device","id":null}}
        })).expect("generated permission request model");
        let result = management_api::evaluate_permission(
            &config,
            management_api::EvaluatePermissionParams {
                permission_evaluation_request: request.clone(),
            },
        )
        .await
        .unwrap_or_else(|error| {
            panic!(
                "authorized Management permission evaluation failed: {}",
                match error {
                    of_management_client::apis::Error::ResponseError(response) =>
                        format!("HTTP {}", response.status),
                    _ => "transport or decoding".into(),
                }
            )
        });
        assert!(result.allowed);
        assert_eq!(*result.request, request);
    }

    async fn management_ready(&mut self) {
        let config = of_management_client::apis::configuration::Configuration {
            client: self.http.clone(),
            base_path: self.management.clone(),
            ..Default::default()
        };
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            self.alive();
            if of_management_client::apis::default_api::health(&config)
                .await
                .is_ok()
            {
                break;
            }
            assert!(Instant::now() < deadline, "Management startup timeout");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn login(&self) -> String {
        self.login_response().await.access_token
    }

    async fn login_response(&self) -> models::TokenResponse {
        idp::token(
            &self.config(&self.idp),
            idp::TokenParams {
                grant_type: Some("password".into()),
                client_id: Some(self.login.clone()),
                username: Some("operator".into()),
                password: Some(PASSWORD.into()),
                scope: Some("openid".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap_or_else(|error| {
            panic!(
                "ordinary Initial Administrator login failed: {}",
                match error {
                    of_idp_client::apis::Error::ResponseError(response) =>
                        format!("HTTP {}", response.status),
                    _ => "transport or decoding".into(),
                }
            )
        })
    }

    async fn exchange(&self, token: &str, audience: &str, scope: &str) -> String {
        idp::token(&self.config(&self.idp), idp::TokenParams { grant_type:Some("urn:ietf:params:oauth:grant-type:token-exchange".into()), client_id:Some(self.login.clone()), subject_token:Some(token.into()), subject_token_type:Some(models::SubjectTokenType::UrnColonIetfColonParamsColonOauthColonTokenTypeColonAccessToken), resource:Some(audience.into()), scope:(!scope.is_empty()).then(|| scope.into()), authorization_details:audience.starts_with("storage:").then(|| r#"[{"type":"storage","actions":["read","write"]}]"#.into()), ..Default::default() }).await.unwrap_or_else(|_| panic!("ordinary User token exchange failed")).access_token
    }
}

fn capability(path: &Path) -> ApiKey {
    let state = fs::read_to_string(path).expect("protected host-management retrieval");
    ApiKey {
        prefix: Some("Setup".into()),
        key: state.lines().nth(1).expect("host capability").into(),
    }
}

fn client(roots: Option<&[u8]>) -> reqwest::Client {
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(30));
    if let Some(roots) = roots {
        builder = builder.tls_built_in_root_certs(false);
        for cert in reqwest::Certificate::from_pem_bundle(roots).expect("test CA bundle") {
            builder = builder.add_root_certificate(cert);
        }
    }
    builder.build().expect("verified bounded client")
}

pub async fn scenario() {
    create_node(false, false).await;
}

pub async fn restart_scenario() {
    create_node(true, false).await;
}

pub async fn local_restart_scenario() {
    create_node(true, true).await;
}

pub async fn shared_device_selection_blocker_scenario() {
    let mut node = Node::new();
    node.independent().await;

    let login = node.login().await;
    let mut user_config = node.config(&node.idp);
    user_config.bearer_access_token = Some(login.clone());
    let user = idp::userinfo(&user_config)
        .await
        .expect("operator User identity");
    let management_token = node.exchange(&login, "idp-management", "").await;
    let management = ManagementConfiguration {
        client: node.http.clone(),
        base_path: node.management.clone(),
        bearer_access_token: Some(management_token.clone()),
        ..Default::default()
    };
    assert_device_enrollment_permission(&management, &user.sub).await;

    let device_token = node.exchange(&login, &node.device, "").await;
    let mut device = device_config(&node);
    device.bearer_access_token = Some(device_token);
    let approved_device_id = pair_and_approve_device(&device).await;
    assert_selection_path_unavailable(
        &node,
        &login,
        &management_token,
        &user.sub,
        &approved_device_id,
    )
    .await;
}

async fn assert_device_enrollment_permission(management: &ManagementConfiguration, user_id: &str) {
    let permission: PermissionEvaluationRequest = serde_json::from_value(json!({
        "requestId":"01234567-89ab-4cde-8fab-0123456789ab",
        "action":"devices_enroll",
        "subject":{"type":"user","id":user_id},
        "target":{"scope":"installation","resource":{"type":"device","id":null}}
    }))
    .expect("generated Management permission request");
    assert!(
        management_api::evaluate_permission(
            management,
            management_api::EvaluatePermissionParams {
                permission_evaluation_request: permission,
            },
        )
        .await
        .expect("public Management Device-enrollment permission")
        .allowed
    );
}

async fn pair_and_approve_device(device: &DeviceConfiguration) -> String {
    let accepting = device_api::device(device)
        .await
        .expect("approved accepting Device");
    let secret = iroh::SecretKey::generate();
    let pending = device_api::request_pairing(
        device,
        device_api::RequestPairingParams {
            device_pairing_request: device_models::DevicePairingRequest::new(
                accepting.public_key,
                address().to_string(),
                "Paired system-test Device".into(),
                secret.public().to_string(),
            ),
        },
    )
    .await
    .expect("public Device pairing request");
    assert_eq!(pending.state, device_models::DeviceState::Pending);
    let proof = device_api::pairing_approval_payload(
        device,
        device_api::PairingApprovalPayloadParams {
            device_id: pending.id.clone(),
        },
    )
    .await
    .expect("public Device pairing proof payload");
    let signature = URL_SAFE_NO_PAD.encode(secret.sign(proof.payload.as_bytes()).to_bytes());
    let approved = device_api::approve_pairing(
        device,
        device_api::ApprovePairingParams {
            device_id: pending.id,
            device_pairing_approval_request: device_models::DevicePairingApprovalRequest {
                signature,
            },
        },
    )
    .await
    .expect("public Device pairing approval");
    assert_eq!(approved.public_key, secret.public().to_string());
    assert_eq!(approved.state, device_models::DeviceState::Approved);
    assert_eq!(
        device_api::list_devices(device)
            .await
            .expect("approved Installation Devices")
            .len(),
        2
    );
    approved.id
}

async fn assert_selection_path_unavailable(
    node: &Node,
    login_token: &str,
    management_token: &str,
    user_id: &str,
    device_id: &str,
) {
    let storage_token = node.exchange(login_token, "storage:databases", "").await;
    let resource = node
        .http
        .post(format!("{}/databases/ensure", node.storage))
        .bearer_auth(storage_token)
        .json(&json!({
            "creationKey":"shared-installation-selection",
            "name":"Shared Installation SQL"
        }))
        .send()
        .await
        .expect("public Storage SQL Resource creation");
    assert!(
        resource.status().is_success(),
        "SQL Resource: {}",
        resource.status()
    );
    let resource: serde_json::Value = resource.json().await.expect("SQL Resource response");

    let selection = node
        .http
        .put(format!("{}/selections", node.storage))
        .bearer_auth(management_token)
        .json(&json!({
            "deviceId":device_id,
            "userId":user_id,
            "applicationId":node.management_application,
            "resourceKind":"sql",
            "resourceId":resource["id"],
        }))
        .send()
        .await
        .expect("public Storage SQL Selection");
    let status = selection.status();
    let body = selection.text().await.expect("Storage Selection response");
    assert_eq!(
        status,
        reqwest::StatusCode::SERVICE_UNAVAILABLE,
        "expected current independent Storage Selection boundary: {body}"
    );
}

async fn create_node(restart: bool, local: bool) {
    let mut node = Node::new();
    if local {
        node.independent_create(true).await;
    } else {
        node.independent().await;
    }
    let resource = use_node(&mut node, None, None).await;
    if restart {
        let endpoint = of_device_client::apis::default_api::device(&device_config(&node))
            .await
            .expect("created endpoint");
        node.restart().await;
        assert_eq!(
            of_device_client::apis::default_api::device(&device_config(&node))
                .await
                .expect("reopened endpoint")
                .public_key,
            endpoint.public_key
        );
        use_node(&mut node, None, Some(&resource)).await;
    }
}

async fn use_node(node: &mut Node, resource_token: Option<&str>, retained: Option<&str>) -> String {
    let metadata = idp::openid_configuration(&node.config(&node.idp))
        .await
        .expect("Installation discovery");
    assert_eq!(metadata.issuer, node.issuer);
    let device = of_device_client::apis::configuration::Configuration {
        client: node.http.clone(),
        base_path: node.device.clone(),
        ..Default::default()
    };
    of_device_client::apis::default_api::health(&device)
        .await
        .expect("Device database health");
    node.management_ready().await;
    let bearer = if let Some(token) = resource_token {
        token.to_owned()
    } else {
        let token = node.login().await;
        assert_ne!(token, "");
        let mut user_config = node.config(&node.idp);
        user_config.bearer_access_token = Some(token.clone());
        let user = idp::userinfo(&user_config)
            .await
            .unwrap_or_else(|_| panic!("ordinary User info failed"));
        assert_ne!(user.sub, "");
        node.policy_permission(
            &node.exchange(&token, "idp-management", "").await,
            &user.sub,
        )
        .await;
        node.exchange(&token, "storage:filesystems", "").await
    };
    let config = of_storage_api_client::apis::configuration::Configuration {
        client: node.http.clone(),
        base_path: node.storage.clone(),
        bearer_access_token: Some(bearer.clone()),
        ..Default::default()
    };
    if let Some(id) = retained {
        let read = storage::get_file_system(
            &config,
            storage::GetFileSystemParams {
                filesystem_id: id.into(),
            },
        )
        .await
        .unwrap_or_else(|_| panic!("retained authorized resource read failed"));
        assert_eq!(read.id, id);
        filesystem::retained(node, &bearer, id).await;
        assert_eq!(
            read.name.as_ref().and_then(Option::as_deref),
            Some("Shared Create resource")
        );
    }
    let created = storage::create_file_system(
        &config,
        storage::CreateFileSystemParams {
            create_resource_request: CreateResourceRequest {
                name: Some(Some("Shared Create resource".into())),
            },
        },
    )
    .await
    .unwrap_or_else(|error| {
        panic!(
            "authorized resource creation failed: {}",
            match error {
                of_storage_api_client::apis::Error::ResponseError(response) =>
                    format!("HTTP {}", response.status),
                _ => "transport or typed response decoding".into(),
            }
        )
    });
    assert_eq!(
        created.name.as_ref().and_then(Option::as_deref),
        Some("Shared Create resource")
    );
    let read = storage::get_file_system(
        &config,
        storage::GetFileSystemParams {
            filesystem_id: created.id.clone(),
        },
    )
    .await
    .unwrap_or_else(|_| panic!("authorized resource read failed"));
    assert_eq!(read.id, created.id);
    assert_eq!(read.name, created.name);
    for id in &node.deleted {
        filesystem::absent(&config, id).await;
    }
    filesystem::qualify(node, &config, &created.id).await;
    let denied = of_storage_api_client::apis::configuration::Configuration {
        bearer_access_token: None,
        ..config
    };
    let error = storage::get_file_system(
        &denied,
        storage::GetFileSystemParams {
            filesystem_id: created.id.clone(),
        },
    )
    .await
    .expect_err("anonymous resource access must fail");
    assert!(
        matches!(error, of_storage_api_client::apis::Error::ResponseError(response) if matches!(response.status.as_u16(), 401 | 403))
    );
    node.alive();
    created.id
}

fn device_config(node: &Node) -> DeviceConfiguration {
    DeviceConfiguration {
        client: node.http.clone(),
        base_path: node.device.clone(),
        ..Default::default()
    }
}
