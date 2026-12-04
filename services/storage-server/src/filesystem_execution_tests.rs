use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use file_system::{
    FileHandle, FileOperation, FileSessionService, FileSystem, OpenRequest, OperationControl,
    RemoteOperation, SyncMessage, Transport,
};
use iroh::{EndpointId, protocol::ProtocolHandler};
use iroh_chain::{EndpointIdStore, Server};
use of_model::contract::replication::SelectedResource;
use of_model::id::Id;
use of_model::storage::namespace::StorageNamespace;
use storage_service::{
    database_runtime::DatabaseRuntime, scoped_file_system::ScopedFileSystemRuntime,
};
use tokio_util::sync::CancellationToken;

use super::{FILESYSTEM_STREAM_KIND, FrameAuthorizer, IrohFileTransport, IrohResourceDescriptor};
use crate::execution_test_support::{DomainNode, Gate, IrohPair, TestDirectory};

struct Scope {
    owner: String,
    application: Id,
}
impl StorageNamespace for Scope {
    fn user_sub(&self) -> &str {
        &self.owner
    }
    fn application_id(&self) -> Id {
        self.application
    }
}
struct Fixture {
    peers: IrohPair,
    nodes: [DomainNode; 2],
    files: [Arc<FileSystem<EndpointId>>; 2],
    runtimes: [Arc<ScopedFileSystemRuntime<EndpointId>>; 2],
    resource: SelectedResource,
    _directory: TestDirectory,
}
struct Released(Option<tokio::sync::oneshot::Sender<()>>);
impl Drop for Released {
    fn drop(&mut self) {
        if let Some(sender) = self.0.take() {
            let _ = sender.send(());
        }
    }
}

#[derive(Clone, Copy)]
enum Hook {
    Import,
    Publish,
    Write,
}
impl Fixture {
    async fn new() -> Self {
        let directory = TestDirectory::new();
        let peers = IrohPair::new().await;
        let nodes = DomainNode::pair(&directory.0, peers.ids()).await;
        let owner = nodes[0].owner;
        let scope = Scope {
            owner: owner.to_string(),
            application: Id::now_v7(),
        };
        for node in &nodes {
            std::fs::create_dir(node.root.join("replicas")).expect("test Replica root");
        }
        let left = Arc::new(
            ScopedFileSystemRuntime::new(
                nodes[0].root.join("storage"),
                nodes[0].root.join("replicas"),
                peers.ids()[0],
            )
            .expect("left Storage"),
        );
        let right = Arc::new(
            ScopedFileSystemRuntime::new(
                nodes[1].root.join("storage"),
                nodes[1].root.join("replicas"),
                peers.ids()[1],
            )
            .expect("right Storage"),
        );
        let catalog = left
            .create_resource(&scope, None)
            .await
            .expect("real filesystem resource");
        right
            .register_selected_resource(&scope, catalog.id)
            .await
            .expect("selected local resource projection");
        let files = [
            left.open_resource(&scope, catalog.id)
                .await
                .expect("left filesystem"),
            right
                .open_resource(&scope, catalog.id)
                .await
                .expect("right filesystem"),
        ];
        let resource = SelectedResource {
            owner_subject: scope.owner,
            application_id: scope.application.to_string(),
            kind: "filesystem".into(),
            resource_id: catalog.id.as_uuid().to_string(),
        };
        for node in &nodes {
            node.select(&resource).await;
        }
        Self {
            peers,
            nodes,
            files,
            runtimes: [left, right],
            resource,
            _directory: directory,
        }
    }
    fn descriptor(&self) -> IrohResourceDescriptor {
        IrohResourceDescriptor {
            owner_subject: self.resource.owner_subject.clone(),
            application_id: self.resource.application_id.clone(),
            filesystem_id: self.resource.resource_id.clone(),
        }
    }
    fn authorize(&self, side: usize) -> FrameAuthorizer {
        let authorizer = self.nodes[side].authorizer();
        let resource = self.resource.clone();
        let local = self.peers.ids()[side];
        let remote = self.peers.connections[side].remote_id();
        Arc::new(move || {
            let authorizer = authorizer.clone();
            let resource = resource.clone();
            Box::pin(async move { authorizer.authorize(local, remote, &resource).await })
        })
    }
    fn control(
        &self,
        side: usize,
        gate: Option<(Gate, Hook, bool)>,
    ) -> OperationControl<EndpointId> {
        let authorize = self.authorize(side);
        let remote = self.peers.connections[side].remote_id();
        let first = Arc::new(AtomicBool::new(true));
        OperationControl::new(move |peer, operation| {
            let authorize = authorize.clone();
            let gate = gate.clone();
            let first = first.clone();
            Box::pin(async move {
                if peer != remote {
                    return false;
                }
                if let Some((gate, hook, admitted)) = gate {
                    let matches = matches!(
                        (hook, operation),
                        (Hook::Import, RemoteOperation::ImportSnapshots)
                            | (Hook::Publish, RemoteOperation::PublishContent { .. })
                            | (
                                Hook::Write,
                                RemoteOperation::Session {
                                    operation: FileOperation::Write { .. },
                                    ..
                                }
                            )
                    );
                    if matches && first.swap(false, Ordering::SeqCst) {
                        if admitted {
                            let allowed = authorize().await;
                            assert!(
                                allowed,
                                "operation authorized by genuine current local domain state"
                            );
                            gate.pause().await;
                            return allowed;
                        }
                        gate.pause().await;
                    }
                }
                authorize().await
            })
        })
    }
    async fn transports(&self) -> [IrohFileTransport; 2] {
        let authorize = self.authorize(0);
        let expected = self.descriptor();
        let left = IrohFileTransport::open_authorized(
            &self.peers.connections[0],
            expected.clone(),
            move |resource| {
                let authorize = authorize.clone();
                let expected = expected.clone();
                async move { resource == expected && authorize().await }
            },
        )
        .await
        .expect("selected resource authorized on source Node");
        let (send, mut recv) = self.peers.connections[1]
            .accept_bi()
            .await
            .expect("same-connection stream");
        let mut marker = [0];
        recv.read_exact(&mut marker).await.expect("marker");
        assert_eq!(marker[0], FILESYSTEM_STREAM_KIND);
        let authorize = self.authorize(1);
        let expected = self.descriptor();
        let (right, resource) = IrohFileTransport::accept_authorized_after_marker(
            &self.peers.connections[1],
            send,
            recv,
            move |resource| {
                let authorize = authorize.clone();
                let expected = expected.clone();
                async move { resource == expected && authorize().await }
            },
            |_| async { Err(std::io::Error::other("unexpected test tombstone")) },
        )
        .await
        .expect("selected resource independently authorized on target Node")
        .expect("live resource");
        assert_eq!(resource, self.descriptor());
        [left, right]
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn delayed_http_policy_cannot_release_queued_filesystem_content_after_local_denial() {
    use std::{
        collections::BTreeMap,
        sync::{
            Mutex as StdMutex,
            atomic::{AtomicU64, AtomicUsize},
        },
    };

    use axum::{
        Json,
        extract::Path,
        http::HeaderMap,
        routing::{get, post},
    };
    use tokio::sync::{Mutex, broadcast, mpsc, watch};

    tokio::time::timeout(Duration::from_secs(120), async {
        for denial in ["resource", "owner", "cancellation"] {
            let fixture = Fixture::new().await;
            let gate = Gate::default();
            let armed = Arc::new(AtomicBool::new(false));
            let response_gate = gate.clone();
            let response_armed = armed.clone();
            let ids = fixture.peers.ids();
            let devices = fixture.nodes[0].devices;
            let selected = fixture.resource.clone();
            let app = axum::Router::new()
                .route("/oauth2/token", post(|| async { Json(serde_json::json!({
                    "access_token":"service-token", "token_type":"Bearer", "expires_in":300,
                    "scope":"management.device.list management.replication.read management.replication.admit", "iss":"https://idp.example"
                })) }))
                .route("/replication/devices/{endpoint}/selections", get(move |Path(endpoint): Path<String>, headers: HeaderMap| {
                    let gate = response_gate.clone(); let armed = response_armed.clone(); let selected = selected.clone();
                    async move {
                        assert_eq!(headers["authorization"], "Bearer service-token");
                        let side = ids.iter().position(|id| id.to_string() == endpoint).expect("authenticated fixture endpoint");
                        let response = serde_json::json!({
                            "deviceId":devices[side].to_string(), "endpointId":endpoint,
                            "ownerSubject":selected.owner_subject, "adminAllowed":true, "resources":[selected]
                        });
                        if side == 1 && armed.load(Ordering::SeqCst) { gate.pause().await; }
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
            let handler = crate::storage_protocol::StorageProtocolHandler::new(
                Server::new(fixture.peers.endpoints[0].clone(), { let peers = EndpointIdStore::default(); peers.add(fixture.peers.ids()[1]); peers }),
                policy, fixture.runtimes[0].clone(), cancellation.clone(),
            );
            let resource = fixture.descriptor();
            let connection = fixture.peers.connections[0].clone();
            let authorize: FrameAuthorizer = Arc::new(move || {
                let handler = handler.clone(); let resource = resource.clone(); let connection = connection.clone();
                Box::pin(async move { handler.authorize(&resource, &connection).await })
            });
            let (mut peer_send, mut peer_recv) = fixture.peers.connections[1].open_bi().await.expect("existing authenticated connection");
            peer_send.write_all(&[1]).await.expect("stream marker");
            let (send, mut recv) = fixture.peers.connections[0].accept_bi().await.expect("queued response stream");
            recv.read_exact(&mut [0]).await.expect("consume stream marker");
            let (queued, received) = mpsc::channel(1);
            let (metadata, _) = broadcast::channel(1);
            let (sessions, _) = broadcast::channel(1);
            let inner = Arc::new(super::Inner {
                peer: ids[1], authorize_frame: Some(authorize), outgoing: StdMutex::new(Some(queued)),
                metadata: StdMutex::new(Some(metadata)), sessions: StdMutex::new(Some(sessions)),
                sessions_ready: watch::channel(false).0, pending: Mutex::new(BTreeMap::new()),
                next_id: AtomicU64::new(1), transport_handles: AtomicUsize::new(1), shutdown: watch::channel(false).0,
            });
            super::send_response(&inner, 1, file_system::FileResponse::ReadChunk(bytes::Bytes::from_static(b"must-not-disclose")))
                .await.expect("serialize and queue content while locally allowed");
            inner.outgoing.lock().expect("queue lock").take();
            armed.store(true, Ordering::SeqCst);
            let writer = tokio::spawn(async move {
                super::write_loop(inner.clone(), send, received, inner.shutdown.subscribe()).await;
            });
            gate.reached().await;
            let scope = Scope { owner: fixture.resource.owner_subject.clone(), application: fixture.resource.application_id.parse().expect("Application") };
            let id = file_system::resource::FileSystemId::parse(&fixture.resource.resource_id).expect("filesystem ID");
            match denial {
                "resource" => fixture.runtimes[0].remove_local_copy(&scope, id).await.expect("retire filesystem copy"),
                "owner" => fixture.runtimes[0].remove_owner_copies(&scope.owner).await.expect("retire owner copies"),
                _ => cancellation.cancel(),
            }
            gate.release();
            writer.await.expect("queued content writer joins");
            assert!(peer_recv.read_exact(&mut [0; 4]).await.is_err(), "queued content must not reach socket after {denial}");
            http.abort(); let _ = http.await;
            fixture.peers.close().await;
        }
    }).await.expect("bounded delayed policy filesystem regression");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_passthrough_read_uses_authorized_reachable_full_peer_without_local_content() {
    use of_model::storage::{
        contract::{StorageErrorCode, StorageRequest, StorageResponse},
        session::StorageSession,
    };

    tokio::time::timeout(Duration::from_secs(120), async {
        let fixture = Fixture::new().await;
        fixture.files[1]
            .create_dir("nested")
            .await
            .expect("source directory");
        fixture.files[1]
            .write("nested/remote.txt", b"authorized Full content")
            .await
            .expect("source Full");
        let scope = Scope {
            owner: fixture.resource.owner_subject.clone(),
            application: fixture
                .resource
                .application_id
                .parse()
                .expect("Application"),
        };
        let id =
            file_system::FileSystemId::parse(&fixture.resource.resource_id).expect("resource ID");
        fixture.runtimes[0]
            .set_resource_residency(&scope, id, file_system::Residency::Passthrough)
            .await
            .expect("local Passthrough");
        let [local, provider] = fixture.transports().await;
        let mut local_sync = fixture.files[0]
            .metadata_sync(local.clone())
            .with_operation_control(fixture.control(0, None));
        let mut received = local.subscribe();
        fixture.files[1]
            .metadata_sync(provider.clone())
            .with_operation_control(fixture.control(1, None))
            .announce()
            .await
            .expect("announce provider metadata");
        while !matches!(
            received.recv().await.expect("metadata delta"),
            (_, SyncMessage::SnapshotDelta { .. })
        ) {}
        local_sync.pump().await.expect("apply provider metadata");
        assert_eq!(
            fixture.files[0]
                .revision("nested/remote.txt")
                .await
                .expect("nested local metadata"),
            fixture.files[1]
                .revision("nested/remote.txt")
                .await
                .expect("provider metadata")
        );
        drop(local_sync);
        local.close();
        provider.close();
        let cancellation = CancellationToken::new();
        let handlers = (0..2)
            .map(|side| {
                let peers = EndpointIdStore::default();
                peers.add(fixture.peers.ids()[1 - side]);
                let server = Server::new(fixture.peers.endpoints[side].clone(), peers);
                let authorizer = fixture.nodes[side].authorizer();
                crate::storage_protocol::StorageProtocolHandler::new(
                    server,
                    authorizer,
                    Arc::clone(&fixture.runtimes[side]),
                    cancellation.clone(),
                )
            })
            .collect::<Vec<_>>();
        let database = crate::database_protocol::DatabaseProtocolHandler::new(
            Server::new(
                fixture.peers.endpoints[1].clone(),
                EndpointIdStore::default(),
            ),
            fixture.nodes[1].authorizer(),
            Arc::new(
                DatabaseRuntime::new(
                    fixture.nodes[1].root.join("unused-sql"),
                    fixture.nodes[1].root.clone(),
                )
                .expect("runtime"),
            ),
            cancellation.clone(),
        );
        let data = crate::data_protocol::DataProtocolHandler::new(
            database,
            handlers[1].clone(),
            cancellation.clone(),
        );
        let router = iroh::protocol::Router::builder(fixture.peers.endpoints[1].clone())
            .accept(iroh_chain::DATA_ALPN, data)
            .spawn();
        handlers[0]
            .install_passthrough_reader()
            .expect("production reader wiring");
        let session = storage_service::service::ScopedStorageService::open_resource(
            &fixture.runtimes[0],
            scope,
            id,
        )
        .await
        .expect("scoped Passthrough");
        let read = || StorageRequest::Read {
            path: "nested/remote.txt".into(),
        };
        let expected = StorageResponse::Read {
            content: b"authorized Full content".to_vec(),
        };
        assert_eq!(session.execute_session(read()).await, expected);
        assert!(
            fixture.files[0].read("nested/remote.txt").await.is_err(),
            "remote read does not materialize a Full copy"
        );
        assert!(
            session
                .execute(StorageRequest::Write {
                    path: "nested/remote.txt".into(),
                    content: b"denied write".to_vec(),
                })
                .await
                .is_err(),
            "Passthrough denies writes"
        );
        let unavailable = StorageResponse::Error {
            code: StorageErrorCode::ContentUnavailable,
        };
        fixture.nodes[0].restrict(1, false).await;
        assert_eq!(
            session.execute_session(read()).await,
            unavailable,
            "learned native permission denies existing peer"
        );
        fixture.nodes[0].restrict(1, true).await;
        assert_eq!(session.execute_session(read()).await, expected);
        fixture.files[1]
            .write("nested/remote.txt", b"unannounced newer revision")
            .await
            .expect("new provider revision");
        assert_eq!(
            session.execute_session(read()).await,
            unavailable,
            "a newer provider revision must not replace the revision in local metadata"
        );
        fixture.runtimes[1]
            .set_resource_residency(
                &Scope {
                    owner: fixture.resource.owner_subject.clone(),
                    application: fixture
                        .resource
                        .application_id
                        .parse()
                        .expect("Application"),
                },
                id,
                file_system::Residency::Passthrough,
            )
            .await
            .expect("provider no longer Full");
        assert_eq!(
            session.execute_session(read()).await,
            unavailable,
            "reachable Passthrough peer cannot provide content"
        );
        cancellation.cancel();
        router.shutdown().await.expect("router shutdown");
        drop(session);
        fixture.peers.close().await;
    })
    .await
    .expect("bounded public Passthrough integration");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_selected_filesystem_parent_cancellation_releases_admitted_session() {
    tokio::time::timeout(Duration::from_secs(120), async {
        let fixture = Fixture::new().await;
        let server = Server::new(
            fixture.peers.endpoints[1].clone(),
            EndpointIdStore::default(),
        );
        server.peers().add(fixture.peers.ids()[0]);
        let runtime = Arc::clone(&fixture.runtimes[1]);
        let file = &fixture.files[1];
        file.write("retained.txt", b"source retained")
            .await
            .expect("content");
        file.open_handle(OpenRequest {
            path: "retained.txt".into(),
            revision: None,
        })
        .await
        .expect("native source handle opens");
        let (released, release) = tokio::sync::oneshot::channel();
        let lifetime = Arc::new(Released(Some(released)));
        let policy = fixture.nodes[1].authorizer_retaining(lifetime);

        let cancellation = CancellationToken::new();
        let database = crate::database_protocol::DatabaseProtocolHandler::new(
            server.clone(),
            policy.clone(),
            Arc::new(
                DatabaseRuntime::new(
                    fixture.nodes[1].root.join("unused-databases"),
                    fixture.nodes[1].root.clone(),
                )
                .expect("database runtime"),
            ),
            cancellation.clone(),
        );
        let filesystem = crate::storage_protocol::StorageProtocolHandler::new(
            server,
            policy,
            runtime,
            cancellation.clone(),
        );
        let handler =
            crate::data_protocol::DataProtocolHandler::new(database, filesystem, cancellation);
        let connection = fixture.peers.connections[1].clone();
        let task = tokio::spawn(async move { handler.accept(connection).await });
        let authorize = fixture.authorize(0);
        let transport = IrohFileTransport::open_authorized(
            &fixture.peers.connections[0],
            fixture.descriptor(),
            move |_| {
                let authorize = authorize.clone();
                async move { authorize().await }
            },
        )
        .await
        .expect("native selected admission");
        let mut metadata = transport.subscribe();
        while !matches!(
            metadata
                .recv()
                .await
                .expect("production session announcement"),
            (_, SyncMessage::SnapshotDelta { .. })
        ) {}
        let mut handle = Box::new(
            transport
                .open(
                    fixture.peers.ids()[1],
                    OpenRequest {
                        path: "retained.txt".into(),
                        revision: None,
                    },
                )
                .await
                .expect("production session is running"),
        );
        assert_eq!(
            handle.read(0, 15).await.expect("authorized resource read"),
            bytes::Bytes::from_static(b"source retained")
        );
        task.abort();
        assert!(task.await.expect_err("host task cancelled").is_cancelled());
        tokio::time::timeout(Duration::from_secs(5), release)
            .await
            .expect("admitted filesystem session must not outlive its DATA parent")
            .expect("owner evaluator released");
        assert_eq!(
            file.read("retained.txt").await.expect("content preserved"),
            b"source retained"
        );
        assert!(
            handle
                .write(0, bytes::Bytes::from_static(b"denied"))
                .await
                .is_err(),
            "cancelled session cannot apply later writes"
        );
        transport.close();
        drop(handle);
        fixture.peers.close().await;
    })
    .await
    .expect("native parent cancellation completes");
}

async fn serve_side(
    fixture: &Fixture,
    side: usize,
    transport: IrohFileTransport,
    control: OperationControl<EndpointId>,
) -> tokio::task::JoinHandle<Result<(), file_system::Error>> {
    let filesystem = fixture.files[side].clone();
    let ready = Arc::new(tokio::sync::Notify::new());
    let signal = ready.clone();
    let task = tokio::spawn(async move {
        let sync = filesystem
            .metadata_sync(transport)
            .with_operation_control(control);
        signal.notify_one();
        sync.run().await
    });
    ready.notified().await;
    task
}

async fn serve(
    fixture: &Fixture,
    transport: IrohFileTransport,
    control: OperationControl<EndpointId>,
) -> tokio::task::JoinHandle<Result<(), file_system::Error>> {
    serve_side(fixture, 0, transport, control).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_selected_filesystem_denies_fetched_content_publication_then_reconnects() {
    tokio::time::timeout(Duration::from_secs(300), Box::pin(async {
        let mut fixture = Fixture::new().await;
        fixture.files[0].create_dir("nested").await.expect("source directory");
        fixture.files[0].write("nested/remote.txt", b"complete source content").await.expect("source write");
        let [left, right] = fixture.transports().await;
        let gate = Gate::default();
        let left_sync = fixture.files[0].metadata_sync(left.clone()).with_operation_control(fixture.control(0, None));
        let mut right_sync = fixture.files[1].metadata_sync(right.clone()).with_operation_control(fixture.control(1, Some((gate.clone(), Hook::Publish, false))));
        let mut delivered = right.subscribe();
        left_sync.announce().await.expect("authorized metadata");
        while !matches!(delivered.recv().await.expect("received metadata"), (_, SyncMessage::SnapshotDelta { .. })) {}
        right_sync.pump().await.expect("authorized metadata apply");
        fixture.files[1].entry("nested/remote.txt").await.expect("metadata applied before content fetch");
        drop(left_sync);
        let task = serve(&fixture, left.clone(), fixture.control(0, None)).await;
        let mut fetch = Box::pin(right_sync.fetch("nested/remote.txt"));
        tokio::select! { result = &mut fetch => panic!("content did not reach publication gate: {result:?}"), () = gate.reached() => {} }
        fixture.nodes[1].restrict(0, false).await;
        gate.release();
        assert!(matches!(fetch.await, Err(file_system::Error::PermissionDenied)), "received/staged content cannot authorize its own publication");
        assert!(fixture.files[1].read("nested/remote.txt").await.is_err(), "denied content was not published");
        assert_eq!(fixture.files[0].read("nested/remote.txt").await.expect("source retained"), b"complete source content");
        left.close(); right.close(); task.await.expect("source task joins").expect("source stream released"); drop(right_sync);
        fixture.nodes[1].restrict(0, true).await;
        fixture.files[1].write("from-right.txt", b"right offline content").await.expect("independent offline write");
        assert!(matches!(fixture.files[0].entry("from-right.txt").await, Err(file_system::Error::NotFound)));
        let right_revision = fixture.files[1].entry("from-right.txt").await.expect("source revision").meta.revision;
        fixture.peers.reconnect().await;
        let [left, right] = fixture.transports().await;
        let right_task = serve_side(&fixture, 1, right.clone(), fixture.control(1, None)).await;
        let left_sync = fixture.files[0].metadata_sync(left.clone()).with_operation_control(fixture.control(0, None));
        let right_sync = fixture.files[1].metadata_sync(right.clone()).with_operation_control(fixture.control(1, None));
        let task = serve(&fixture, left.clone(), fixture.control(0, None)).await;
        right_sync.fetch("nested/remote.txt").await.expect("authorized retry publishes complete content");
        assert_eq!(fixture.files[1].read("nested/remote.txt").await.expect("retried content"), b"complete source content");
        tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                if let Ok(entry) = fixture.files[0].entry("from-right.txt").await {
                    assert_eq!(entry.meta.revision, right_revision);
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }).await.expect("reverse metadata reconciles");
        left_sync.fetch("from-right.txt").await.expect("fetch exact right Content Revision");
        fixture.nodes[1].revoke(1).await;
        assert!(right.open(fixture.peers.ids()[0], OpenRequest { path: "nested/remote.txt".into(), revision: None }).await.is_err(), "learned local Device revocation denies next existing-connection request");
        left.close(); right.close(); task.await.expect("retry task joins").expect("retry stream released"); drop(right_sync);
        drop(left_sync);
        right_task.await.expect("reverse task joins").expect("reverse stream released");
        let id = file_system::FileSystemId::parse(&fixture.resource.resource_id).expect("filesystem ID");
        let scope = Scope {
            owner: fixture.resource.owner_subject.clone(),
            application: fixture.resource.application_id.parse().expect("Application"),
        };
        let controls = fixture.nodes.each_ref().map(|node| node.root.clone());
        let ids = fixture.peers.ids();
        drop(fixture.files);
        drop(fixture.runtimes);
        for (root, endpoint) in controls.into_iter().zip(ids) {
            let reopened = ScopedFileSystemRuntime::new(root.join("storage"), root.join("replicas"), endpoint)
                .expect("restart filesystem owner");
            let files = reopened.open_resource(&scope, id).await.expect("reopen selected Replica");
            assert_eq!(files.entry("nested").await.expect("retained directory").meta.kind, file_system::FileKind::Directory);
            assert_eq!(files.read("nested/remote.txt").await.expect("retained nested bytes"), b"complete source content");
            assert_eq!(files.entry("from-right.txt").await.expect("reopened right revision").meta.revision, right_revision);
            assert_eq!(files.read("from-right.txt").await.expect("retained reverse content"), b"right offline content");
        }
        fixture.peers.close().await;
    })).await.expect("content domain acceptance completes");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_selected_filesystem_admitted_write_finishes_next_write_denies_and_retry_succeeds() {
    tokio::time::timeout(Duration::from_secs(300), async {
        let fixture = Fixture::new().await;
        fixture.files[0].write("shared.txt", b"before").await.expect("source content");
        let [left, right] = fixture.transports().await;
        let gate = Gate::default();
        let task = serve(&fixture, left.clone(), fixture.control(0, Some((gate.clone(), Hook::Write, true)))).await;
        let mut handle = Box::new(right.open(fixture.peers.ids()[0], OpenRequest { path: "shared.txt".into(), revision: None }).await.expect("authorized established file handle"));
        let mut write = Box::pin(handle.write(0, bytes::Bytes::from_static(b"after!")));
        tokio::select! { result = &mut write => panic!("write did not reach admitted operation gate: {result:?}"), () = gate.reached() => {} }
        fixture.nodes[0].restrict(1, false).await;
        gate.release();
        assert!(write.await.is_err(), "a separately denied outbound response must not disclose after restriction");
        assert_eq!(fixture.files[0].read("shared.txt").await.expect("admitted write completed"), b"after!");
        assert!(handle.write(0, bytes::Bytes::from_static(b"denied")).await.is_err(), "next request on existing handle denies");
        assert_eq!(fixture.files[0].read("shared.txt").await.expect("next write absent"), b"after!");
        left.close(); right.close(); task.await.expect("source task joins").expect("source stream released"); drop(handle);
        fixture.nodes[0].restrict(1, true).await;
        let [left, right] = fixture.transports().await;
        let task = serve(&fixture, left.clone(), fixture.control(0, None)).await;
        let mut handle = Box::new(right.open(fixture.peers.ids()[0], OpenRequest { path: "shared.txt".into(), revision: None }).await.expect("fresh stream on same authenticated connection"));
        handle.write(0, bytes::Bytes::from_static(b"retry!")).await.expect("authorized retry write");
        assert_eq!(fixture.files[0].read("shared.txt").await.expect("retry content"), b"retry!");
        fixture.nodes[0].revoke(1).await;
        assert!(handle.write(0, bytes::Bytes::from_static(b"forged")).await.is_err(), "receiver's learned IdP revocation stops subsequent mutation");
        assert_eq!(fixture.files[0].read("shared.txt").await.expect("revocation preserves content"), b"retry!");
        left.close(); right.close(); task.await.expect("retry task joins").expect("retry stream released"); drop(handle);
        fixture.peers.close().await;
    }).await.expect("admitted filesystem operation acceptance completes");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_selected_filesystem_denies_received_metadata_then_reconciles_on_existing_connection()
{
    tokio::time::timeout(Duration::from_secs(300), async {
        for device in 0..2 {
            let fixture = Fixture::new().await;
            fixture.files[0].write("remote.txt", b"source remains intact").await.expect("source content");
            fixture.files[1].write("local.txt", b"local remains intact").await.expect("local content");
            let [left, right] = fixture.transports().await;
            let gate = Gate::default();
            let left_sync = fixture.files[0].metadata_sync(left.clone()).with_operation_control(fixture.control(0, None));
            let mut right_sync = fixture.files[1].metadata_sync(right.clone()).with_operation_control(fixture.control(1, Some((gate.clone(), Hook::Import, false))));
            let mut delivered = right.subscribe();
            left_sync.announce().await.expect("authenticated source metadata");
            while !matches!(delivered.recv().await.expect("received metadata"), (_, SyncMessage::SnapshotDelta { .. })) {}
            let mut pump = Box::pin(right_sync.pump());
            tokio::select! { result = &mut pump => panic!("metadata execution did not reach gate: {result:?}"), () = gate.reached() => {} }
            fixture.nodes[1].restrict(device, false).await;
            gate.release(); pump.await.expect("owner skips denied metadata apply");
            assert!(fixture.files[1].entry("remote.txt").await.is_err(), "received snapshots were not applied after local denial");
            assert_eq!(fixture.files[1].read("local.txt").await.expect("local retained"), b"local remains intact");
            assert_eq!(fixture.files[0].read("remote.txt").await.expect("source retained"), b"source remains intact");
            left.close(); right.close(); drop(left_sync); drop(right_sync);
            fixture.nodes[1].restrict(device, true).await;
            let [left, right] = fixture.transports().await;
            let left_sync = fixture.files[0].metadata_sync(left.clone()).with_operation_control(fixture.control(0, None));
            let mut right_sync = fixture.files[1].metadata_sync(right.clone()).with_operation_control(fixture.control(1, None));
            let mut delivered = right.subscribe();
            left_sync.announce().await.expect("allowed reconnect metadata");
            while !matches!(delivered.recv().await.expect("retry metadata"), (_, SyncMessage::SnapshotDelta { .. })) {}
            right_sync.pump().await.expect("allowed apply");
            fixture.files[1].entry("remote.txt").await.expect("metadata retry reconciles");
            left.close(); right.close(); drop(left_sync); drop(right_sync);
            fixture.peers.close().await;
        }
    }).await.expect("metadata domain acceptance completes");
}

#[cfg(target_os = "linux")]
async fn mounted_entry(
    filesystem: &FileSystem<EndpointId>,
    path: &str,
) -> file_system::Entry<EndpointId> {
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            if let Ok(entry) = filesystem.entry(path).await {
                return entry;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("metadata for {path} arrived before timeout"))
}

#[cfg(target_os = "linux")]
async fn mounted_revision(
    filesystem: &FileSystem<EndpointId>,
    path: &str,
    revision: uuid::Uuid,
) -> file_system::Entry<EndpointId> {
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            if let Ok(entry) = filesystem.entry(path).await
                && entry.meta.revision == revision
            {
                return entry;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("revision for {path} arrived before timeout"))
}

#[cfg(target_os = "linux")]
async fn mounted_absent(filesystem: &FileSystem<EndpointId>, path: &str) {
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            if matches!(
                filesystem.entry(path).await,
                Err(file_system::Error::NotFound)
            ) {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("tombstone for {path} arrived before timeout"));
}

#[cfg(target_os = "linux")]
async fn fetch_mounted(
    fixture: &Fixture,
    side: usize,
    transport: IrohFileTransport,
    paths: &[&str],
) {
    let sync = fixture.files[side]
        .metadata_sync(transport)
        .with_operation_control(fixture.control(side, None));
    for path in paths {
        sync.fetch(path)
            .await
            .unwrap_or_else(|error| panic!("authorized fetch for {path}: {error}"));
    }
}

#[cfg(target_os = "linux")]
fn run_native_mount_test<F, Fut>(test: F)
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + 'static,
{
    const STACK_SIZE: usize = 64 * 1024 * 1024;
    std::thread::Builder::new()
        .stack_size(STACK_SIZE)
        .spawn(move || {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(4)
                .thread_stack_size(STACK_SIZE)
                .enable_all()
                .build()
                .expect("native mount runtime")
                .block_on(test());
        })
        .expect("native mount test thread")
        .join()
        .expect("native mount test joins");
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires /dev/fuse and unprivileged Linux mount support"]
fn real_mounted_full_replicas_converge_offline_edits_and_shutdown_cleanly() {
    run_native_mount_test(|| async {
        tokio::time::timeout(
            Duration::from_secs(300),
            Box::pin(async {
                let fixture = Fixture::new().await;
                for filesystem in &fixture.files {
                    filesystem
                        .set_residency("", file_system::Residency::Full)
                        .await
                        .expect("Full Replica");
                }
                let left_mount = fixture._directory.0.join("left-mount");
                let right_mount = fixture._directory.0.join("right-mount");
                std::fs::create_dir(&left_mount).expect("left mountpoint");
                std::fs::create_dir(&right_mount).expect("right mountpoint");
                let guards = [
                    file_system_fuse::mount((*fixture.files[0]).clone(), &left_mount)
                        .await
                        .expect("left mount"),
                    file_system_fuse::mount((*fixture.files[1]).clone(), &right_mount)
                        .await
                        .expect("right mount"),
                ];
                let [left, right] = fixture.transports().await;
                let left_task =
                    serve_side(&fixture, 0, left.clone(), fixture.control(0, None)).await;
                let right_task =
                    serve_side(&fixture, 1, right.clone(), fixture.control(1, None)).await;

                for (path, content) in [
                    ("shared.txt", b"left initial" as &[u8]),
                    ("truncate.txt", b"truncate me"),
                    ("delete.txt", b"delete me"),
                    ("rename-source.txt", b"rename me"),
                ] {
                    std::fs::write(left_mount.join(path), content).expect("left mounted create");
                }
                std::fs::write(right_mount.join("right.txt"), b"right initial")
                    .expect("right mounted create");
                for path in [
                    "shared.txt",
                    "truncate.txt",
                    "delete.txt",
                    "rename-source.txt",
                ] {
                    mounted_entry(&fixture.files[1], path).await;
                }
                mounted_entry(&fixture.files[0], "right.txt").await;
                let initial_truncate = fixture.files[0]
                    .entry("truncate.txt")
                    .await
                    .expect("initial truncate identity");
                let initial_rename = fixture.files[0]
                    .entry("rename-source.txt")
                    .await
                    .expect("initial rename identity");

                let missing = std::fs::read(right_mount.join("shared.txt"))
                    .expect_err("remote metadata is not local content");
                assert_eq!(missing.raw_os_error(), Some(libc::EIO));
                let missing_attributes = std::fs::metadata(right_mount.join("shared.txt"))
                    .expect_err("attributes require retained bytes");
                assert_eq!(missing_attributes.raw_os_error(), Some(libc::EIO));
                assert_eq!(
                    std::fs::read(right_mount.join("right.txt")).expect("local retained read"),
                    b"right initial"
                );

                fetch_mounted(
                    &fixture,
                    1,
                    right.clone(),
                    &[
                        "shared.txt",
                        "truncate.txt",
                        "delete.txt",
                        "rename-source.txt",
                    ],
                )
                .await;
                fetch_mounted(&fixture, 0, left.clone(), &["right.txt"]).await;
                assert_eq!(
                    std::fs::metadata(right_mount.join("shared.txt"))
                        .expect("fetched attributes")
                        .len(),
                    12
                );
                assert_eq!(
                    std::fs::read(right_mount.join("shared.txt")).expect("fetched read"),
                    b"left initial"
                );
                assert_eq!(
                    std::fs::read(left_mount.join("right.txt")).expect("reverse fetched read"),
                    b"right initial"
                );
                let names = std::fs::read_dir(&right_mount)
                    .expect("fetched directory iteration")
                    .map(|entry| {
                        entry
                            .expect("directory entry")
                            .file_name()
                            .into_string()
                            .expect("UTF-8 fixture")
                    })
                    .collect::<Vec<_>>();
                assert!(names.iter().any(|name| name == "shared.txt"));

                left.close();
                right.close();
                left_task
                    .await
                    .expect("left sync joins")
                    .expect("left sync stops");
                right_task
                    .await
                    .expect("right sync joins")
                    .expect("right sync stops");
                assert_eq!(
                    std::fs::read(left_mount.join("shared.txt")).expect("offline left read"),
                    b"left initial"
                );
                assert_eq!(
                    std::fs::read(right_mount.join("right.txt")).expect("offline right read"),
                    b"right initial"
                );

                std::fs::write(left_mount.join("shared.txt"), b"left offline")
                    .expect("offline left write");
                std::fs::write(right_mount.join("right.txt"), b"right offline")
                    .expect("offline right write");
                std::fs::write(left_mount.join("truncate.txt"), b"xy").expect("offline truncate");
                std::fs::rename(
                    left_mount.join("rename-source.txt"),
                    left_mount.join("rename-target.txt"),
                )
                .expect("offline no-replace rename");
                std::fs::remove_file(right_mount.join("delete.txt")).expect("offline delete");
                std::fs::write(left_mount.join("left-only.txt"), b"left only")
                    .expect("offline left-only create");
                std::fs::write(right_mount.join("right-only.txt"), b"right only")
                    .expect("offline right-only create");

                let expected_shared = fixture.files[0]
                    .entry("shared.txt")
                    .await
                    .expect("left edit");
                let expected_right = fixture.files[1]
                    .entry("right.txt")
                    .await
                    .expect("right edit");
                let expected_truncate = fixture.files[0]
                    .entry("truncate.txt")
                    .await
                    .expect("truncate");
                let expected_rename = fixture.files[0]
                    .entry("rename-target.txt")
                    .await
                    .expect("rename");
                let expected_left_only = fixture.files[0]
                    .entry("left-only.txt")
                    .await
                    .expect("left only");
                let expected_right_only = fixture.files[1]
                    .entry("right-only.txt")
                    .await
                    .expect("right only");
                for guard in guards {
                    guard.unmount().await.expect("offline unmount");
                }

                let Fixture {
                    peers,
                    nodes,
                    files,
                    runtimes,
                    resource,
                    _directory,
                } = fixture;
                drop(files);
                drop(runtimes);
                let runtimes = [
                    Arc::new(
                        ScopedFileSystemRuntime::new(
                            nodes[0].root.join("storage"),
                            nodes[0].root.join("replicas"),
                            peers.ids()[0],
                        )
                        .expect("reopen left Storage"),
                    ),
                    Arc::new(
                        ScopedFileSystemRuntime::new(
                            nodes[1].root.join("storage"),
                            nodes[1].root.join("replicas"),
                            peers.ids()[1],
                        )
                        .expect("reopen right Storage"),
                    ),
                ];
                let scope = Scope {
                    owner: resource.owner_subject.clone(),
                    application: resource.application_id.parse().expect("Application"),
                };
                let id =
                    file_system::FileSystemId::parse(&resource.resource_id).expect("filesystem ID");
                let files = [
                    runtimes[0]
                        .open_resource(&scope, id)
                        .await
                        .expect("reopen left Replica"),
                    runtimes[1]
                        .open_resource(&scope, id)
                        .await
                        .expect("reopen right Replica"),
                ];
                let fixture = Fixture {
                    peers,
                    nodes,
                    files,
                    runtimes,
                    resource,
                    _directory,
                };
                let guards = [
                    file_system_fuse::mount((*fixture.files[0]).clone(), &left_mount)
                        .await
                        .expect("reopened left mount"),
                    file_system_fuse::mount((*fixture.files[1]).clone(), &right_mount)
                        .await
                        .expect("reopened right mount"),
                ];
                assert_eq!(
                    std::fs::read(left_mount.join("shared.txt")).expect("restart left read"),
                    b"left offline"
                );
                assert_eq!(
                    std::fs::read(right_mount.join("right.txt")).expect("restart right read"),
                    b"right offline"
                );
                assert_eq!(
                    std::fs::read(left_mount.join("truncate.txt")).expect("restart truncate"),
                    b"xy"
                );
                assert!(
                    std::fs::metadata(right_mount.join("delete.txt")).is_err(),
                    "restart retains deletion"
                );

                let [left, right] = fixture.transports().await;
                let left_task =
                    serve_side(&fixture, 0, left.clone(), fixture.control(0, None)).await;
                let right_task =
                    serve_side(&fixture, 1, right.clone(), fixture.control(1, None)).await;
                mounted_revision(
                    &fixture.files[1],
                    "shared.txt",
                    expected_shared.meta.revision,
                )
                .await;
                mounted_revision(&fixture.files[0], "right.txt", expected_right.meta.revision)
                    .await;
                let converged_truncate = mounted_revision(
                    &fixture.files[1],
                    "truncate.txt",
                    expected_truncate.meta.revision,
                )
                .await;
                let converged_rename = mounted_revision(
                    &fixture.files[1],
                    "rename-target.txt",
                    expected_rename.meta.revision,
                )
                .await;
                mounted_revision(
                    &fixture.files[1],
                    "left-only.txt",
                    expected_left_only.meta.revision,
                )
                .await;
                mounted_revision(
                    &fixture.files[0],
                    "right-only.txt",
                    expected_right_only.meta.revision,
                )
                .await;
                for filesystem in &fixture.files {
                    mounted_absent(filesystem, "delete.txt").await;
                    mounted_absent(filesystem, "rename-source.txt").await;
                }
                assert_eq!(
                    converged_truncate.meta.file_id,
                    initial_truncate.meta.file_id
                );
                assert_eq!(converged_rename.meta.file_id, initial_rename.meta.file_id);

                let final_paths = [
                    "shared.txt",
                    "right.txt",
                    "truncate.txt",
                    "rename-target.txt",
                    "left-only.txt",
                    "right-only.txt",
                ];
                fetch_mounted(&fixture, 0, left.clone(), &final_paths).await;
                fetch_mounted(&fixture, 1, right.clone(), &final_paths).await;
                for mountpoint in [&left_mount, &right_mount] {
                    for (path, content) in [
                        ("shared.txt", b"left offline" as &[u8]),
                        ("right.txt", b"right offline"),
                        ("truncate.txt", b"xy"),
                        ("rename-target.txt", b"rename me"),
                        ("left-only.txt", b"left only"),
                        ("right-only.txt", b"right only"),
                    ] {
                        assert_eq!(
                            std::fs::read(mountpoint.join(path)).expect("converged mounted read"),
                            content
                        );
                    }
                    assert!(std::fs::metadata(mountpoint.join("delete.txt")).is_err());
                    assert!(std::fs::metadata(mountpoint.join("rename-source.txt")).is_err());
                }
                assert_eq!(file_system::FILESYSTEM_SYNC_PROTOCOL_VERSION, 1);

                for guard in guards {
                    guard.unmount().await.expect("unmount during native sync");
                }
                left.close();
                right.close();
                left_task
                    .await
                    .expect("final left sync joins")
                    .expect("final left sync stops");
                right_task
                    .await
                    .expect("final right sync joins")
                    .expect("final right sync stops");
                fixture.runtimes[0]
                    .remove_local_copy(&scope, id)
                    .await
                    .expect("managed-copy cleanup after unmount");
                fixture.peers.close().await;
            }),
        )
        .await
        .expect("mounted native Storage acceptance completes");
    });
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires /dev/fuse and unprivileged Linux mount support"]
fn real_mount_observes_native_policy_and_retirement_limits() {
    run_native_mount_test(|| async {
        tokio::time::timeout(
            Duration::from_secs(180),
            Box::pin(async {
                let fixture = Fixture::new().await;
                fixture.files[0]
                    .write("local.txt", b"retained local bytes")
                    .await
                    .expect("left local content");
                fixture.files[1]
                    .write("remote.txt", b"authorized remote bytes")
                    .await
                    .expect("right local content");
                let mountpoint = fixture._directory.0.join("policy-mount");
                std::fs::create_dir(&mountpoint).expect("policy mountpoint");
                let guard = file_system_fuse::mount((*fixture.files[0]).clone(), &mountpoint)
                    .await
                    .expect("policy mount");
                let [left, right] = fixture.transports().await;
                let left_task =
                    serve_side(&fixture, 0, left.clone(), fixture.control(0, None)).await;
                let right_task =
                    serve_side(&fixture, 1, right.clone(), fixture.control(1, None)).await;
                let scope = Scope {
                    owner: fixture.resource.owner_subject.clone(),
                    application: fixture
                        .resource
                        .application_id
                        .parse()
                        .expect("Application"),
                };
                let id = file_system::FileSystemId::parse(&fixture.resource.resource_id)
                    .expect("filesystem ID");
                let request = || OpenRequest {
                    path: "remote.txt".into(),
                    revision: None,
                };
                let handle = left
                    .open(fixture.peers.ids()[1], request())
                    .await
                    .expect("authorized remote open before policy changes");
                drop(handle);

                device_service::ofdb::selection_policy::DbSelectionPolicyRepo::new(
                    fixture.nodes[0].management.clone().client(),
                )
                .deselect_resource_owned(
                    fixture.nodes[0].devices[0],
                    &fixture.resource.owner_subject,
                    fixture
                        .resource
                        .application_id
                        .parse()
                        .expect("Application"),
                    "filesystem",
                    fixture.resource.resource_id.parse().expect("Resource ID"),
                )
                .await
                .expect("real local deselection");
                assert!(
                    left.open(fixture.peers.ids()[1], request()).await.is_err(),
                    "learned deselection denies later remote operations"
                );
                assert_eq!(
                    std::fs::read(mountpoint.join("local.txt"))
                        .expect("deselection retains local read"),
                    b"retained local bytes"
                );

                fixture.nodes[0].select(&fixture.resource).await;
                fixture.nodes[0].revoke(0).await;
                assert!(
                    left.open(fixture.peers.ids()[1], request()).await.is_err(),
                    "learned Device revocation denies later remote operations"
                );
                assert_eq!(
                    std::fs::read(mountpoint.join("local.txt"))
                        .expect("revocation retains local read"),
                    b"retained local bytes"
                );

                assert!(
                    fixture.runtimes[0]
                        .delete_resource(&scope, id)
                        .await
                        .expect("Resource deletion")
                );
                assert!(
                    fixture.runtimes[0].open_resource(&scope, id).await.is_err(),
                    "deleted Resource cannot be reopened"
                );
                assert_eq!(
                    std::fs::read(mountpoint.join("local.txt"))
                        .expect("deletion is not remote erasure"),
                    b"retained local bytes"
                );
                fixture.runtimes[0]
                    .remove_local_copy(&scope, id)
                    .await
                    .expect("managed-copy retirement");
                let retired = std::fs::read(mountpoint.join("local.txt"))
                    .expect_err("retired managed copy denies mounted operations");
                assert_eq!(retired.raw_os_error(), Some(libc::EACCES));

                guard.unmount().await.expect("retired mount unmount");
                left.close();
                right.close();
                let _ = left_task.await;
                let _ = right_task.await;
                fixture.peers.close().await;
            }),
        )
        .await
        .expect("mounted native policy acceptance completes");
    });
}
