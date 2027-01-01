//! A Node with the Device service, the Nodes that join it, and the data that they hold.

use std::{
    io::{self, BufRead, BufReader, ErrorKind, Read},
    path::Path,
    process::{Child, ChildStdout, Command, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode},
};
use data_node::{Node, NodeGroup, device_key};
use db::device_group::{Change, Group};
use device_service::HostedControlPlane;
use file_system::FileSystemId;
use iroh::SecretKey;
use management_service::{
    ManagementService,
    ofdb::{DbPermissionRepo, DbRoleRepo, provision_initial_operator, up},
};
use of_model::{
    contract::{
        principal_type::PrincipalType, standard_claims::StandardClaims, token_type::TokenType,
        token_use::TokenUse,
    },
    id::Id,
    idp::contract::introspection_response::IntrospectionResponse,
};
use ofdb_sql::Database;
use serde_json::{Value, json};
use storage_service::ResourceOwner;
use tokio::{runtime::Builder, time::sleep};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

const API: &str = "https://device.example/device";
const ISSUER: &str = "https://idp.example";
const STORAGE: &str = "https://storage.example";
const DEADLINE: Duration = Duration::from_secs(60);

/// Debug builds of the SQL futures need more than the default test stack.
pub fn on_large_stack(test: impl AsyncFnOnce() + Send + 'static) {
    const STACK: usize = 64 * 1024 * 1024;
    thread::Builder::new()
        .stack_size(STACK)
        .spawn(|| {
            Builder::new_multi_thread()
                .worker_threads(4)
                .thread_stack_size(STACK)
                .enable_all()
                .build()
                .expect("runtime")
                .block_on(test());
        })
        .expect("test thread")
        .join()
        .expect("test");
}

fn claims(sub: &str, principal_type: PrincipalType, aud: &str, scope: &[&str]) -> StandardClaims {
    StandardClaims {
        r#type: TokenType::Bearer,
        r#use: TokenUse::Access,
        exp: i64::MAX,
        iat: 0,
        nbf: 0,
        iss: ISSUER.into(),
        aud: aud.into(),
        client_id: "test-client".into(),
        sub: sub.into(),
        principal_type,
        resource: None,
        authorization_details: None,
        scope: scope.iter().map(ToString::to_string).collect(),
    }
}

/// The `IdP` answers for these bearer tokens: `user:ID`, `other-audience:ID` and `storage:SCOPE`.
fn introspect(token: &str) -> Result<IntrospectionResponse, String> {
    let claims = match token.split_once(':') {
        Some(("user", id)) => claims(id, PrincipalType::User, API, &[]),
        Some(("other-audience", id)) => claims(id, PrincipalType::User, STORAGE, &[]),
        Some(("storage", scope)) => claims(
            &Id::now_v7().to_string(),
            PrincipalType::Client,
            STORAGE,
            &[scope],
        ),
        _ => return Err("actor token was rejected by IdP".into()),
    };
    Ok(IntrospectionResponse {
        claims,
        application_id: Id::now_v7().to_string(),
    })
}

/// The Device service on the Node that it uses.
pub struct Services {
    directory: tempfile::TempDir,
    pub node: Node,
    router: Router,
    management: ManagementService<DbPermissionRepo, DbRoleRepo>,
    management_application: Id,
    pub administrator: String,
    shutdown: CancellationToken,
}

impl Services {
    pub async fn start() -> Self {
        let directory = tempfile::tempdir().expect("services Node");
        let root = directory.path();
        let key = device_key(root, true).expect("services Node key");
        let group = NodeGroup::create(root, key, "My Node")
            .await
            .expect("Node group");
        let shutdown = CancellationToken::new();
        let node = Node::start(root, &group, shutdown.clone()).expect("services Node");
        let identity = Database::in_memory().client();
        up(&identity).await.expect("Management schema");
        let administrator = Id::now_v7();
        let management_application = Id::now_v7();
        provision_initial_operator(&identity, administrator, management_application)
            .await
            .expect("administrator");
        let plane = HostedControlPlane::new(ISSUER)
            .expect("control plane")
            .with_local_idp(
                |token| async move { introspect(&token) },
                |_user| async { Ok(()) },
            );
        let router = device_server::build_router(
            identity.clone(),
            group,
            API,
            "/device",
            STORAGE,
            Arc::new(plane),
        );
        Self {
            directory,
            node,
            router,
            management: ManagementService::new(
                DbPermissionRepo::new(identity.clone()),
                DbRoleRepo::new(identity),
            ),
            management_application,
            administrator: format!("user:{administrator}"),
            shutdown,
        }
    }

    /// Returns the token of a new User who has only this permission.
    pub async fn user_with(&self, permission: &str) -> String {
        let user = Id::now_v7();
        let role = self
            .management
            .create_role(self.management_application, &format!("role {user}"), None)
            .await
            .expect("role");
        let permission = self
            .management
            .list_permissions(self.management_application, 0, 100)
            .await
            .expect("permissions")
            .into_iter()
            .find(|existing| existing.name == permission)
            .unwrap_or_else(|| panic!("the service defines {permission}"));
        self.management
            .add_permission_to_role(self.management_application, role.id, permission.id)
            .await
            .expect("grant");
        self.management
            .add_role_to_user(self.management_application, user, role.id)
            .await
            .expect("role of User");
        format!("user:{user}")
    }

    pub async fn call(
        &self,
        token: &str,
        method: Method,
        path: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(format!("/device{path}"))
            .header("authorization", format!("Bearer {token}"));
        let body = if body.is_null() {
            Body::empty()
        } else {
            request = request.header("content-type", "application/json");
            Body::from(body.to_string())
        };
        let response = self
            .router
            .clone()
            .oneshot(request.body(body).expect("request"))
            .await
            .expect("response");
        let status = response.status();
        let body = to_bytes(response.into_body(), 256 * 1024)
            .await
            .expect("body");
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    pub async fn admin(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(&self.administrator, method, path, body).await
    }

    pub async fn list(&self) -> Value {
        let (status, list) = self.admin(Method::GET, "/devices", Value::Null).await;
        assert_eq!(status, StatusCode::OK, "{list}");
        list
    }

    /// Returns the ID and the code of a new invitation.
    pub async fn invite(&self) -> (String, String) {
        let (status, invite) = self.admin(Method::POST, "/devices", Value::Null).await;
        assert_eq!(status, StatusCode::OK, "{invite}");
        (text(&invite["id"]), text(&invite["invitation"]))
    }

    /// Waits until a Node uses the invitation, and returns what the administrator sees.
    pub async fn request(&self, id: &str) -> Value {
        let end = Instant::now() + DEADLINE;
        while Instant::now() < end {
            let list = self.list().await;
            let open = list["invitations"]
                .as_array()
                .expect("invitations")
                .iter()
                .find(|open| open["id"] == id)
                .expect("open invitation");
            if open["request"].is_object() {
                return open["request"].clone();
            }
            sleep(Duration::from_millis(100)).await;
        }
        panic!("no Node used the invitation");
    }

    pub async fn confirm(&self, id: &str, key: &Value, rule: Value) -> (StatusCode, Value) {
        let body = json!({"publicKey": key, "rule": rule});
        self.admin(Method::POST, &format!("/devices/{id}/confirm"), body)
            .await
    }

    pub async fn stop(self) {
        self.shutdown.cancel();
        self.node.shutdown().await.expect("stop services Node");
        drop(self.directory);
    }
}

pub fn text(value: &Value) -> String {
    value.as_str().expect("text").to_owned()
}

pub fn everything() -> Value {
    json!({"applications": [], "users": []})
}

/// The `data-node join` command on the other machine.
pub struct Joiner {
    pub child: Child,
    output: BufReader<ChildStdout>,
    pub key: String,
}

impl Joiner {
    pub fn start(root: &Path, invitation: &str, name: &str) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_data-node"))
            .arg("join")
            .args([root.as_os_str(), invitation.as_ref(), name.as_ref()])
            .env_remove("RUST_MIN_STACK")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start join");
        let mut output = BufReader::new(child.stdout.take().expect("stdout"));
        let mut line = String::new();
        output.read_line(&mut line).expect("public key");
        let key = line
            .trim()
            .strip_prefix("Public key ")
            .unwrap_or_else(|| panic!("no public key in {line:?}"))
            .to_owned();
        Self { child, output, key }
    }

    /// Waits for the command and returns whether it succeeded, with everything it printed.
    pub fn finish(mut self) -> (bool, String) {
        let status = self.child.wait().expect("join");
        let mut printed = String::new();
        self.output.read_to_string(&mut printed).expect("stdout");
        self.child
            .stderr
            .take()
            .expect("stderr")
            .read_to_string(&mut printed)
            .expect("stderr text");
        (status.success(), printed)
    }
}

/// A Node on another machine, in this process so that the test can read it while it runs.
pub struct Member {
    pub id: String,
    pub group: Arc<NodeGroup>,
    pub node: Node,
    shutdown: CancellationToken,
    key: SecretKey,
    directory: tempfile::TempDir,
}

impl Member {
    pub async fn join(services: &Services, name: &str, rule: Value) -> Self {
        let (id, code) = services.invite().await;
        let directory = tempfile::tempdir().expect("member Node");
        let root = directory.path().to_owned();
        let key = SecretKey::generate();
        let joining = tokio::spawn({
            let (root, key, name) = (root.clone(), key.clone(), name.to_owned());
            async move { data_node::join(&root, key, &code, &name).await }
        });
        let request = services.request(&id).await;
        assert_eq!(request["publicKey"], key.public().to_string());
        let (status, body) = services.confirm(&id, &request["publicKey"], rule).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        joining.await.expect("join task").expect("joined");
        Self::start(id, key, directory).await
    }

    async fn start(id: String, key: SecretKey, directory: tempfile::TempDir) -> Self {
        let root = directory.path();
        let group = NodeGroup::open(root, key.clone())
            .await
            .expect("member group");
        let shutdown = CancellationToken::new();
        let node = Node::start(root, &group, shutdown.clone()).expect("member Node");
        Self {
            id,
            group,
            node,
            shutdown,
            key,
            directory,
        }
    }

    /// Restarts the Node after it changed its own rule in its own copy of the group.
    /// No honest Node does this, so the two Nodes now disagree about the rule.
    pub async fn restart_with_own_rule(
        self,
        services: &Services,
        applications: Vec<String>,
        users: Vec<String>,
    ) -> Self {
        let Self {
            id,
            group,
            node,
            shutdown,
            key,
            directory,
        } = self;
        shutdown.cancel();
        node.shutdown().await.expect("stop member Node");
        drop(group);
        let path = directory.path().join("group.redb");
        let end = Instant::now() + DEADLINE;
        let database = loop {
            match Database::open_existing(&path) {
                Ok(database) => break database,
                Err(error) => assert!(Instant::now() < end, "group stays open: {error}"),
            }
            sleep(Duration::from_millis(100)).await;
        };
        let full = text(&services.list().await["devices"][0]["publicKey"]);
        let change = Change::SetRule {
            applications,
            users,
        };
        Group::change(&database, &full, &id, change)
            .await
            .expect("own rule");
        drop(database);
        Self::start(id, key, directory).await
    }

    /// The rule of this Node as it knows it: Applications, then Users.
    pub async fn own_rule(&self) -> [Vec<String>; 2] {
        let members = self.group.members().await;
        let own = members.into_iter().find(|member| member.local);
        let own = own.expect("own membership");
        [own.applications, own.users]
    }

    pub async fn stop(self) {
        self.shutdown.cancel();
        self.node.shutdown().await.expect("stop member Node");
    }
}

/// A new User and Application.
pub fn owner() -> ResourceOwner {
    ResourceOwner {
        user_sub: Id::now_v7().to_string(),
        application_id: Id::now_v7(),
    }
}

/// One SQL database, one KV store and one File System of the same owner.
pub struct Resources {
    pub owner: ResourceOwner,
    sql: Id,
    kv: Id,
    files: FileSystemId,
}

impl Resources {
    pub async fn create(node: &Node, owner: ResourceOwner) -> Self {
        let (sql, _) = node.databases.create(&owner, None).expect("database");
        let (kv, _) = node.databases.create_kv(&owner, None).expect("KV store");
        let files = node
            .files
            .create_resource(&owner, None)
            .await
            .expect("File System");
        let resources = Self {
            owner,
            sql: sql.id,
            kv: kv.id,
            files: files.id,
        };
        resources.create_table(node).await;
        resources
    }

    async fn create_table(&self, node: &Node) {
        node.databases
            .open_existing(&self.owner, self.sql)
            .expect("database")
            .expect("local copy")
            .client()
            .execute_sql("CREATE TABLE notes (id TEXT PRIMARY KEY)", None)
            .await
            .expect("table");
    }

    /// Gives a Node copies with the same identities without any exchange.
    pub async fn copy_to(&self, node: &Node) {
        let sql = node.databases.open_selected(&self.owner, self.sql);
        assert!(sql.expect("database").is_some());
        let kv = node.databases.open_kv_selected(&self.owner, self.kv);
        assert!(kv.expect("KV store").is_some());
        node.files
            .register_selected_resource(&self.owner, self.files)
            .await
            .expect("File System");
        self.create_table(node).await;
    }

    pub async fn write(&self, node: &Node, entry: &str) {
        node.databases
            .open_existing(&self.owner, self.sql)
            .expect("database")
            .expect("local copy")
            .client()
            .execute_sql(&format!("INSERT INTO notes (id) VALUES ('{entry}')"), None)
            .await
            .expect("write SQL");
        node.databases
            .open_kv_existing(&self.owner, self.kv)
            .expect("KV store")
            .expect("local copy")
            .client()
            .set(entry, true, None)
            .await
            .expect("write KV");
        node.files
            .open_resource(&self.owner, self.files)
            .await
            .expect("File System")
            .write(entry, entry.as_bytes())
            .await
            .expect("write file");
    }

    /// Reports whether the SQL database, the KV store and the File System hold an entry.
    async fn held(&self, node: &Node, entry: &str) -> [bool; 3] {
        let sql = match open(node.databases.open_existing(&self.owner, self.sql)) {
            Some(store) => {
                let query = format!("SELECT id FROM notes WHERE id = '{entry}'");
                let result = store.client().execute_sql(&query, None).await;
                result.is_ok_and(|result| result[0].rows.len() == 1)
            }
            None => false,
        };
        let kv = match open(node.databases.open_kv_existing(&self.owner, self.kv)) {
            Some(store) => store.client().get(entry).await.expect("read KV").is_some(),
            None => false,
        };
        let files = node
            .files
            .open_existing_resource(&self.owner, self.files)
            .await;
        let files = match files.ok().flatten() {
            Some(files) => files
                .read(entry)
                .await
                .is_ok_and(|content| content == entry.as_bytes()),
            None => false,
        };
        [sql, kv, files]
    }

    /// Whether every store holds the entry.
    pub async fn holds(&self, node: &Node, entry: &str) -> bool {
        self.held(node, entry).await == [true; 3]
    }

    /// Whether no store holds the entry.
    pub async fn absent(&self, node: &Node, entry: &str) -> bool {
        self.held(node, entry).await == [false; 3]
    }

    pub async fn arrives(&self, node: &Node, entry: &str) {
        let end = Instant::now() + DEADLINE;
        while !self.holds(node, entry).await {
            assert!(
                Instant::now() < end,
                "{entry} did not arrive in SQL, KV and File System: {:?}",
                self.held(node, entry).await
            );
            sleep(Duration::from_millis(50)).await;
        }
    }

    /// Whether the Node knows none of these Resources, from its catalogs or from another Node.
    pub async fn unknown_to(&self, member: &Member) -> bool {
        let ids = [self.sql, self.kv, self.files.as_uuid()];
        let node = &member.node;
        let mut known = Vec::new();
        for found in [
            node.databases.catalog().identities().await,
            node.databases.catalog().kv().identities().await,
            node.files.identities().await,
        ] {
            known.extend(
                found
                    .expect("catalog")
                    .into_iter()
                    .map(|(_, id)| id.to_string()),
            );
        }
        let announced = member.group.resources().await;
        known.extend(announced.into_iter().map(|resource| resource.resource_id));
        ids.iter().all(|id| !known.contains(&id.to_string()))
    }
}

/// The catalog arrives before the content, so a missing copy is not an error.
fn open<T>(store: io::Result<Option<T>>) -> Option<T> {
    match store {
        Ok(store) => store,
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => panic!("store: {error}"),
    }
}

pub async fn eventually(what: &str, mut check: impl AsyncFnMut() -> bool) {
    let end = Instant::now() + DEADLINE;
    while !check().await {
        assert!(Instant::now() < end, "{what}");
        sleep(Duration::from_millis(100)).await;
    }
}
