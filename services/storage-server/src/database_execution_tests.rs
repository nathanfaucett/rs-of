use std::{fs, sync::Arc};

use db::adapters::EmbeddedDatabase;
use device_service::ReplicaStorage;

use iroh::protocol::ProtocolHandler;
use iroh_chain::{EndpointIdStore, Server};
use of_model::contract::replication::SelectedResource;
use of_model::id::Id;

use storage_service::database_runtime::DatabaseRuntime;
use tokio_util::sync::CancellationToken;

use super::{AuthorizedTransport, FrameAuthorizer, KvAuthorizedTransport, Namespace, check_apply};
use crate::execution_test_support::{DomainNode, Gate, IrohPair, TestDirectory, sql};

struct Fixture {
    peers: IrohPair,
    nodes: [DomainNode; 2],
    runtimes: [Arc<DatabaseRuntime>; 2],
    databases: [Arc<ofdb_sql::Database>; 2],
    kv: [Arc<ofdb_kv::Database>; 2],
    resource: SelectedResource,
    kv_resource: SelectedResource,
    _directory: TestDirectory,
}
async fn open_database_owner(node: &DomainNode, shared: bool) -> Arc<DatabaseRuntime> {
    let replica_storage = ReplicaStorage::Explicit(node.root.join("replicas"));
    let replica_root = replica_storage
        .prepare(false)
        .expect("Device Replica root")
        .to_owned();
    let control = node.root.join("storage");
    Arc::new(if shared {
        let host = Box::pin(EmbeddedDatabase::open(&control))
            .await
            .expect("Node control store");
        DatabaseRuntime::with_shared_control(host.storage(), host.client(), replica_root)
            .expect("shared-control Storage owner")
    } else {
        DatabaseRuntime::new(control, replica_root).expect("standalone Storage owner")
    })
}

impl Fixture {
    async fn new() -> Self {
        Self::with_control(false).await
    }

    async fn with_control(shared: bool) -> Self {
        let directory = TestDirectory::new();
        let peers = IrohPair::new().await;
        let nodes = DomainNode::pair(&directory.0, peers.ids()).await;
        let owner = nodes[0].owner;
        let scope = Namespace {
            owner_subject: owner.to_string(),
            application_id: Id::now_v7(),
        };
        for node in &nodes {
            fs::create_dir(node.root.join("replicas")).expect("test Replica root");
        }
        let left = open_database_owner(&nodes[0], shared).await;
        let right = open_database_owner(&nodes[1], shared).await;
        let (catalog, a) = left.create(&scope, None).expect("actual resource");
        let b = right
            .open_selected(&scope, catalog.id)
            .expect("selected resource")
            .expect("right database");
        let kv_scope = Namespace {
            owner_subject: scope.owner_subject.clone(),
            application_id: Id::now_v7(),
        };
        let kv_id = of_model::storage::database_resource::DatabaseId::now_v7();
        let kv = [
            left.open_kv_selected(&kv_scope, kv_id)
                .expect("left KV")
                .expect("KV"),
            right
                .open_kv_selected(&kv_scope, kv_id)
                .expect("right KV")
                .expect("KV"),
        ];
        let resource = SelectedResource {
            owner_subject: scope.owner_subject,
            application_id: scope.application_id.to_string(),
            kind: "sql".into(),
            resource_id: catalog.id.to_string(),
        };
        let kv_resource = SelectedResource {
            kind: "kv".into(),
            resource_id: kv_id.to_string(),
            owner_subject: kv_scope.owner_subject,
            application_id: kv_scope.application_id.to_string(),
        };
        nodes[0].select(&resource).await;
        nodes[0].select(&kv_resource).await;
        nodes[1]
            .management
            .import_history(
                nodes[0]
                    .management
                    .export_history()
                    .await
                    .expect("Selection history"),
            )
            .await
            .expect("peer learns both Selections");
        Self {
            peers,
            nodes,
            runtimes: [left, right],
            databases: [a, b],
            kv,
            resource,
            kv_resource,
            _directory: directory,
        }
    }
    fn authorize(&self, side: usize) -> FrameAuthorizer {
        self.authorize_kind(side, &self.resource)
    }
    fn authorize_kind(&self, side: usize, resource: &SelectedResource) -> FrameAuthorizer {
        let owner = self.nodes[side].authorizer();
        let local = self.peers.ids()[side];
        let remote = self.peers.connections[side].remote_id();
        let resource = resource.clone();
        Arc::new(move || {
            let owner = owner.clone();
            let resource = resource.clone();
            Box::pin(async move { owner.authorize(local, remote, &resource).await })
        })
    }
    async fn transports(&self, resource: &SelectedResource) -> [AuthorizedTransport; 2] {
        let [left, right] = self.peers.streams().await;
        [
            AuthorizedTransport {
                transport: left,
                authorize: self.authorize_kind(0, resource),
            },
            AuthorizedTransport {
                transport: right,
                authorize: self.authorize_kind(1, resource),
            },
        ]
    }
    async fn sync_sql(&self, role: ofdb_sql::history::SyncRole) {
        let [mut source, mut target] = self.transports(&self.resource).await;
        let config = ofdb_sql::history::SessionConfig::default();
        let (a, b) = tokio::join!(
            Box::pin(self.databases[0].exchange_resource_history(
                &mut source,
                &config,
                sql_opposite(role),
                || check_apply(self.authorize(0), CancellationToken::new())
            )),
            Box::pin(self.databases[1].exchange_resource_history(
                &mut target,
                &config,
                role,
                || check_apply(self.authorize(1), CancellationToken::new())
            )),
        );
        a.expect("authorized source SQL sync");
        b.expect("authorized target SQL sync");
    }
    async fn retry_kv(&self, receiver_role: ofdb_kv::history::SyncRole) {
        let [mut left, mut right] = self.transports(&self.kv_resource).await;
        let config = ofdb_kv::history::Config {
            max_snapshots_per_batch: 1,
            ..Default::default()
        };
        let mut left_kv = KvAuthorizedTransport {
            transport: &mut left,
        };
        let mut right_kv = KvAuthorizedTransport {
            transport: &mut right,
        };
        let (a, b) = tokio::join!(
            self.kv[0].exchange_history(&mut left_kv, opposite(receiver_role), config, || {
                check_apply(
                    self.authorize_kind(0, &self.kv_resource),
                    CancellationToken::new(),
                )
            }),
            self.kv[1].exchange_history(&mut right_kv, receiver_role, config, || check_apply(
                self.authorize_kind(1, &self.kv_resource),
                CancellationToken::new()
            )),
        );
        a.expect("authorized source retry");
        b.expect("authorized receiver retry");
    }
}
fn opposite(role: ofdb_kv::history::SyncRole) -> ofdb_kv::history::SyncRole {
    match role {
        ofdb_kv::history::SyncRole::Initiator => ofdb_kv::history::SyncRole::Responder,
        ofdb_kv::history::SyncRole::Responder => ofdb_kv::history::SyncRole::Initiator,
    }
}

fn sql_opposite(role: ofdb_sql::history::SyncRole) -> ofdb_sql::history::SyncRole {
    match role {
        ofdb_sql::history::SyncRole::Initiator => ofdb_sql::history::SyncRole::Responder,
        ofdb_sql::history::SyncRole::Responder => ofdb_sql::history::SyncRole::Initiator,
    }
}
async fn values(database: &ofdb_sql::Database) -> Vec<ofdb_sql::Value> {
    database
        .client()
        .translate_and_execute(
            "SELECT value FROM documents ORDER BY value",
            &ofdb_sql::SqlTranslator,
        )
        .await
        .expect("public SQL observation")[0]
        .rows
        .iter()
        .map(|row| row.values[0].clone())
        .collect()
}

async fn production_session(fixture: &Fixture) -> std::io::Result<()> {
    production_session_claim(fixture, 0, &fixture.resource).await
}

async fn production_session_claim(
    fixture: &Fixture,
    source: usize,
    resource: &SelectedResource,
) -> std::io::Result<()> {
    let descriptor = super::descriptor(resource).expect("database descriptor");
    let kind = descriptor.kind;
    let authorize = fixture.authorize_kind(source, resource);
    let (mut send, mut recv) = fixture.peers.connections[source]
        .open_bi()
        .await
        .map_err(std::io::Error::other)?;
    send.write_all(&[crate::data_protocol::DATABASE_STREAM_KIND])
        .await
        .map_err(std::io::Error::other)?;
    super::write_frame(
        &mut send,
        &serde_json::to_vec(&super::DatabaseSyncHandshake {
            resource: descriptor,
            deleted: false,
        })
        .map_err(std::io::Error::other)?,
    )
    .await?;
    if super::read_frame(&mut recv, 4096).await? != b"OK" {
        return Err(std::io::Error::other("invalid acknowledgement"));
    }
    let mut transport = AuthorizedTransport {
        transport: db::database_transport::DatabaseTransport::new(send, recv),
        authorize: authorize.clone(),
    };
    match kind {
        super::DatabaseKind::Sql => fixture.databases[source]
            .exchange_resource_history(
                &mut transport,
                &ofdb_sql::history::SessionConfig::default(),
                ofdb_sql::history::SyncRole::Initiator,
                || check_apply(authorize.clone(), CancellationToken::new()),
            )
            .await
            .map(|_| ())
            .map_err(super::sql_sync_error),
        super::DatabaseKind::Kv => fixture.kv[source]
            .exchange_history(
                &mut KvAuthorizedTransport {
                    transport: &mut transport,
                },
                ofdb_kv::history::SyncRole::Initiator,
                ofdb_kv::history::Config::default(),
                || check_apply(authorize.clone(), CancellationToken::new()),
            )
            .await
            .map_err(super::kv_sync_error),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_selected_production_data_handler_uses_injected_local_policy_on_existing_connection() {
    assert_native_replica_workflow(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_sql_and_kv_replicas_use_device_roots_with_shared_node_control() {
    assert_native_replica_workflow(true).await;
}

async fn assert_native_replica_workflow(shared: bool) {
    tokio::time::timeout(std::time::Duration::from_secs(240), Box::pin(async {
        let fixture = Fixture::with_control(shared).await;
        let peers = EndpointIdStore::default(); peers.add(fixture.peers.ids()[0]);
        let server = Server::new(fixture.peers.endpoints[1].clone(), peers);
        let authorizer = fixture.nodes[1].authorizer();
        let cancellation = CancellationToken::new();
        let database = super::DatabaseProtocolHandler::new(server.clone(), authorizer.clone(), fixture.runtimes[1].clone(), cancellation.clone());
        let filesystem = crate::storage_protocol::StorageProtocolHandler::new(server, authorizer, Arc::new(storage_service::scoped_file_system::ScopedFileSystemRuntime::new(fixture.nodes[1].root.join("unused-filesystems"), fixture.nodes[1].root.join("replicas"), fixture.peers.ids()[1]).expect("filesystem runtime")), cancellation.clone());
        let handler = crate::data_protocol::DataProtocolHandler::new(database, filesystem, cancellation.clone());
        let connection = fixture.peers.connections[1].clone();
        let task = tokio::spawn(async move { handler.accept(connection).await });
        sql(&fixture.databases[0], "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); INSERT INTO documents (value) VALUES ('kept'), ('removed-offline'), ('retained-sql-payload')").await;
        fixture.kv[1].client().set("from-right", ofdb_kv::Value::Text("device-right-retained-KV".into()), None).await.expect("local right KV write");
        production_session(&fixture).await.expect("actual handler allows locally selected resource without remote authority");
        assert!(fixture.kv[0].client().get("from-right").await.expect("read KV").is_none());
        let (mut stalled_send, mut stalled_recv) = fixture.peers.connections[0].open_bi().await.expect("stalled SQL stream");
        stalled_send.write_all(&[crate::data_protocol::DATABASE_STREAM_KIND]).await.expect("database stream kind");
        super::write_frame(&mut stalled_send, &serde_json::to_vec(&super::DatabaseSyncHandshake {
            resource: super::descriptor(&fixture.resource).expect("SQL descriptor"),
            deleted: false,
        }).expect("SQL handshake")).await.expect("send SQL handshake");
        assert_eq!(super::read_frame(&mut stalled_recv, 4096).await.expect("SQL admitted"), b"OK");
        fixture.kv[0].client().set("independent", ofdb_kv::Value::Integer(42), None).await.expect("KV write while SQL is stalled");
        tokio::time::timeout(std::time::Duration::from_secs(10), production_session_claim(&fixture, 0, &fixture.kv_resource))
            .await.expect("KV cannot wait for stalled SQL").expect("independent KV transfer");
        assert_eq!(fixture.kv[1].client().get("independent").await.expect("replicated KV"), Some(ofdb_kv::Value::Integer(42)));
        assert_eq!(fixture.kv[0].client().get("from-right").await.expect("reverse KV"), Some(ofdb_kv::Value::Text("device-right-retained-KV".into())));
        stalled_send.reset(0u32.into()).expect("interrupt admitted SQL");
        drop(stalled_recv);
        assert_eq!(fixture.kv[1].client().get("independent").await.expect("KV after SQL interruption"), Some(ofdb_kv::Value::Integer(42)));
        fixture.nodes[1].restrict(0, false).await;
        sql(&fixture.databases[0], "INSERT INTO documents (value) VALUES ('denied')").await;
        assert!(production_session(&fixture).await.is_err(), "actual handler rejects the next stream on its already-open connection");
        assert_eq!(values(&fixture.databases[1]).await, ["kept", "removed-offline", "retained-sql-payload"].map(|value| ofdb_sql::Value::Text(value.into())));
        fixture.nodes[1].restrict(0, true).await;
        production_session(&fixture).await.expect("same connection retries when local policy permits");
        assert_eq!(values(&fixture.databases[0]).await, values(&fixture.databases[1]).await);
        let scope = Namespace {
            owner_subject: fixture.resource.owner_subject.clone(),
            application_id: fixture.resource.application_id.parse().expect("Application"),
        };
        let (unregistered, _) = fixture.runtimes[0].create(&scope, None).expect("source Resource");
        let selected = SelectedResource {
            resource_id: unregistered.id.to_string(),
            ..fixture.resource.clone()
        };
        for node in &fixture.nodes {
            node.select(&selected).await;
        }
        let receiver = &fixture.runtimes[1];
        let unselected_kv = SelectedResource { kind: "kv".into(), ..selected.clone() };
        assert!(production_session_claim(&fixture, 0, &unselected_kv).await.is_err(), "SQL selection cannot authorize the same ID as KV");
        assert!(receiver.get_kv(&scope, unregistered.id).expect("KV catalog lookup").is_none());
        assert!(receiver.get(&scope, unregistered.id).expect("receiver lookup").is_none());
        assert!(!receiver.is_tombstoned(&scope, unregistered.id).expect("receiver lifecycle"));
        assert!(fixture.runtimes[0].delete(&scope, unregistered.id).expect("source deletion"));
        let (mut send, mut recv) = fixture.peers.connections[0].open_bi().await.expect("deletion stream");
        send.write_all(&[crate::data_protocol::DATABASE_STREAM_KIND]).await.expect("database stream kind");
        super::write_frame(&mut send, &serde_json::to_vec(&super::DatabaseSyncHandshake {
            resource: super::descriptor(&selected).expect("SQL descriptor"),
            deleted: true,
        }).expect("deletion handshake")).await.expect("send deletion");
        assert_eq!(super::read_frame(&mut recv, 4096).await.expect("deletion acknowledged"), b"OK");
        assert!(receiver.is_tombstoned(&scope, unregistered.id).expect("learned deletion"));
        assert!(receiver.open_existing(&scope, unregistered.id).expect("lookup deleted Resource").is_none());
        assert!(receiver.open_selected(&scope, unregistered.id).expect("deny SQL provisioning").is_none());
        assert!(!receiver.is_kv_tombstoned(&scope, unregistered.id).expect("SQL deletion did not tombstone KV"));
        drop(send);
        drop(recv);
        sql(&fixture.databases[0], "DELETE FROM documents WHERE value = 'removed-offline'; INSERT INTO documents (value) VALUES ('offline-left')").await;
        sql(&fixture.databases[1], "INSERT INTO documents (value) VALUES ('offline-right')").await;
        let right_root = fixture.nodes[1].root.join("replicas");
        let detached = fixture.nodes[1].root.join("detached-replicas");
        fs::rename(&right_root, &detached).expect("detach Device Replica root");
        assert!(production_session(&fixture).await.is_err(), "DATA must reject the unavailable root");
        assert!(!right_root.exists(), "failed sync must not recreate the Replica root");
        fs::rename(detached, right_root).expect("restore original Replica root");
        let expected = ["denied", "kept", "offline-left", "offline-right", "retained-sql-payload"]
            .map(|value| ofdb_sql::Value::Text(value.into()));
        assert_eq!(values(&fixture.databases[0]).await, ["denied", "kept", "offline-left", "retained-sql-payload"].map(|value| ofdb_sql::Value::Text(value.into())));
        assert_eq!(values(&fixture.databases[1]).await, ["denied", "kept", "offline-right", "removed-offline", "retained-sql-payload"].map(|value| ofdb_sql::Value::Text(value.into())));
        production_session(&fixture).await.expect("exchange concurrent offline writes");
        assert_eq!(values(&fixture.databases[0]).await, expected);
        assert_eq!(values(&fixture.databases[1]).await, expected);
        let id = fixture.resource.resource_id.parse().expect("Resource ID");
        let same_id_kv = SelectedResource { kind: "kv".into(), ..fixture.resource.clone() };
        for node in &fixture.nodes {
            node.select(&same_id_kv).await;
        }
        let (mut send, mut recv) = fixture.peers.connections[0].open_bi().await.expect("KV deletion stream");
        send.write_all(&[crate::data_protocol::DATABASE_STREAM_KIND]).await.expect("database stream kind");
        super::write_frame(&mut send, &serde_json::to_vec(&super::DatabaseSyncHandshake {
            resource: super::descriptor(&same_id_kv).expect("KV descriptor"),
            deleted: true,
        }).expect("KV deletion handshake")).await.expect("send KV deletion");
        assert_eq!(super::read_frame(&mut recv, 4096).await.expect("KV deletion acknowledged"), b"OK");
        assert!(receiver.is_kv_tombstoned(&scope, id).expect("learned KV deletion"));
        assert!(receiver.open_kv_selected(&scope, id).expect("KV copy lookup").is_none());
        assert!(receiver.get(&scope, id).expect("SQL lookup").is_some());
        drop(send);
        drop(recv);
        let kv_id = fixture.kv_resource.resource_id.parse().expect("KV Resource ID");
        let kv_scope = Namespace {
            owner_subject: fixture.kv_resource.owner_subject.clone(),
            application_id: fixture.kv_resource.application_id.parse().expect("KV Application"),
        };
        let left_kv = fixture.kv[0].client();
        left_kv.delete("from-right").await.expect("offline KV deletion");
        left_kv.delete("independent").await.expect("retire the old generation");
        left_kv.set("independent", ofdb_kv::Value::Integer(43), None).await.expect("recreate the key offline");
        drop(left_kv);
        fixture.kv[1].client().set("right-offline", ofdb_kv::Value::Integer(7), None).await.expect("offline KV write");
        assert!(fixture.kv[0].client().get("right-offline").await.expect("left offline state").is_none());
        assert!(fixture.kv[1].client().get("from-right").await.expect("right stale state").is_some());
        assert_eq!(fixture.kv[1].client().get("independent").await.expect("right stale generation"), Some(ofdb_kv::Value::Integer(42)));
        production_session_claim(&fixture, 0, &fixture.kv_resource).await.expect("reconcile KV history");
        for node in &fixture.nodes {
            let namespace = node.root.join("replicas/databases").join(&scope.owner_subject).join(scope.application_id.to_string());
            assert!(namespace.join(format!("{id}.redb")).is_file());
            let kv_namespace = node.root.join("replicas/databases").join(&kv_scope.owner_subject).join(kv_scope.application_id.to_string());
            assert!(kv_namespace.join(format!("{kv_id}.kv.redb")).is_file());
            assert!(!namespace.join(format!("{kv_id}.kv.redb")).exists());
            assert!(!kv_namespace.join(format!("{id}.redb")).exists());
            assert!(!node.root.join("sync-staging").exists());
            assert!(!node.root.join("storage/sync-staging").exists());
            assert!(!namespace.join(format!("{id}.kv.redb")).exists());
            assert!(!namespace.join(format!("{kv_id}.redb")).exists());
        }
        cancellation.cancel(); task.await.expect("DATA handler joins").expect("clean handler shutdown");
        let Fixture { peers, nodes, runtimes, databases, kv, _directory, .. } = fixture;
        peers.close().await;
        drop(kv);
        drop(databases);
        drop(runtimes);
        for node in &nodes {
            let runtime = open_database_owner(node, shared).await;
            let sql = runtime.open_existing(&scope, id).expect("reopen SQL Replica").expect("SQL owner");
            assert_eq!(values(&sql).await, expected);
            let kv = runtime.open_kv_existing(&kv_scope, kv_id).expect("reopen KV Replica").expect("KV owner");
            assert_eq!(kv.client().get("independent").await.expect("retained new generation"), Some(ofdb_kv::Value::Integer(43)));
            assert_eq!(kv.client().get("right-offline").await.expect("retained offline KV write"), Some(ofdb_kv::Value::Integer(7)));
            assert!(kv.client().get("from-right").await.expect("retained KV deletion").is_none());
            drop(kv);
            drop(sql);
            drop(runtime);
            if shared {
                let host = fs::read(node.root.join("storage/unified.redb")).expect("Node control store");
                for content in [b"device-right-retained-KV".as_slice(), b"retained-sql-payload"] {
                    assert!(!host.windows(content.len()).any(|bytes| bytes == content), "Resource content is not stored in the Node host");
                }
            }
        }
    })).await.expect("production DATA callback integration completes");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn delayed_http_policy_cannot_release_database_frame_after_local_denial() {
    use axum::{
        Json,
        extract::Path,
        http::HeaderMap,
        routing::{get, post},
    };
    use ofdb_sql::history::SyncTransport;

    tokio::time::timeout(std::time::Duration::from_secs(120), async {
        for denial in ["resource", "owner", "cancellation"] {
            let fixture = Fixture::new().await;
            let gate = Gate::default();
            let response_gate = gate.clone();
            let ids = fixture.peers.ids();
            let devices = fixture.nodes[0].devices;
            let selected = fixture.resource.clone();
            let app = axum::Router::new()
                .route("/oauth2/token", post(|| async { Json(serde_json::json!({
                    "access_token":"service-token", "token_type":"Bearer", "expires_in":300,
                    "scope":"management.device.list management.replication.read management.replication.admit", "iss":"https://idp.example"
                })) }))
                .route("/replication/devices/{endpoint}/selections", get(move |Path(endpoint): Path<String>, headers: HeaderMap| {
                    let gate = response_gate.clone();
                    let selected = selected.clone();
                    async move {
                        assert_eq!(headers["authorization"], "Bearer service-token");
                        let side = ids.iter().position(|id| id.to_string() == endpoint).expect("authenticated fixture endpoint");
                        let response = serde_json::json!({
                            "deviceId": devices[side].to_string(), "endpointId": endpoint,
                            "ownerSubject": selected.owner_subject, "adminAllowed":true, "resources":[selected]
                        });
                        if side == 1 { gate.pause().await; }
                        Json(response)
                    }
                }));
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind Management policy fixture");
            let base = format!("http://{}", listener.local_addr().expect("Management address"));
            let http = tokio::spawn(async move { axum::serve(listener, app).await.expect("serve current policy") });
            let policy = crate::local_replication_authorizer::LocalReplicationAuthorizer::from_device_client(crate::device_client::DeviceClient::new(
                &base, &base, "storage-client", "storage-secret", "https://idp.example", "management-api",
            ).expect("authenticated Management client"));
            let cancellation = CancellationToken::new();
            let handler = super::DatabaseProtocolHandler::new(
                Server::new(fixture.peers.endpoints[0].clone(), { let peers = EndpointIdStore::default(); peers.add(fixture.peers.ids()[1]); peers }),
                policy, fixture.runtimes[0].clone(), cancellation.clone(),
            );
            let resource = super::descriptor(&fixture.resource).expect("SQL descriptor");
            let connection = fixture.peers.connections[0].clone();
            let authorize: FrameAuthorizer = Arc::new(move || {
                let handler = handler.clone(); let resource = resource.clone(); let connection = connection.clone();
                Box::pin(async move { handler.authorize(&resource, &connection).await })
            });
            let [source, mut target] = fixture.peers.streams().await;
            let sender = tokio::spawn(async move {
                let mut transport = AuthorizedTransport { transport: source, authorize };
                transport.send(b"must-not-disclose".to_vec()).await
            });
            gate.reached().await;
            let scope = Namespace {
                owner_subject: fixture.resource.owner_subject.clone(),
                application_id: fixture.resource.application_id.parse().expect("Application"),
            };
            let id = fixture.resource.resource_id.parse().expect("database ID");
            match denial {
                "resource" => fixture.runtimes[0].remove_local_copy(&scope, id).await.expect("retire SQL copy"),
                "owner" => fixture.runtimes[0].remove_owner_copies(&scope.owner_subject).await.expect("retire owner copies"),
                _ => cancellation.cancel(),
            }
            gate.release();
            let result = sender.await.expect("join queued frame sender");
            assert_eq!(result.expect_err("delayed approval cannot bypass local denial").kind(), std::io::ErrorKind::PermissionDenied, "{denial}");
            assert!(target.receive().await.is_err(), "no database frame reaches socket after {denial}");
            http.abort(); let _ = http.await;
            fixture.peers.close().await;
        }
    }).await.expect("bounded delayed policy database regression");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_production_database_retirement_denies_existing_connection_with_selection_still_allowed()
 {
    tokio::time::timeout(std::time::Duration::from_secs(120), async {
        let fixture = Fixture::new().await;
        let peers = EndpointIdStore::default();
        peers.add(fixture.peers.ids()[0]);
        let server = Server::new(fixture.peers.endpoints[1].clone(), peers);
        let authorizer = fixture.nodes[1].authorizer();
        let cancellation = CancellationToken::new();
        let database = super::DatabaseProtocolHandler::new(
            server.clone(),
            authorizer.clone(),
            fixture.runtimes[1].clone(),
            cancellation.clone(),
        );
        let filesystem = crate::storage_protocol::StorageProtocolHandler::new(
            server,
            authorizer,
            Arc::new(
                storage_service::scoped_file_system::ScopedFileSystemRuntime::new(
                    fixture.nodes[1].root.join("unused-filesystems"),
                    fixture.nodes[1].root.join("replicas"),
                    fixture.peers.ids()[1],
                )
                .expect("filesystem runtime"),
            ),
            cancellation.clone(),
        );
        let handler = crate::data_protocol::DataProtocolHandler::new(
            database,
            filesystem,
            cancellation.clone(),
        );
        let connection = fixture.peers.connections[1].clone();
        let task = tokio::spawn(async move { handler.accept(connection).await });
        let scope = Namespace {
            owner_subject: fixture.resource.owner_subject.clone(),
            application_id: fixture
                .resource
                .application_id
                .parse()
                .expect("Application"),
        };
        let id = fixture.resource.resource_id.parse().expect("resource ID");
        let before = fixture.databases[0]
            .history_manifest()
            .await
            .expect("source state");
        assert!(
            fixture.nodes[1]
                .authorizer()
                .authorize(
                    fixture.peers.ids()[1],
                    fixture.peers.ids()[0],
                    &fixture.resource
                )
                .await
        );
        fixture.runtimes[1]
            .remove_local_copy(&scope, id)
            .await
            .expect("SQL copy retirement completes");
        assert!(
            production_session(&fixture).await.is_err(),
            "pending cleanup denies DATA even with unchanged allowed selections"
        );
        assert_eq!(
            fixture.databases[0]
                .history_manifest()
                .await
                .expect("source retained"),
            before
        );
        assert!(
            !fixture.runtimes[1]
                .is_tombstoned(&scope, id)
                .expect("catalog survives")
        );
        cancellation.cancel();
        task.await.expect("DATA task").expect("shutdown");
        fixture.peers.close().await;
    })
    .await
    .expect("bounded retirement integration");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_production_database_admission_checks_identity_both_selections_and_local_failure() {
    tokio::time::timeout(std::time::Duration::from_secs(600), async {
        let started = std::time::Instant::now();
        for receiver in 0..2 {
            let fixture = Fixture::new().await;
            let source = 1 - receiver;
            sql(&fixture.databases[source], "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); INSERT INTO documents (value) VALUES ('retained')").await;
            fixture.kv[source].client().set("retained", ofdb_kv::Value::Integer(1), None).await.expect("native KV source");
            eprintln!("admission receiver {receiver}: initialized {:?}", started.elapsed());
            let peers = EndpointIdStore::default(); peers.add(fixture.peers.ids()[source]);
            let server = Server::new(fixture.peers.endpoints[receiver].clone(), peers);
            assert!(server.peers().ids().contains(&fixture.peers.ids()[source]));
            let authorizer = fixture.nodes[receiver].authorizer();
            let cancellation = CancellationToken::new();
            let database = super::DatabaseProtocolHandler::new(server.clone(), authorizer.clone(), fixture.runtimes[receiver].clone(), cancellation.clone());
            let filesystem = crate::storage_protocol::StorageProtocolHandler::new(server, authorizer, Arc::new(storage_service::scoped_file_system::ScopedFileSystemRuntime::new(fixture.nodes[receiver].root.join("unused-files"), fixture.nodes[receiver].root.join("replicas"), fixture.peers.ids()[receiver]).expect("filesystem runtime")), cancellation.clone());
            let handler = crate::data_protocol::DataProtocolHandler::new(database, filesystem, cancellation.clone());
            let connection = fixture.peers.connections[receiver].clone();
            let task = tokio::spawn(async move { handler.accept(connection).await });

            production_session_claim(&fixture, source, &fixture.resource).await.expect("current native state permits SQL without HTTP");
            production_session_claim(&fixture, source, &fixture.kv_resource).await.expect("current native state permits KV without HTTP");
            eprintln!("admission receiver {receiver}: positive {:?}", started.elapsed());
            for field in 0..3 {
                let mut claimed = fixture.resource.clone();
                match field { 0 => claimed.owner_subject = Id::now_v7().to_string(), 1 => claimed.application_id = Id::now_v7().to_string(), _ => claimed.resource_id = Id::now_v7().to_string() }
                assert!(production_session_claim(&fixture, source, &claimed).await.is_err(), "forged namespace/target claim cannot replace local evidence");
            }
            for device in 0..2 {
                let node = &fixture.nodes[receiver];
                let peer = &fixture.nodes[source];
                let application_id = fixture.resource.application_id.parse().expect("Application ID");
                let resource_id: Id = fixture.resource.resource_id.parse().expect("database ID");
                let owner = &fixture.resource.owner_subject;
                let policies = device_service::ofdb::DbSelectionPolicyRepo::new(peer.management.client());
                assert!(policies.deselect_resource_owned(peer.devices[device], owner, application_id, "sql", resource_id).await.expect("exact Device deselection"));
                assert!(fixture.authorize(receiver)().await, "receiver has not learned deselection yet");
                node.management.import_history(peer.management.export_history().await.expect("deselection history")).await.expect("learn deselection on receiver");
                assert!(!fixture.authorize(receiver)().await, "receiver denies the learned deselection");
                assert!(production_session_claim(&fixture, source, &fixture.resource).await.is_err(), "both Devices need a current Selection");
                let scope = Namespace { owner_subject: owner.clone(), application_id };
                assert!(fixture.runtimes[0].get(&scope, resource_id).expect("read source catalog").is_some());
                assert!(!fixture.runtimes[receiver].is_tombstoned(&scope, resource_id).expect("read receiver catalog"));
                node.select(&fixture.resource).await;
                peer.management.import_history(node.management.export_history().await.expect("reselection history")).await.expect("learn reselection on peer");
                node.restrict(device, false).await;
                assert!(production_session_claim(&fixture, source, &fixture.resource).await.is_err(), "both independently learned Device restrictions deny");
                node.restrict(device, true).await;
            }
            eprintln!("admission receiver {receiver}: namespace/selections/restrictions denied {:?}", started.elapsed());
            let device = fixture.nodes[receiver].devices[source];
            let forged_endpoint = iroh::SecretKey::generate().public();
            sql(&fixture.nodes[receiver].management, &format!("UPDATE devices SET public_key = '{forged_endpoint}' WHERE id = CAST('{device}' AS UUID)")).await;
            assert!(production_session_claim(&fixture, source, &fixture.resource).await.is_err(), "actual Connection remote_id cannot impersonate another approved endpoint");
            sql(&fixture.nodes[receiver].management, &format!("UPDATE devices SET public_key = '{}' WHERE id = CAST('{device}' AS UUID)", fixture.peers.ids()[source])).await;
            production_session_claim(&fixture, source, &fixture.resource).await.expect("restored exact local binding permits existing-connection retry");
            eprintln!("admission receiver {receiver}: identity restoration {:?}", started.elapsed());
            for device in 0..2 {
                fixture.nodes[receiver].revoke(device).await;
                assert!(production_session_claim(&fixture, source, &fixture.resource).await.is_err(), "both Devices need approval even when both are selected");
                sql(&fixture.nodes[receiver].management, &format!("UPDATE devices SET state = 1, revoked_at = NULL WHERE id = CAST('{}' AS UUID)", fixture.nodes[receiver].devices[device])).await;
                production_session_claim(&fixture, source, &fixture.resource).await.expect("restored approval permits retry");
            }
            sql(&fixture.nodes[receiver].management, "DROP TABLE device_resource_selections").await;
            assert!(production_session_claim(&fixture, source, &fixture.resource).await.is_err(), "failed LOCAL evaluation denies instead of falling back to unreachable HTTP");
            assert_eq!(values(&fixture.databases[receiver]).await, [ofdb_sql::Value::Text("retained".into())]);
            assert_eq!(fixture.kv[receiver].client().scan_all().await.expect("KV retained"), vec![("retained".into(), ofdb_kv::Value::Integer(1))]);
            cancellation.cancel(); task.await.expect("production handler joins").expect("clean shutdown");
            fixture.peers.close().await;
            eprintln!("admission receiver {receiver}: local failure preserved stores {:?}", started.elapsed());
        }
    }).await.expect("real production admission cases complete");
}

struct QueuedPayload {
    transport: AuthorizedTransport,
    gate: Gate,
    paused: bool,
}
impl ofdb_sql::history::SyncTransport for QueuedPayload {
    type Error = std::io::Error;
    async fn receive(&mut self) -> std::io::Result<Vec<u8>> {
        ofdb_sql::history::SyncTransport::receive(&mut self.transport).await
    }
    async fn send(&mut self, frame: Vec<u8>) -> std::io::Result<()> {
        let message = postcard::from_bytes::<ofdb_sql::history::SyncMessage>(&frame)
            .expect("actual owner SQL frame");
        if !self.paused
            && matches!(message, ofdb_sql::history::SyncMessage::State(ref rows) if !rows.is_empty())
        {
            self.paused = true;
            self.gate.pause().await;
        }
        ofdb_sql::history::SyncTransport::send(&mut self.transport, frame).await
    }
}
impl ofdb_kv::history::SyncTransport for QueuedPayload {
    type Error = std::io::Error;
    async fn receive(&mut self) -> std::io::Result<Vec<u8>> {
        ofdb_sql::history::SyncTransport::receive(&mut self.transport).await
    }
    async fn send(&mut self, frame: Vec<u8>) -> std::io::Result<()> {
        let message = ofdb_kv::history::decode_frame::<std::io::Error>(
            &frame,
            ofdb_kv::history::Config::default(),
        )
        .expect("actual KV frame");
        if !self.paused
            && matches!(message, ofdb_kv::history::Message::Snapshots(ref rows) if !rows.is_empty())
            || !self.paused
                && matches!(message, ofdb_kv::history::Message::Changes(ref rows) if !rows.is_empty())
        {
            self.paused = true;
            self.gate.pause().await;
        }
        ofdb_sql::history::SyncTransport::send(&mut self.transport, frame).await
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_selected_sql_and_kv_queued_payloads_recheck_native_sender_policy_on_both_peers() {
    tokio::time::timeout(std::time::Duration::from_secs(600), tokio::spawn(async {
        for kv in [false, true] {
            for sender in 0..2 {
                let receiver = 1 - sender;
                let fixture = Fixture::new().await;
                if kv {
                    fixture.kv[sender].client().set("source", ofdb_kv::Value::Integer(7), None).await.expect("native source payload");
                } else {
                    sql(&fixture.databases[sender], "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); INSERT INTO documents (value) VALUES ('source')").await;
                }
                let manifest = fixture.databases[receiver].history_manifest().await.expect("recipient baseline");
                let resource = if kv { &fixture.kv_resource } else { &fixture.resource };
                let [left, right] = fixture.transports(resource).await;
                let (source, mut target) = if sender == 0 { (left, right) } else { (right, left) };
                let gate = Gate::default();
                let mut source = QueuedPayload { transport: source, gate: gate.clone(), paused: false };
                let mut run = Box::pin(async {
                    if kv {
                        let source_role = if sender == 0 { ofdb_kv::history::SyncRole::Initiator } else { ofdb_kv::history::SyncRole::Responder };
                        let (a, b) = tokio::join!(
                            async { let result = fixture.kv[sender].exchange_history(&mut source, source_role, ofdb_kv::history::Config::default(), || check_apply(fixture.authorize_kind(sender, resource), CancellationToken::new())).await; drop(source); result },
                            async { let result = fixture.kv[receiver].exchange_history(&mut KvAuthorizedTransport { transport: &mut target }, opposite(source_role), ofdb_kv::history::Config::default(), || check_apply(fixture.authorize_kind(receiver, resource), CancellationToken::new())).await; drop(target); result },
                        );
                        assert!(matches!(a, Err(ofdb_kv::history::Error::Transport(ref error)) if error.kind() == std::io::ErrorKind::PermissionDenied), "native sender denies its already-prepared KV payload: {a:?}");
                        assert!(b.is_err());
                    } else {
                        let source_role = if sender == 0 { ofdb_sql::history::SyncRole::Initiator } else { ofdb_sql::history::SyncRole::Responder };
                        let config = ofdb_sql::history::SessionConfig::default();
                        let (a, b) = tokio::join!(
                            async { let result = fixture.databases[sender].exchange_resource_history(&mut source, &config, source_role, || check_apply(fixture.authorize_kind(sender, resource), CancellationToken::new())).await; drop(source); result },
                            async { let result = fixture.databases[receiver].exchange_resource_history(&mut target, &config, sql_opposite(source_role), || check_apply(fixture.authorize_kind(receiver, resource), CancellationToken::new())).await; drop(target); result },
                        );
                        assert!(matches!(a, Err(ofdb_sql::history::SyncError::Transport(ref error)) if error.kind() == std::io::ErrorKind::PermissionDenied), "native sender denies its already-prepared SQL payload: {a:?}");
                        b.unwrap_err();
                    }
                });
                tokio::select! { () = gate.reached() => {}, () = &mut run => panic!("actual owner payload did not reach queued send gate") }
                assert_eq!(fixture.databases[receiver].history_manifest().await.expect("no SQL import before release"), manifest);
                assert_eq!(fixture.kv[receiver].client().scan_all().await.expect("no KV import before release"), [] as [(std::string::String, ofdb_kv::Value); 0]);
                fixture.nodes[sender].restrict(if kv { sender } else { receiver }, false).await;
                assert!(fixture.authorize_kind(receiver, resource)().await, "independent recipient still permits its own local view");
                gate.release(); run.await;
                assert_eq!(fixture.databases[receiver].history_manifest().await.expect("denied SQL payload absent"), manifest);
                assert_eq!(fixture.kv[receiver].client().scan_all().await.expect("denied KV payload absent"), [] as [(std::string::String, ofdb_kv::Value); 0]);
                fixture.nodes[sender].restrict(if kv { sender } else { receiver }, true).await;
                if kv {
                    assert_eq!(fixture.kv[sender].client().scan_all().await.expect("source retained"), vec![("source".into(), ofdb_kv::Value::Integer(7))]);
                    fixture.retry_kv(ofdb_kv::history::SyncRole::Responder).await;
                    assert_eq!(fixture.kv[sender].client().scan_all().await.expect("source"), fixture.kv[receiver].client().scan_all().await.expect("same-connection retry"));
                } else {
                    assert_eq!(values(&fixture.databases[sender]).await, [ofdb_sql::Value::Text("source".into())]);
                    fixture.sync_sql(ofdb_sql::history::SyncRole::Responder).await;
                    assert_eq!(values(&fixture.databases[sender]).await, values(&fixture.databases[receiver]).await);
                }
                eprintln!("native queued payload denial and retry: KV={kv}, sender={sender}");
                fixture.peers.close().await;
            }
        }
    })).await.expect("native queued SQL/KV payload tests complete").expect("native queued SQL/KV payload task completes");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_selected_identity_namespace_and_local_evaluation_failures_deny() {
    tokio::time::timeout(std::time::Duration::from_secs(120), async {
        let fixture = Fixture::new().await;
        let authorizer = fixture.nodes[1].authorizer();
        let [remote, local] = fixture.peers.ids();
        assert!(authorizer.authorize(local, remote, &fixture.resource).await);
        for field in 0..4 {
            let mut forged = fixture.resource.clone();
            match field {
                0 => forged.owner_subject = Id::now_v7().to_string(),
                1 => forged.application_id = Id::now_v7().to_string(),
                2 => forged.resource_id = Id::now_v7().to_string(),
                _ => forged.kind = "filesystem".into(),
            }
            assert!(
                !authorizer.authorize(local, remote, &forged).await,
                "exact persisted owner/Application/kind/ID required"
            );
        }
        assert!(
            !authorizer
                .authorize(
                    local,
                    iroh::SecretKey::generate().public(),
                    &fixture.resource
                )
                .await,
            "unapproved/pairing-only endpoint has no selected resource access"
        );
        fixture.nodes[1].revoke(0).await;
        assert!(
            !authorizer.authorize(local, remote, &fixture.resource).await,
            "Device revocation denies transport despite retained policy"
        );
        sql(
            &fixture.nodes[0].management,
            "DROP TABLE device_resource_selections",
        )
        .await;
        assert!(
            fixture.nodes[0]
                .authorizer()
                .selected_resources(remote)
                .await
                .is_err(),
            "failed genuine local policy evaluation propagates"
        );
        assert!(
            !fixture.authorize(0)().await,
            "local policy failure denies execution"
        );
        fixture.peers.close().await;
    })
    .await
    .expect("native identity and policy-failure test completes");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_selected_sql_denies_received_apply_and_retries_on_existing_connection() {
    tokio::time::timeout(std::time::Duration::from_secs(600), async {
        let started = std::time::Instant::now();
        for (device, role) in [ofdb_sql::history::SyncRole::Initiator, ofdb_sql::history::SyncRole::Responder].into_iter().enumerate() {
            let mut fixture = Fixture::new().await;
            eprintln!("SQL {role:?}: initialized {:?}", started.elapsed());
            sql(&fixture.databases[0], "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); INSERT INTO documents (value) VALUES ('kept')").await;
            fixture.sync_sql(role).await;
            eprintln!("SQL {role:?}: baseline synchronized {:?}", started.elapsed());
            sql(&fixture.databases[0], "INSERT INTO documents (value) VALUES ('denied')").await;
            let [mut source, mut target] = fixture.transports(&fixture.resource).await;
            let gate = Gate::default(); let hook_gate = gate.clone();
            let authorize = fixture.authorize(1);
            let config = ofdb_sql::history::SessionConfig::default();
            let mut calls = 0;
            let mut run = Box::pin(async {
                tokio::join!(
                    async {
                        let result = fixture.databases[0].exchange_resource_history(&mut source, &config, sql_opposite(role), || check_apply(fixture.authorize(0), CancellationToken::new())).await;
                        drop(source); result
                    },
                    async {
                        let result = fixture.databases[1].exchange_resource_history(&mut target, &config, role, || {
                            calls += 1; let pause = calls == 1; let gate = hook_gate.clone(); let authorize = authorize.clone();
                            async move { if pause { gate.pause().await; } check_apply(authorize, CancellationToken::new()).await }
                        }).await;
                        drop(target); result
                    },
                )
            });
            tokio::select! { result = &mut run => panic!("SQL ended before actual apply gate: {result:?}"), () = gate.reached() => {} }
            assert_eq!(values(&fixture.databases[1]).await, [ofdb_sql::Value::Text("kept".into())]);
            fixture.nodes[1].restrict(device, false).await;
            gate.release();
            let (_, result) = run.await;
            assert!(matches!(result, Err(ofdb_sql::history::SyncError::PreApply(_))), "actual selected SQL apply denied: {result:?}");
            assert_eq!(values(&fixture.databases[1]).await, [ofdb_sql::Value::Text("kept".into())]);
            assert_eq!(values(&fixture.databases[0]).await, [ofdb_sql::Value::Text("denied".into()), ofdb_sql::Value::Text("kept".into())]);
            fixture.nodes[1].restrict(device, true).await;
            fixture.sync_sql(role).await;
            assert_eq!(values(&fixture.databases[0]).await, values(&fixture.databases[1]).await);
            eprintln!("SQL {role:?}: same-connection retry completed {:?}; reconnecting", started.elapsed());
            fixture.peers.reconnect().await;
            fixture.sync_sql(role).await;
            eprintln!("SQL {role:?}: new-connection retry completed {:?}", started.elapsed());
            assert_eq!(values(&fixture.databases[0]).await, values(&fixture.databases[1]).await);
            fixture.peers.close().await;
        }
    }).await.expect("SQL domain acceptance completes");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_selected_kv_first_commit_survives_learned_denial_and_same_connection_retry() {
    tokio::time::timeout(std::time::Duration::from_secs(600), tokio::spawn(async {
        for role in [ofdb_kv::history::SyncRole::Initiator, ofdb_kv::history::SyncRole::Responder] {
            for device in 0..2 {
                eprintln!("KV case {role:?} Device {device}: setup");
                let mut fixture = Fixture::new().await;
                for (key, value) in [("a", 1), ("b", 2), ("c", 3)] { fixture.kv[0].client().set(key, ofdb_kv::Value::Integer(value), None).await.expect("source write"); }
                let config = ofdb_kv::history::Config { max_snapshots_per_batch: 1, ..Default::default() };
                let [mut source, mut target] = fixture.transports(&fixture.kv_resource).await;
                let gate = Gate::default();
                let hook_gate = gate.clone();
                let target_authorize = fixture.authorize_kind(1, &fixture.kv_resource);
                let mut calls = 0;
                let mut run = Box::pin(async {
                    tokio::join!(
                        async {
                            let mut source_kv = KvAuthorizedTransport { transport: &mut source };
                            let result = fixture.kv[0].exchange_history(&mut source_kv, opposite(role), config, || check_apply(fixture.authorize_kind(0, &fixture.kv_resource), CancellationToken::new())).await;
                            drop(source_kv); drop(source); result
                        },
                        async {
                        let mut target_kv = KvAuthorizedTransport { transport: &mut target };
                        let result = fixture.kv[1].exchange_history(&mut target_kv, role, config, || {
                            calls += 1;
                            let pause = calls == 2;
                            let gate = hook_gate.clone(); let authorize = target_authorize.clone();
                            async move { if pause { gate.pause().await; } check_apply(authorize, CancellationToken::new()).await }
                        }).await;
                        drop(target_kv); drop(target); result
                        },
                    )
                });
                tokio::select! { result = &mut run => panic!("session ended before second apply gate: {result:?}"), () = gate.reached() => {} }
                // The pre-commit guard holds the KV writer; observe retained commits after rollback.
                eprintln!("KV: second batch blocked before commit, learning denial");
                fixture.nodes[1].restrict(device, false).await;
                assert!(fixture.authorize_kind(0, &fixture.kv_resource)().await, "independent source Node still has its earlier locally trusted view");
                gate.release();
                let (_, result) = run.await;
                eprintln!("KV: denied session ended: {result:?}");
                assert!(matches!(result, Err(ofdb_kv::history::Error::PreApply(_))), "later owner apply must deny: {result:?}");
                assert_eq!(fixture.kv[1].client().scan_all().await.expect("retained first batch"), vec![("a".into(), ofdb_kv::Value::Integer(1))]);
                assert_eq!(fixture.kv[0].client().scan_all().await.expect("source preserved").len(), 3);

                fixture.nodes[1].restrict(device, true).await;
                eprintln!("KV: retrying on existing connection");
                fixture.retry_kv(role).await;
                eprintln!("KV: retry completed");
                assert_eq!(fixture.kv[0].client().scan_all().await.expect("source"), fixture.kv[1].client().scan_all().await.expect("retry converges"));
                assert_eq!(fixture.peers.connections[1].remote_id(), fixture.peers.ids()[0]);
                if device == 0 && matches!(role, ofdb_kv::history::SyncRole::Responder) {
                    fixture.peers.reconnect().await;
                    fixture.retry_kv(role).await;
                    assert_eq!(fixture.kv[0].client().scan_all().await.expect("source after reconnect"), fixture.kv[1].client().scan_all().await.expect("new authenticated connection converges"));
                }
                fixture.peers.close().await;
            }
        }
    })).await.expect("deterministic KV acceptance completes").expect("deterministic KV acceptance task completes");
}
