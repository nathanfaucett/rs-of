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
use data_node::{Node, NodeGroup, NodeGroupClient, device_key};
use db::{
    Service,
    device_group::{Change, Group},
};
use device_server::Permissions;
use device_service::HostedControlPlane;
use file_system::{FileSystemId, Residency};
use iroh::{EndpointId, SecretKey};
use management_service::{
    LocalPermissions, ManagementService,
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
use ofdb_kv::{SyncConfig as KvConfig, Value as KvValue};
use ofdb_sql::{Database, SessionConfig, Value as SqlValue};
use serde_json::{Value, json};
use storage_service::{
    ResourceOwner, database_runtime::DatabaseRuntime, scoped_file_system::ScopedFileSystemRuntime,
};
use tokio::{runtime::Builder, time::sleep};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

const API: &str = "https://device.example/device";
const ISSUER: &str = "https://idp.example";
const STORAGE: &str = "https://storage.example";
const DEADLINE: Duration = Duration::from_secs(60);
/// More than 64 MiB in a debug build on a busy machine.
const LARGE_DEADLINE: Duration = Duration::from_secs(300);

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
        let node = Node::start(root, &group, shutdown.clone())
            .await
            .expect("services Node");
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
            Permissions::Local(LocalPermissions::new(identity.clone())),
            NodeGroupClient::local(Service::Device, group).expect("Device service"),
            API,
            "/device",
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

    async fn device(&self, member: &str) -> Value {
        let list = self.list().await;
        let devices = list["devices"].as_array().expect("devices");
        let device = devices.iter().find(|device| device["id"] == member);
        device.expect("member").clone()
    }

    /// What the administrator sees about data outside the rule of a Node.
    pub async fn holds_data_outside_rule(&self, member: &str) -> Value {
        self.device(member).await["holdsDataOutsideRule"].clone()
    }

    /// Whether the administrator sees that a Node has all accounts that this Node has.
    pub async fn has_current_accounts(&self, member: &str) -> Value {
        self.device(member).await["hasCurrentAccounts"].clone()
    }

    pub fn root(&self) -> &Path {
        self.directory.path()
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
    pub directory: tempfile::TempDir,
}

impl Member {
    pub async fn join(services: &Services, name: &str, rule: Value) -> Self {
        Self::join_with_key(services, name, rule, SecretKey::generate()).await
    }

    pub async fn join_with_key(
        services: &Services,
        name: &str,
        rule: Value,
        key: SecretKey,
    ) -> Self {
        let (id, code) = services.invite().await;
        let directory = tempfile::tempdir().expect("member Node");
        let root = directory.path().to_owned();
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
        let end = Instant::now() + DEADLINE;
        // The endpoint that used this address before can close late in the same process.
        let group = loop {
            match NodeGroup::open(root, key.clone()).await {
                Ok(group) => break group,
                Err(error) => assert!(Instant::now() < end, "member group: {error}"),
            }
            sleep(Duration::from_millis(100)).await;
        };
        let shutdown = CancellationToken::new();
        let node = Node::start(root, &group, shutdown.clone())
            .await
            .expect("member Node");
        Self {
            id,
            group,
            node,
            shutdown,
            key,
            directory,
        }
    }

    /// Stops the Node and waits until its stores are closed.
    pub async fn stop_node(self) -> StoppedMember {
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
        let group = loop {
            match Database::open_existing(&path) {
                Ok(database) => break database,
                Err(error) => assert!(Instant::now() < end, "group stays open: {error}"),
            }
            sleep(Duration::from_millis(100)).await;
        };
        StoppedMember {
            id,
            key,
            group,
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
        let full = text(&services.list().await["devices"][0]["publicKey"]);
        let stopped = self.stop_node().await;
        let change = Change::SetRule {
            applications,
            users,
        };
        Group::change(&stopped.group, &full, &stopped.id, change)
            .await
            .expect("own rule");
        stopped.start().await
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

/// What a Node keeps on its disk while it does not run.
pub struct StoppedMember {
    pub id: String,
    pub key: SecretKey,
    pub group: Database,
    pub directory: tempfile::TempDir,
}

impl StoppedMember {
    /// Opens the stores of the Node. Drop them before the Node starts.
    pub fn stores(&self) -> (DatabaseRuntime, ScopedFileSystemRuntime<EndpointId>) {
        let root = self.directory.path();
        let replicas = root.join("replicas");
        let databases = DatabaseRuntime::new(&root.join("databases"), &replicas);
        let files =
            ScopedFileSystemRuntime::new(root.join("filesystems"), &replicas, self.key.public());
        (databases.expect("databases"), files.expect("File Systems"))
    }

    pub async fn start(self) -> Member {
        drop(self.group);
        Member::start(self.id, self.key, self.directory).await
    }
}

/// A new User and Application.
pub fn owner() -> ResourceOwner {
    ResourceOwner {
        user_sub: Id::now_v7().to_string(),
        application_id: Id::now_v7(),
    }
}

const FILES_NAME: &str = "Documents";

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
            .create_resource(&owner, Some(FILES_NAME.to_owned()))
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
        self.write_in(&node.databases, &node.files, entry)
            .await
            .expect("write");
    }

    /// Writes to all stores, and returns the error of the first store that refuses.
    pub async fn write_in(
        &self,
        databases: &DatabaseRuntime,
        files: &ScopedFileSystemRuntime<EndpointId>,
        entry: &str,
    ) -> io::Result<()> {
        let missing = || io::Error::from(ErrorKind::NotFound);
        databases
            .open_existing(&self.owner, self.sql)?
            .ok_or_else(missing)?
            .client()
            .execute_sql(&format!("INSERT INTO notes (id) VALUES ('{entry}')"), None)
            .await
            .map_err(io::Error::other)?;
        databases
            .open_kv_existing(&self.owner, self.kv)?
            .ok_or_else(missing)?
            .client()
            .set(entry, true, None)
            .await
            .map_err(io::Error::other)?;
        files
            .open_resource(&self.owner, self.files)
            .await
            .map_err(io::Error::other)?
            .client()
            .write(entry, entry.as_bytes())
            .await
            .map_err(io::Error::other)?;
        Ok(())
    }

    /// Reports whether the SQL database, the KV store and the File System hold an entry.
    pub async fn held(&self, node: &Node, entry: &str) -> [bool; 3] {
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
                .client()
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

    /// Whether the disk of the Node has the SQL database, the KV store and the File System.
    pub fn on_disk(&self, directory: &Path) -> [bool; 3] {
        let stores = directory
            .join("replicas/databases")
            .join(&self.owner.user_sub)
            .join(self.owner.application_id.to_string());
        [
            format!("{}.redb", self.sql),
            format!("{}.kv.redb", self.kv),
            format!("{}.fs", self.files.as_uuid()),
        ]
        .map(|store| stores.join(store).exists())
    }

    /// Waits until nothing of these Resources is left on the Node.
    pub async fn freed(&self, member: &Member) {
        eventually("the Node still has the data", async || {
            self.on_disk(member.directory.path()) == [false; 3] && self.unknown_to(member).await
        })
        .await;
    }

    /// Changes whether the Node keeps the file content or reads it from another Node.
    pub async fn set_residency(&self, node: &Node, residency: Residency) -> Result<(), String> {
        node.files
            .set_resource_residency(&self.owner, self.files, residency)
            .await
    }

    pub async fn deleted_on(&self, node: &Node) -> [bool; 3] {
        let sql = node.databases.is_tombstoned(&self.owner, self.sql);
        let kv = node.databases.is_kv_tombstoned(&self.owner, self.kv);
        let files = node.files.is_tombstoned(&self.owner, self.files).await;
        [
            sql.expect("database"),
            kv.expect("KV store"),
            files.expect("File System"),
        ]
    }

    /// Decides to free the copies, as a Node does after another Node confirmed them, and stops
    /// before it removes anything.
    pub async fn retire(
        &self,
        databases: &DatabaseRuntime,
        files: &ScopedFileSystemRuntime<EndpointId>,
    ) {
        let permit = || async { Some(()) };
        let store = databases.open_retained(&self.owner, self.sql);
        let store = store.expect("database").expect("local copy");
        let revision = store.history_revision().await.expect("SQL history");
        let retired = databases
            .retire_copy(&self.owner, self.sql, Some(revision), permit())
            .await;
        assert!(retired.expect("retire SQL"));
        let store = databases.open_kv_retained(&self.owner, self.kv);
        let store = store.expect("KV store").expect("local copy");
        let heads = store.history_heads().await.expect("KV history");
        let retired = databases
            .retire_kv_copy(&self.owner, self.kv, Some(&heads), permit())
            .await;
        assert!(retired.expect("retire KV"));
        let store = files.open_resource(&self.owner, self.files).await;
        let heads = store.expect("File System").history_heads().await;
        let entry = files.catalog_entry(&self.owner, self.files).await;
        let confirmed = (
            &entry.expect("catalog").expect("entry"),
            &*heads.expect("file history"),
        );
        let retired = files
            .retire_copy(&self.owner, self.files, Some(confirmed), permit())
            .await;
        assert!(retired.expect("retire files"));
    }

    /// The name is in the catalog, which syncs apart from the files.
    pub async fn files_name_arrives(&self, node: &Node) {
        eventually("the name of the File System did not arrive", async || {
            let listed = node.files.list_resources(&self.owner).await;
            listed.expect("File Systems").iter().any(|resource| {
                resource.id == self.files && resource.name.as_deref() == Some(FILES_NAME)
            })
        })
        .await;
    }

    pub async fn delete(
        &self,
        databases: &DatabaseRuntime,
        files: &ScopedFileSystemRuntime<EndpointId>,
    ) {
        assert!(databases.delete(&self.owner, self.sql).expect("database"));
        assert!(databases.delete_kv(&self.owner, self.kv).expect("KV store"));
        let files = files.delete_resource(&self.owner, self.files).await;
        assert!(files.expect("File System"));
    }

    pub async fn deletion_arrives(&self, node: &Node) {
        eventually("the deletion did not arrive", async || {
            self.deleted_on(node).await == [true; 3]
        })
        .await;
    }

    /// Whether the Node tells other Nodes about all of these Resources.
    pub async fn announced_by(&self, member: &Member) -> bool {
        let announced = member.group.resources().await;
        [self.sql, self.kv, self.files.as_uuid()].iter().all(|id| {
            announced
                .iter()
                .any(|resource| resource.resource_id == id.to_string())
        })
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

/// A SQL database or KV store with more data than one sync session can carry.
pub struct LargeStore {
    owner: ResourceOwner,
    id: Id,
    sql: bool,
    entries: u64,
}

impl LargeStore {
    /// Each KV value is below the limit of 2 MiB for one change.
    const KV_ENTRY: usize = 1_900 * 1024;
    /// Each SQL row is below the limit of 4 MiB for one row.
    const SQL_ENTRY: usize = 3_800 * 1024;

    pub async fn create_kv(node: &Node, owner: ResourceOwner) -> Self {
        let (resource, database) = node.databases.create_kv(&owner, None).expect("KV store");
        let entries = Self::entries(Self::KV_ENTRY, KvConfig::default().max_session_bytes);
        for entry in 0..entries {
            let value = noise(entry, Self::KV_ENTRY);
            let written = database.client().set(&entry.to_string(), value, None).await;
            written.expect("write KV");
        }
        Self {
            owner,
            id: resource.id,
            sql: false,
            entries,
        }
    }

    pub async fn create_sql(node: &Node, owner: ResourceOwner) -> Self {
        let (resource, database) = node.databases.create(&owner, None).expect("database");
        let client = database.client();
        client
            .execute_sql("CREATE TABLE large (id TEXT PRIMARY KEY, body TEXT)", None)
            .await
            .expect("table");
        let entries = Self::entries(Self::SQL_ENTRY, SessionConfig::default().max_session_bytes);
        for entry in 0..entries {
            let row = insert_large(&entry.to_string(), &noise(entry, Self::SQL_ENTRY));
            client.execute_sql(&row, None).await.expect("write SQL");
        }
        Self {
            owner,
            id: resource.id,
            sql: true,
            entries,
        }
    }

    /// Text of 64 letters holds 6 bits in each byte, so a transport cannot make it smaller.
    fn entries(entry: usize, session: usize) -> u64 {
        u64::try_from((session * 8 / 6).div_ceil(entry) + 1).expect("entry count")
    }

    pub async fn refuses_a_row_over_the_limit(&self, node: &Node) {
        let database = node.databases.open_existing(&self.owner, self.id);
        let database = database.expect("database").expect("local copy");
        let row = insert_large("over", &noise(0, 4 * 1024 * 1024 + 1));
        let written = database.client().execute_sql(&row, None).await;
        written.expect_err("a row over the limit");
    }

    /// Counts the entries that the Node holds with their exact content.
    async fn held(&self, node: &Node) -> u64 {
        let mut held = 0;
        if self.sql {
            let Some(store) = open(node.databases.open_existing(&self.owner, self.id)) else {
                return 0;
            };
            for entry in 0..self.entries {
                let query = format!("SELECT body FROM large WHERE id = '{entry}'");
                let Ok(result) = store.client().execute_sql(&query, None).await else {
                    return 0;
                };
                let body = SqlValue::Text(noise(entry, Self::SQL_ENTRY));
                held += u64::from(
                    result[0]
                        .rows
                        .first()
                        .is_some_and(|row| row.values == [body]),
                );
            }
        } else {
            let Some(store) = open(node.databases.open_kv_existing(&self.owner, self.id)) else {
                return 0;
            };
            for entry in 0..self.entries {
                let value = store.client().get(&entry.to_string()).await;
                let expected = KvValue::Text(noise(entry, Self::KV_ENTRY));
                held += u64::from(value.expect("read KV") == Some(expected));
            }
        }
        held
    }

    pub async fn holds(&self, node: &Node) -> bool {
        self.held(node).await == self.entries
    }

    pub async fn starts_to_arrive(&self, node: &Node) {
        eventually("no entry arrived", async || self.held(node).await > 0).await;
    }

    pub async fn arrives(&self, node: &Node) {
        let end = Instant::now() + LARGE_DEADLINE;
        loop {
            let held = self.held(node).await;
            if held == self.entries {
                return;
            }
            let total = self.entries;
            assert!(Instant::now() < end, "{held} of {total} entries arrived");
            sleep(Duration::from_millis(500)).await;
        }
    }
}

fn insert_large(id: &str, body: &str) -> String {
    format!("INSERT INTO large (id, body) VALUES ('{id}', '{body}')")
}

/// Text that does not compress, the same for each seed.
fn noise(seed: u64, len: usize) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut state = (seed + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            char::from(LETTERS[usize::from(state.to_le_bytes()[7] & 63)])
        })
        .collect()
}

/// The catalog arrives before the content, and a Node refuses a copy while it removes it. Both
/// mean that the Node has no copy.
fn open<T>(store: io::Result<Option<T>>) -> Option<T> {
    match store {
        Ok(store) => store,
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::NotFound | ErrorKind::PermissionDenied
            ) =>
        {
            None
        }
        Err(error) => panic!("store: {error}"),
    }
}

const QUIET: Duration = Duration::from_secs(6);

pub fn rule(applications: &[&ResourceOwner], users: &[&ResourceOwner]) -> Value {
    json!({
        "applications": applications.iter().map(|owner| owner.application_id).collect::<Vec<_>>(),
        "users": users.iter().map(|owner| &owner.user_sub).collect::<Vec<_>>(),
    })
}

pub async fn set_rule(services: &Services, member: &str, rule: Value) {
    let path = format!("/devices/{member}/rule");
    let (status, body) = services.admin(Method::PUT, &path, rule).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
}

/// Keeps checking while exchanges that could break the condition have time to run.
pub async fn stays(what: &str, mut check: impl AsyncFnMut() -> bool) {
    let end = Instant::now() + QUIET;
    while Instant::now() < end {
        assert!(check().await, "{what}");
        sleep(Duration::from_millis(250)).await;
    }
}

pub async fn eventually(what: &str, mut check: impl AsyncFnMut() -> bool) {
    let end = Instant::now() + DEADLINE;
    while !check().await {
        assert!(Instant::now() < end, "{what}");
        sleep(Duration::from_millis(100)).await;
    }
}
