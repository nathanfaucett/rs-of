//! The Device API on a Node, and the Nodes that join through it.
#![cfg(unix)]

use std::{
    io::{BufRead, BufReader, ErrorKind, Read},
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
use db::Service;
use device_server::Permissions;
use device_service::HostedControlPlane;
use iroh::SecretKey;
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
use ofdb_sql::Database;
use serde_json::{Value, json};
use storage_service::ResourceOwner;
use tokio::{runtime::Builder, task::spawn_blocking, time::sleep};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

const API: &str = "https://device.example/device";
const ISSUER: &str = "https://idp.example";
const STORAGE: &str = "https://storage.example";
const DEADLINE: Duration = Duration::from_secs(60);

/// Debug builds of the SQL futures need more than the default test stack.
fn on_large_stack(test: impl AsyncFnOnce() + Send + 'static) {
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
struct Services {
    directory: tempfile::TempDir,
    node: Node,
    router: Router,
    management: ManagementService<DbPermissionRepo, DbRoleRepo>,
    management_application: Id,
    administrator: String,
    shutdown: CancellationToken,
}

impl Services {
    async fn start() -> Self {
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
            Permissions::Local(LocalPermissions::new(identity.clone())),
            NodeGroupClient::local(Service::Device, group).expect("Device service"),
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
    async fn user_with(&self, permission: &str) -> String {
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

    async fn call(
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

    async fn admin(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(&self.administrator, method, path, body).await
    }

    async fn list(&self) -> Value {
        let (status, list) = self.admin(Method::GET, "/devices", Value::Null).await;
        assert_eq!(status, StatusCode::OK, "{list}");
        list
    }

    /// Returns the ID and the code of a new invitation.
    async fn invite(&self) -> (String, String) {
        let (status, invite) = self.admin(Method::POST, "/devices", Value::Null).await;
        assert_eq!(status, StatusCode::OK, "{invite}");
        (text(&invite["id"]), text(&invite["invitation"]))
    }

    /// Waits until a Node uses the invitation, and returns what the administrator sees.
    async fn request(&self, id: &str) -> Value {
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

    async fn confirm(&self, id: &str, key: &Value, rule: Value) -> (StatusCode, Value) {
        let body = json!({"publicKey": key, "rule": rule});
        self.admin(Method::POST, &format!("/devices/{id}/confirm"), body)
            .await
    }

    async fn stop(self) {
        self.shutdown.cancel();
        self.node.shutdown().await.expect("stop services Node");
        drop(self.directory);
    }
}

fn text(value: &Value) -> String {
    value.as_str().expect("text").to_owned()
}

fn everything() -> Value {
    json!({"applications": [], "users": []})
}

/// The `data-node join` command on the other machine.
struct Joiner {
    child: Child,
    output: BufReader<ChildStdout>,
    key: String,
}

impl Joiner {
    fn start(root: &Path, invitation: &str, name: &str) -> Self {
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
    fn finish(mut self) -> (bool, String) {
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
struct Member {
    id: String,
    group: Arc<NodeGroup>,
    node: Node,
    shutdown: CancellationToken,
    _directory: tempfile::TempDir,
}

impl Member {
    async fn join(services: &Services, name: &str, rule: Value) -> Self {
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
        let group = NodeGroup::open(&root, key).await.expect("member group");
        let shutdown = CancellationToken::new();
        let node = Node::start(&root, &group, shutdown.clone()).expect("member Node");
        Self {
            id,
            group,
            node,
            shutdown,
            _directory: directory,
        }
    }

    async fn stop(self) {
        self.shutdown.cancel();
        self.node.shutdown().await.expect("stop member Node");
    }
}

/// One SQL database that every full member replicates.
struct Notes {
    owner: ResourceOwner,
    id: uuid::Uuid,
}

impl Notes {
    async fn create(node: &Node) -> Self {
        let owner = ResourceOwner {
            user_sub: Id::now_v7().to_string(),
            application_id: Id::now_v7(),
        };
        let (resource, store) = node.databases.create(&owner, None).expect("database");
        store
            .client()
            .execute_sql("CREATE TABLE notes (id TEXT PRIMARY KEY)", None)
            .await
            .expect("table");
        Self {
            owner,
            id: resource.id,
        }
    }

    async fn write(&self, node: &Node, entry: &str) {
        node.databases
            .open_existing(&self.owner, self.id)
            .expect("database")
            .expect("local copy")
            .client()
            .execute_sql(&format!("INSERT INTO notes (id) VALUES ('{entry}')"), None)
            .await
            .expect("write");
    }

    async fn holds(&self, node: &Node, entry: &str) -> bool {
        let store = match node.databases.open_existing(&self.owner, self.id) {
            Ok(Some(store)) => store,
            Ok(None) => return false,
            // The catalog arrives before the content.
            Err(error) if error.kind() == ErrorKind::NotFound => return false,
            Err(error) => panic!("database: {error}"),
        };
        let query = format!("SELECT id FROM notes WHERE id = '{entry}'");
        let result = store.client().execute_sql(&query, None).await;
        result.is_ok_and(|result| result[0].rows.len() == 1)
    }

    async fn arrives(&self, node: &Node, entry: &str) {
        let end = Instant::now() + DEADLINE;
        while !self.holds(node, entry).await {
            assert!(Instant::now() < end, "{entry} did not arrive");
            sleep(Duration::from_millis(50)).await;
        }
    }
}

async fn eventually(what: &str, mut check: impl AsyncFnMut() -> bool) {
    let end = Instant::now() + DEADLINE;
    while !check().await {
        assert!(Instant::now() < end, "{what}");
        sleep(Duration::from_millis(100)).await;
    }
}

#[test]
fn a_new_node_joins_with_an_invitation_that_an_administrator_confirms() {
    on_large_stack(async || {
        let services = Services::start().await;
        let list = services.list().await;
        assert_eq!(list["devices"].as_array().expect("devices").len(), 1);
        assert_eq!(list["devices"][0]["name"], "My Node");
        assert_eq!(list["devices"][0]["servicesNode"], true);

        let (id, code) = services.invite().await;
        let other = tempfile::tempdir().expect("other machine");
        let joiner = Joiner::start(other.path(), &code, "Attic server");
        let request = services.request(&id).await;
        assert_eq!(
            request,
            json!({"publicKey": joiner.key, "name": "Attic server"})
        );
        assert_eq!(
            services.list().await["devices"]
                .as_array()
                .expect("devices")
                .len(),
            1,
            "a waiting Node is not a member"
        );

        let (status, body) = services
            .confirm(&id, &request["publicKey"], everything())
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        let key = joiner.key.clone();
        let (complete, printed) = spawn_blocking(move || joiner.finish()).await.expect("join");
        assert!(complete, "{printed}");
        assert!(printed.contains("Pairing complete"), "{printed}");
        let list = services.list().await;
        assert_eq!(list["invitations"], json!([]));
        let added = &list["devices"][1];
        assert_eq!(
            *added,
            json!({"id": id, "publicKey": key, "name": "Attic server",
                "rule": everything(), "servicesNode": false})
        );

        // The Node restarts with only what it saved.
        let notes = Notes::create(&services.node).await;
        notes.write(&services.node, "before").await;
        let root = other.path();
        let group = NodeGroup::open(root, device_key(root, false).expect("saved key"))
            .await
            .expect("saved group");
        let shutdown = CancellationToken::new();
        let node = Node::start(root, &group, shutdown.clone()).expect("restarted Node");
        notes.arrives(&node, "before").await;
        shutdown.cancel();
        node.shutdown().await.expect("stop Node");
        services.stop().await;
    });
}

#[test]
fn an_invitation_works_once_and_only_for_the_compared_key() {
    on_large_stack(async || {
        let services = Services::start().await;
        let (id, code) = services.invite().await;
        let first = tempfile::tempdir().expect("first machine");
        let joiner = Joiner::start(first.path(), &code, "First");
        let request = services.request(&id).await;

        let second = tempfile::tempdir().expect("second machine");
        let reused = Joiner::start(second.path(), &code, "Second");
        let (complete, printed) = spawn_blocking(move || reused.finish()).await.expect("join");
        assert!(!complete);
        assert!(
            printed.contains("Invitation is no longer available"),
            "{printed}"
        );

        let other = json!(SecretKey::generate().public().to_string());
        let (status, _) = services.confirm(&id, &other, everything()).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "a different key");

        // Removing an open invitation rejects the Node that waits on it.
        let (status, _) = services
            .admin(Method::DELETE, &format!("/devices/{id}"), Value::Null)
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (complete, printed) = spawn_blocking(move || joiner.finish()).await.expect("join");
        assert!(!complete);
        assert!(printed.contains("Pairing rejected"), "{printed}");
        assert!(!first.path().join("group.redb").exists());
        let (status, _) = services
            .confirm(&id, &request["publicKey"], everything())
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "a rejected Node");
        let list = services.list().await;
        assert_eq!(list["devices"].as_array().expect("devices").len(), 1);
        assert_eq!(list["invitations"], json!([]));
        services.stop().await;
    });
}

#[test]
fn a_node_that_leaves_before_it_saved_the_group_is_not_a_member() {
    on_large_stack(async || {
        let services = Services::start().await;
        let (id, code) = services.invite().await;
        let other = tempfile::tempdir().expect("other machine");
        let mut joiner = Joiner::start(other.path(), &code, "Gone");
        let request = services.request(&id).await;
        joiner.child.kill().expect("stop join");
        joiner.child.wait().expect("stopped");
        let (status, _) = services
            .confirm(&id, &request["publicKey"], everything())
            .await;
        assert!(
            [StatusCode::CONFLICT, StatusCode::NOT_FOUND].contains(&status),
            "{status}"
        );
        assert_eq!(
            services.list().await["devices"]
                .as_array()
                .expect("devices")
                .len(),
            1
        );
        services.stop().await;
    });
}

#[test]
fn removing_a_connected_node_stops_its_live_sync() {
    on_large_stack(async || {
        let services = Services::start().await;
        let removed = Member::join(&services, "Removed", everything()).await;
        let kept = Member::join(&services, "Kept", everything()).await;
        let notes = Notes::create(&services.node).await;
        notes.write(&services.node, "first").await;
        notes.arrives(&removed.node, "first").await;
        notes.arrives(&kept.node, "first").await;
        // Both directions are live on established connections.
        notes.write(&removed.node, "from the member").await;
        notes.arrives(&services.node, "from the member").await;
        notes.write(&services.node, "live").await;
        notes.arrives(&removed.node, "live").await;

        let (status, body) = services
            .admin(
                Method::DELETE,
                &format!("/devices/{}", removed.id),
                Value::Null,
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

        notes.write(&services.node, "after removal").await;
        notes.write(&removed.node, "from the removed").await;
        // The other member shows that sync still works after the removal.
        notes.arrives(&kept.node, "after removal").await;
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end {
            assert!(!notes.holds(&removed.node, "after removal").await);
            assert!(!notes.holds(&services.node, "from the removed").await);
            assert!(!notes.holds(&kept.node, "from the removed").await);
            sleep(Duration::from_millis(250)).await;
        }
        assert!(
            notes.holds(&removed.node, "live").await,
            "a removed Node keeps its data"
        );
        let list = services.list().await;
        let names = list["devices"]
            .as_array()
            .expect("devices")
            .iter()
            .map(|device| text(&device["name"]))
            .collect::<Vec<_>>();
        assert_eq!(names, ["My Node", "Kept"]);
        eventually("the other member did not learn the removal", async || {
            !kept
                .group
                .members()
                .await
                .iter()
                .any(|member| member.id == removed.id)
        })
        .await;
        removed.stop().await;
        kept.stop().await;
        services.stop().await;
    });
}

#[test]
fn names_and_rules_reach_the_other_node() {
    on_large_stack(async || {
        let services = Services::start().await;
        let member = Member::join(&services, "Old name", everything()).await;
        let path = format!("/devices/{}", member.id);
        let (status, body) = services
            .admin(Method::PATCH, &path, json!({"name": " New name "}))
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        let application = Id::now_v7().to_string();
        let user = Id::now_v7().to_string();
        let rule = json!({"applications": [application], "users": [user]});
        let (status, body) = services
            .admin(Method::PUT, &format!("{path}/rule"), rule.clone())
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        assert_eq!(services.list().await["devices"][1]["rule"], rule);
        eventually("the change did not reach the Node", async || {
            member.group.members().await.iter().any(|known| {
                known.id == member.id
                    && known.name == "New name"
                    && known.applications == [application.clone()]
                    && known.users == [user.clone()]
            })
        })
        .await;

        // A limited Node gets no application data until Sync Rules filter Resources.
        let notes = Notes::create(&services.node).await;
        notes.write(&services.node, "hidden").await;
        sleep(Duration::from_secs(5)).await;
        assert!(!notes.holds(&member.node, "hidden").await);
        // Without the limit it gets everything again.
        let (status, body) = services
            .admin(Method::PUT, &format!("{path}/rule"), everything())
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        notes.arrives(&member.node, "hidden").await;

        for (path, body) in [
            (path.clone(), json!({"name": "  "})),
            (path.clone(), json!({"name": "x".repeat(513)})),
            (
                format!("{path}/rule"),
                json!({"applications": [application, application], "users": []}),
            ),
        ] {
            let method = if path.ends_with("/rule") {
                Method::PUT
            } else {
                Method::PATCH
            };
            let (status, _) = services.admin(method, &path, body.clone()).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        }
        member.stop().await;
        services.stop().await;
    });
}

#[test]
fn the_services_node_cannot_be_limited_or_removed() {
    on_large_stack(async || {
        let services = Services::start().await;
        let id = text(&services.list().await["devices"][0]["id"]);
        let limited = json!({"applications": [Id::now_v7()], "users": []});
        let (status, _) = services
            .admin(Method::PUT, &format!("/devices/{id}/rule"), limited)
            .await;
        assert_eq!(status, StatusCode::CONFLICT);
        let (status, _) = services
            .admin(Method::DELETE, &format!("/devices/{id}"), Value::Null)
            .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(services.list().await["devices"][0]["rule"], everything());
        let unknown = Id::now_v7();
        for (method, path, body) in [
            (Method::DELETE, format!("/devices/{unknown}"), Value::Null),
            (
                Method::PATCH,
                format!("/devices/{unknown}"),
                json!({"name": "Name"}),
            ),
            (
                Method::PUT,
                format!("/devices/{unknown}/rule"),
                everything(),
            ),
        ] {
            let (status, _) = services.admin(method, &path, body).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        }
        services.stop().await;
    });
}

#[test]
fn each_operation_needs_its_own_permission() {
    on_large_stack(async || {
        let services = Services::start().await;
        let id = Id::now_v7();
        let key = SecretKey::generate().public().to_string();
        let operations = [
            (
                "management.devices.read",
                Method::GET,
                "/devices".to_owned(),
                Value::Null,
                StatusCode::OK,
            ),
            (
                "management.devices.enroll",
                Method::POST,
                "/devices".to_owned(),
                Value::Null,
                StatusCode::OK,
            ),
            (
                "management.devices.enroll",
                Method::POST,
                format!("/devices/{id}/confirm"),
                json!({"publicKey": key, "rule": everything()}),
                StatusCode::NOT_FOUND,
            ),
            (
                "management.devices.rename",
                Method::PATCH,
                format!("/devices/{id}"),
                json!({"name": "Name"}),
                StatusCode::NOT_FOUND,
            ),
            (
                "management.devices.set_rule",
                Method::PUT,
                format!("/devices/{id}/rule"),
                everything(),
                StatusCode::NOT_FOUND,
            ),
            (
                "management.devices.revoke",
                Method::DELETE,
                format!("/devices/{id}"),
                Value::Null,
                StatusCode::NOT_FOUND,
            ),
        ];
        let mut granted: Vec<&str> = operations.iter().map(|operation| operation.0).collect();
        granted.dedup();
        for permission in granted {
            let user = services.user_with(permission).await;
            for (needed, method, path, body, allowed) in &operations {
                let (status, response) = services
                    .call(&user, method.clone(), path, body.clone())
                    .await;
                let expected = if *needed == permission {
                    *allowed
                } else {
                    StatusCode::FORBIDDEN
                };
                assert_eq!(
                    status, expected,
                    "{permission} on {method} {path}: {response}"
                );
            }
        }
        let administrator = services.administrator.replace("user:", "other-audience:");
        for token in [
            "unknown",
            administrator.as_str(),
            "storage:management.device.list",
        ] {
            for (_, method, path, body, _) in &operations[1..] {
                let (status, _) = services
                    .call(token, method.clone(), path, body.clone())
                    .await;
                assert_eq!(
                    status,
                    StatusCode::UNAUTHORIZED,
                    "{token} on {method} {path}"
                );
            }
        }
        services.stop().await;
    });
}

#[test]
fn storage_reads_the_nodes_but_not_the_open_invitations() {
    on_large_stack(async || {
        let services = Services::start().await;
        services.invite().await;
        let administrator = services.administrator.replace("user:", "other-audience:");
        let (status, list) = services
            .call(
                "storage:management.device.list",
                Method::GET,
                "/devices",
                Value::Null,
            )
            .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(list["devices"].as_array().expect("devices").len(), 1);
        assert_eq!(list["invitations"], json!([]));
        for token in ["storage:other", "unknown", administrator.as_str()] {
            let (status, _) = services
                .call(token, Method::GET, "/devices", Value::Null)
                .await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{token}");
        }
        services.stop().await;
    });
}

#[test]
fn a_node_holds_at_most_eight_open_invitations() {
    on_large_stack(async || {
        let services = Services::start().await;
        let (first, _) = services.invite().await;
        for _ in 1..8 {
            services.invite().await;
        }
        let (status, _) = services.admin(Method::POST, "/devices", Value::Null).await;
        assert_eq!(status, StatusCode::CONFLICT);
        let (status, _) = services
            .admin(Method::DELETE, &format!("/devices/{first}"), Value::Null)
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        services.invite().await;
        services.stop().await;
    });
}
