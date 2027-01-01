#![allow(
    clippy::absolute_paths,
    reason = "test code uses fully qualified paths"
)]
use std::{
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicI64, Ordering},
    },
    time::Duration,
};

use futures_util::{SinkExt, StreamExt};
use of_model::{id::Id, storage::resource_catalog::ResourceKind};
use ofdb_sql::history::PullSide;
use ofdb_sql::{
    SessionConfig, SyncRole, SyncTransport,
    history::{
        HistoryPublication, HistoryRevision, SyncError, SyncManifest,
        SyncMessage as SqlSyncMessage, history_revision,
    },
};
use serde_json::{Value, json};
use storage_service::{GrantState, MemberRole, ResourceGrant, ResourceOwner};
use tokio::{net::TcpStream, task::JoinHandle, time::timeout};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async, tungstenite::Message};

use super::{
    AbortReason, AttachDirection, AttachRequest, AuthToken, FRAMING_VERSION, Frame, FrameCodec,
    FrameError, Hello, MAX_FRAME_PAYLOAD, ProtocolId, RouterState, StoreIdentity, SyncMessage,
    sync_router,
};
use crate::{
    execution_test_support::{TestDirectory, sql},
    idp_client::{IdpClient, IdpIntrospectionError},
    router::resources::local_resources,
};

#[test]
fn ws_frame_matches_existing_postcard_little_endian_payload_crc_contract() {
    let payload = SyncMessage::Ping.encode().expect("encode Ping");
    assert_eq!(payload, [5]);
    let bytes = FrameCodec::encode(&Frame {
        version: 1,
        flags: 0,
        payload,
    })
    .expect("frame");
    assert_eq!(&bytes[..7], &[1, 0, 1, 0, 0, 0, 5]);
    assert_eq!(&bytes[7..], &crc32fast::hash(&[5]).to_le_bytes());
    assert_eq!(
        SyncMessage::decode(&FrameCodec::decode(&bytes).expect("decode frame").payload)
            .expect("decode Ping"),
        SyncMessage::Ping
    );
}

#[test]
fn ws_frames_reject_flags_truncation_trailing_bytes_crc_and_oversize() {
    let bytes = FrameCodec::encode(&Frame {
        version: FRAMING_VERSION,
        flags: 0,
        payload: vec![5],
    })
    .expect("frame");
    let mut changed = bytes.clone();
    changed[1] = 1;
    assert_eq!(FrameCodec::decode(&changed), Err(FrameError::InvalidFlags));
    assert_eq!(FrameCodec::decode(&bytes[..9]), Err(FrameError::Truncated));
    let mut changed = bytes.clone();
    changed.push(0);
    assert_eq!(FrameCodec::decode(&changed), Err(FrameError::TrailingBytes));
    let mut changed = bytes.clone();
    changed[6] ^= 1;
    assert!(matches!(
        FrameCodec::decode(&changed),
        Err(FrameError::CrcMismatch { .. })
    ));
    let mut changed = bytes;
    changed[2..6].copy_from_slice(&(MAX_FRAME_PAYLOAD + 1).to_le_bytes());
    assert!(matches!(
        FrameCodec::decode(&changed),
        Err(FrameError::FrameTooLarge { .. })
    ));
    SyncMessage::decode(&[5, 0]).unwrap_err();
}

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn send(socket: &mut Socket, message: SyncMessage) {
    let payload = message.encode().expect("typed message");
    let bytes = FrameCodec::encode(&Frame {
        version: 1,
        flags: 0,
        payload,
    })
    .expect("typed frame");
    socket
        .send(Message::Binary(bytes.into()))
        .await
        .expect("send frame");
}

async fn receive(socket: &mut Socket) -> SyncMessage {
    let message = timeout(Duration::from_secs(15), socket.next())
        .await
        .expect("WS reply deadline")
        .expect("WS reply")
        .expect("WS transport");
    let Message::Binary(bytes) = message else {
        panic!("binary frame expected: {message:?}")
    };
    SyncMessage::decode(
        &FrameCodec::decode(&bytes)
            .expect("valid reply frame")
            .payload,
    )
    .expect("typed reply")
}

struct Fixture {
    url: String,
    identity: StoreIdentity,
    namespace: ResourceOwner,
    other_application: Id,

    idp_online: Arc<AtomicBool>,
    expires_at: Arc<AtomicI64>,
    authorization_details: Arc<Mutex<Option<Value>>>,

    databases: Arc<storage_service::database_runtime::DatabaseRuntime>,
    state: RouterState,
    tasks: Vec<JoinHandle<()>>,
    directory: TestDirectory,
}

impl Fixture {
    async fn new() -> Self {
        Self::with_storage(false).await
    }

    async fn with_storage(shared: bool) -> Self {
        let directory = TestDirectory::new();
        let application = Id::now_v7();
        let other_application = Id::now_v7();
        let identity = StoreIdentity {
            store_id: uuid::Uuid::now_v7(),
            replica_id: uuid::Uuid::now_v7(),
            creation_epoch: 1,
            schema_fingerprint: [0; 32],
        };

        let replica_root = directory.0.join("replicas");
        std::fs::create_dir(&replica_root).expect("test Replica root");
        let databases = if shared {
            use db::adapters::EmbeddedDatabase;
            let database = EmbeddedDatabase::open(directory.0.join("server"))
                .await
                .expect("shared host");
            storage_service::database_runtime::DatabaseRuntime::with_shared_control(
                database.storage(),
                database.client(),
                replica_root,
            )
            .expect("shared runtime")
        } else {
            storage_service::database_runtime::DatabaseRuntime::new(
                &directory.0.join("control"),
                &replica_root,
            )
            .expect("server databases")
        };
        let databases = Arc::new(databases);
        let idp_online = Arc::new(AtomicBool::new(true));
        let online = idp_online.clone();
        let expires_at = Arc::new(AtomicI64::new(i64::MAX));
        let expiry = expires_at.clone();
        let authorization_details = Arc::new(Mutex::new(Some(json!([
            { "type": "storage", "actions": ["read", "write"] }
        ]))));
        let details = authorization_details.clone();
        let idp = IdpClient::local(move |token| {
            let (subject, application) = if token == "other-user-token" {
                ("bob", other_application)
            } else if token == "member-token" {
                ("bob", application)
            } else {
                ("alice", application)
            };
            let exp = expiry.load(Ordering::Relaxed);
            let details = details.lock().expect("authorization details lock").clone();
            let online = online.load(Ordering::Relaxed);
            async move {
                if !online {
                    return Err(IdpIntrospectionError::ServiceUnavailable);
                }
                let mut response = json!({
                    "claims": { "type": "Bearer", "use": "Access", "exp": exp, "iat": 0, "nbf": 0,
                        "iss": "https://idp.example", "aud": "storage:sync", "resource": "storage:sync",
                        "client_id": "client", "sub": subject, "principal_type": "user", "scope": "" },
                    "applicationId": application.to_string()
                });
                if let Some(details) = details {
                    response["claims"]["authorization_details"] = details;
                }
                Ok(serde_json::from_value(response).expect("introspection"))
            }
        });
        let state = RouterState::new("http://localhost", "test-endpoint").with_idp_client(idp);
        let router = sync_router(
            state.clone(),
            local_resources(Some(databases.clone()), None),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("WS listener");
        let url = format!(
            "ws://{}/storage/sync/ws",
            listener.local_addr().expect("WS address")
        );
        let task = tokio::spawn(async move {
            axum::serve(listener, router).await.expect("WS server");
        });
        Self {
            url,
            identity,
            namespace: ResourceOwner {
                user_sub: "alice".into(),
                application_id: application,
            },
            other_application,

            idp_online,
            expires_at,
            authorization_details,

            databases,
            state,
            tasks: vec![task],
            directory,
        }
    }

    async fn hello(&self) -> Socket {
        self.hello_with(&self.identity).await
    }

    async fn hello_with(&self, identity: &StoreIdentity) -> Socket {
        let (mut socket, _) = connect_async(&self.url).await.expect("actual WS upgrade");
        send(
            &mut socket,
            SyncMessage::Hello(Hello {
                protocol_version: super::SYNC_PROTOCOL_VERSION,
                manifest: Vec::new(),
                store_identity: identity.clone(),
                supported_protocols: vec![ProtocolId::OfdbSql],
            }),
        )
        .await;
        assert!(matches!(receive(&mut socket).await, SyncMessage::Hello(_)));
        socket
    }

    async fn first_upload(&self) -> (Socket, SyncMessage) {
        let mut socket = self.hello().await;
        let mut payload = SyncMessage::AttachRequest(AttachRequest {
            store_identity: self.identity.clone(),
            auth_token: AuthToken(b"user-token".to_vec()),
            direction: AttachDirection::Bidirectional,
        })
        .encode()
        .expect("attach payload");
        payload[0] = 7;
        let bytes = FrameCodec::encode(&Frame {
            version: 1,
            flags: 0,
            payload,
        })
        .expect("first-upload frame");
        socket
            .send(Message::Binary(bytes.into()))
            .await
            .expect("send first upload");
        let response = receive(&mut socket).await;
        (socket, response)
    }

    async fn attach(&self) -> Socket {
        let (socket, response) = self.request_attach().await;
        assert!(matches!(response, SyncMessage::AttachResponse(response) if response.accepted));
        socket
    }

    async fn request_attach(&self) -> (Socket, SyncMessage) {
        let mut socket = self.hello().await;
        send(
            &mut socket,
            SyncMessage::AttachRequest(AttachRequest {
                store_identity: self.identity.clone(),
                auth_token: AuthToken(b"user-token".to_vec()),
                direction: AttachDirection::Bidirectional,
            }),
        )
        .await;
        let response = receive(&mut socket).await;
        (socket, response)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

struct ClientTransport(Socket);
impl SyncTransport for ClientTransport {
    type Error = io::Error;
    async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        send(
            &mut self.0,
            SyncMessage::OwnerMessage {
                protocol_id: ProtocolId::OfdbSql,
                payload: frame,
            },
        )
        .await;
        Ok(())
    }
    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        match receive(&mut self.0).await {
            SyncMessage::OwnerMessage {
                protocol_id: ProtocolId::OfdbSql,
                payload,
            } => Ok(payload),
            message => Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{message:?}"),
            )),
        }
    }
}

#[tokio::test]
async fn ws_read_write_member_exchanges_owner_history() {
    let fixture = Fixture::new().await;
    let owner = fixture
        .databases
        .open_selected(&fixture.namespace, fixture.identity.store_id)
        .expect("open owner Replica")
        .expect("selected Replica");
    let member = ofdb_sql::Database::in_memory();
    sql(&member, "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); INSERT INTO documents (value) VALUES ('from member')").await;
    grant_member(&fixture, MemberRole::ReadWrite);
    let (socket, response) = request_member(&fixture, AttachDirection::Bidirectional).await;
    assert!(
        matches!(response, SyncMessage::AttachResponse(ref reply) if reply.accepted && reply.granted_direction == AttachDirection::Bidirectional),
        "{response:?}"
    );
    member
        .history_session()
        .exchange(
            &mut ClientTransport(socket),
            &SessionConfig::default(),
            SyncRole::Initiator,
            || async { Ok(()) },
        )
        .await
        .expect("member exchanges history");
    assert_eq!(
        values(&owner).await,
        [ofdb_sql::Value::Text("from member".into())]
    );
}

#[tokio::test]
async fn ws_read_only_member_pulls_but_cannot_request_writes() {
    let fixture = Fixture::new().await;
    let owner = fixture
        .databases
        .open_selected(&fixture.namespace, fixture.identity.store_id)
        .expect("open owner Replica")
        .expect("selected Replica");
    sql(&owner, "CREATE TABLE documents (id INTEGER PRIMARY KEY, value TEXT); INSERT INTO documents VALUES (1, 'from owner')").await;
    grant_member(&fixture, MemberRole::ReadOnly);
    for direction in [AttachDirection::Push, AttachDirection::Bidirectional] {
        let (_, response) = request_member(&fixture, direction).await;
        assert_eq!(response, SyncMessage::Abort(AbortReason::Unauthorized));
    }
    let (socket, response) = request_member(&fixture, AttachDirection::Pull).await;
    assert!(
        matches!(response, SyncMessage::AttachResponse(reply) if reply.accepted && reply.granted_direction == AttachDirection::Pull)
    );
    let restored = ofdb_sql::Database::in_memory();
    restored
        .history_session()
        .restore(
            &mut ClientTransport(socket),
            &SessionConfig::default(),
            b"source".to_vec(),
            || Ok(()),
        )
        .await
        .expect("member pulls owner history");
    assert_eq!(
        values(&restored).await,
        [ofdb_sql::Value::Text("from owner".into())]
    );
}

#[tokio::test]
async fn ws_member_loses_access_after_revocation_or_deletion() {
    let fixture = Fixture::new().await;
    let (_, missing) = request_member(&fixture, AttachDirection::Bidirectional).await;
    assert_eq!(missing, SyncMessage::Abort(AbortReason::BackendUnavailable));
    let id = fixture.identity.store_id;
    assert!(
        fixture
            .databases
            .open_selected(&fixture.namespace, id)
            .expect("open owner Replica")
            .is_some()
    );
    let (_, non_member) = request_member(&fixture, AttachDirection::Bidirectional).await;
    assert_eq!(non_member, missing);
    grant_member(&fixture, MemberRole::ReadWrite);
    let (mut socket, response) = request_member(&fixture, AttachDirection::Bidirectional).await;
    assert!(matches!(response, SyncMessage::AttachResponse(reply) if reply.accepted));
    fixture
        .databases
        .catalog()
        .grants()
        .remove(
            fixture.namespace.application_id,
            ResourceKind::Sql,
            id,
            "bob",
        )
        .expect("revoke grant");
    send(&mut socket, SyncMessage::Ping).await;
    assert_eq!(
        receive(&mut socket).await,
        SyncMessage::Abort(AbortReason::Unauthorized)
    );
    grant_member(&fixture, MemberRole::ReadWrite);
    let (mut socket, response) = request_member(&fixture, AttachDirection::Bidirectional).await;
    assert!(matches!(response, SyncMessage::AttachResponse(reply) if reply.accepted));
    assert!(
        fixture
            .databases
            .delete(&fixture.namespace, id)
            .expect("tombstone owner Resource")
    );
    send(&mut socket, SyncMessage::Ping).await;
    assert_eq!(
        receive(&mut socket).await,
        SyncMessage::Abort(AbortReason::Unauthorized)
    );
    let (_, deleted) = request_member(&fixture, AttachDirection::Bidirectional).await;
    assert_eq!(deleted, missing);
}

#[tokio::test]
async fn ws_idp_outage_during_a_session_is_retryable_and_applies_nothing() {
    let fixture = Fixture::new().await;
    let source = ofdb_sql::Database::in_memory();
    sql(
        &source,
        "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); INSERT INTO documents (value) VALUES ('offline')",
    )
    .await;
    let target = fixture
        .databases
        .open_selected(&fixture.namespace, fixture.identity.store_id)
        .expect("target")
        .expect("selected");
    let before = revision_of(&target).await;
    let exchange = async |socket| {
        source
            .history_session()
            .exchange(
                &mut ClientTransport(socket),
                &SessionConfig::default(),
                SyncRole::Initiator,
                || async { Ok(()) },
            )
            .await
    };

    let socket = fixture.attach().await;
    fixture.idp_online.store(false, Ordering::Relaxed);
    let stopped = exchange(socket)
        .await
        .expect_err("no exchange without the IdP");
    assert!(
        format!("{stopped:?}").contains("BackendUnavailable"),
        "an outage is not a rejection: {stopped:?}"
    );
    assert_eq!(revision_of(&target).await, before);
    assert_eq!(
        fixture.request_attach().await.1,
        SyncMessage::Abort(AbortReason::BackendUnavailable)
    );

    fixture.idp_online.store(true, Ordering::Relaxed);
    exchange(fixture.attach().await)
        .await
        .expect("the same token works after the outage");

    // A token that expires during an outage is rejected without the IdP.
    let now = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_secs(),
    )
    .expect("time");
    fixture.expires_at.store(now + 2, Ordering::Relaxed);
    let mut socket = fixture.attach().await;
    fixture.idp_online.store(false, Ordering::Relaxed);
    tokio::time::sleep(Duration::from_secs(2)).await;
    send(&mut socket, SyncMessage::Ping).await;
    assert_eq!(
        receive(&mut socket).await,
        SyncMessage::Abort(AbortReason::Unauthorized)
    );
}

fn grant_member(fixture: &Fixture, role: MemberRole) {
    fixture
        .databases
        .catalog()
        .grants()
        .put(
            fixture.namespace.application_id,
            ResourceKind::Sql,
            fixture.identity.store_id,
            &ResourceGrant {
                member_subject: "bob".into(),
                role,
                public_key: vec![1],
                wrapped_key: vec![1],
                state: GrantState::Ready,
            },
        )
        .expect("grant Resource access");
}

async fn request_member(fixture: &Fixture, direction: AttachDirection) -> (Socket, SyncMessage) {
    let mut socket = fixture.hello().await;
    send(
        &mut socket,
        SyncMessage::AttachRequest(AttachRequest {
            store_identity: fixture.identity.clone(),
            auth_token: AuthToken(b"member-token".to_vec()),
            direction,
        }),
    )
    .await;
    let response = receive(&mut socket).await;
    (socket, response)
}

#[tokio::test]
async fn ws_sql_replica_in_shared_control_runtime_retires_without_leaving_stage_files() {
    let fixture = Fixture::with_storage(true).await;
    let source_host =
        ofdb_sql::SharedHost::create(fixture.directory.0.join("source.redb")).expect("source host");
    let source = ofdb_sql::Database::open_shared(&source_host, "source").expect("source namespace");
    sql(&source, "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); INSERT INTO documents (value) VALUES ('kept')").await;
    let target = fixture
        .databases
        .open_selected(&fixture.namespace, fixture.identity.store_id)
        .expect("target")
        .expect("selected resource");
    let mut transport = ClientTransport(fixture.attach().await);
    source
        .history_session()
        .exchange(
            &mut transport,
            &SessionConfig::default(),
            SyncRole::Initiator,
            || async { Ok(()) },
        )
        .await
        .expect("shared SQL exchange");
    assert_eq!(
        values(&target).await,
        [ofdb_sql::Value::Text("kept".into())]
    );
    let replica = fixture
        .directory
        .0
        .join("replicas/databases/alice")
        .join(fixture.namespace.application_id.to_string())
        .join(format!("{}.redb", fixture.identity.store_id));
    assert!(replica.is_file());
    fixture
        .databases
        .remove_local_copy(&fixture.namespace, fixture.identity.store_id)
        .await
        .expect("resource retirement");
    assert!(!replica.exists());
    target
        .client()
        .execute_sql("SELECT * FROM documents", None)
        .await
        .unwrap_err();
    assert!(fixture.directory.0.join("server/unified.redb").is_file());
    assert_eq!(
        std::fs::read_dir(fixture.directory.0.join("server"))
            .expect("single file host")
            .count(),
        1
    );
    assert!(!fixture.directory.0.join("staging").exists());
    let parent = replica.parent().expect("Replica parent");
    assert_eq!(
        std::fs::read_dir(parent).expect("Replica parent").count(),
        0,
        "retirement leaves no staging files"
    );
}

#[tokio::test]
async fn ws_real_typed_sql_exchange_is_scoped_and_retries_after_revocation() {
    let fixture = Fixture::new().await;
    let source =
        ofdb_sql::Database::open(fixture.directory.0.join("source.redb")).expect("source SQL");
    sql(&source, "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); INSERT INTO documents (value) VALUES ('kept')").await;
    let target = fixture
        .databases
        .open_selected(&fixture.namespace, fixture.identity.store_id)
        .expect("target")
        .expect("selected");
    let other = fixture
        .databases
        .open_selected(
            &ResourceOwner {
                user_sub: "bob".into(),
                application_id: fixture.namespace.application_id,
            },
            Id::now_v7(),
        )
        .expect("other namespace")
        .expect("other selected");
    sql(&other, "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); INSERT INTO documents (value) VALUES ('private')").await;
    let mut transport = ClientTransport(fixture.attach().await);
    source
        .history_session()
        .exchange(
            &mut transport,
            &SessionConfig::default(),
            SyncRole::Initiator,
            || async { Ok(()) },
        )
        .await
        .expect("real typed WS SQL exchange");
    assert_eq!(
        values(&target).await,
        [ofdb_sql::Value::Text("kept".into())]
    );
    assert_eq!(
        values(&other).await,
        [ofdb_sql::Value::Text("private".into())]
    );

    let mut socket = fixture.attach().await;
    fixture.expires_at.store(0, Ordering::Relaxed);
    send(
        &mut socket,
        SyncMessage::OwnerMessage {
            protocol_id: ProtocolId::OfdbSql,
            payload: vec![0],
        },
    )
    .await;
    assert_eq!(
        receive(&mut socket).await,
        SyncMessage::Abort(AbortReason::Unauthorized)
    );
    assert_eq!(
        values(&target).await,
        [ofdb_sql::Value::Text("kept".into())]
    );
    fixture.expires_at.store(i64::MAX, Ordering::Relaxed);
    sql(&source, "INSERT INTO documents (value) VALUES ('retry')").await;
    let mut transport = ClientTransport(fixture.attach().await);
    source
        .history_session()
        .exchange(
            &mut transport,
            &SessionConfig::default(),
            SyncRole::Initiator,
            || async { Ok(()) },
        )
        .await
        .expect("authorized reconnect exchange");
    assert_eq!(
        values(&target).await,
        [
            ofdb_sql::Value::Text("kept".into()),
            ofdb_sql::Value::Text("retry".into())
        ]
    );
}

struct PairedTransport {
    send: tokio::sync::mpsc::Sender<Vec<u8>>,
    receive: tokio::sync::mpsc::Receiver<Vec<u8>>,
}

impl SyncTransport for PairedTransport {
    type Error = io::Error;
    async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        self.send.send(frame).await.map_err(io::Error::other)
    }
    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        self.receive
            .recv()
            .await
            .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "peer closed"))
    }
}

#[tokio::test]
async fn ws_authorization_revoked_during_preapply_preserves_committed_history() {
    use super::{SessionAuthorization, authorize_session};
    use crate::execution_test_support::Gate;

    let fixture = Fixture::new().await;
    let source = ofdb_sql::Database::open(fixture.directory.0.join("source.redb")).expect("source");
    sql(&source, "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); INSERT INTO documents (value) VALUES ('denied')").await;
    let target = fixture
        .databases
        .open_selected(&fixture.namespace, fixture.identity.store_id)
        .expect("target")
        .expect("selected");
    let idp = fixture.state.idp_client.as_ref().expect("IdP client");
    let resources = local_resources(Some(fixture.databases.clone()), None);
    let auth = authorize_session(
        &resources,
        idp,
        "user-token",
        &fixture.identity,
        AttachDirection::Bidirectional,
        true,
    )
    .await
    .expect("initial authorization");
    let authorization = SessionAuthorization {
        resources: &resources,
        idp,
        token: "user-token",
        identity: &fixture.identity,
        expected: &auth,
        selected_owner: None,
        renew: true,
    };
    let gate = Gate::default();
    let (left, right_receive) = tokio::sync::mpsc::channel(16);
    let (right, left_receive) = tokio::sync::mpsc::channel(16);
    let config = SessionConfig::default();
    let mut run = Box::pin(async {
        tokio::join!(
            async {
                let mut transport = PairedTransport {
                    send: left,
                    receive: left_receive,
                };
                source
                    .history_session()
                    .exchange(&mut transport, &config, SyncRole::Initiator, || async {
                        Ok(())
                    })
                    .await
            },
            async {
                let mut transport = PairedTransport {
                    send: right,
                    receive: right_receive,
                };
                target
                    .history_session()
                    .exchange(&mut transport, &config, SyncRole::Responder, || async {
                        if target
                            .client()
                            .execute_sql("SELECT value FROM documents", None)
                            .await
                            .is_ok()
                        {
                            gate.pause().await;
                        }
                        authorization
                            .check()
                            .await
                            .map_err(|reason| format!("{reason:?}"))
                    })
                    .await
            },
        )
    });
    tokio::select! {
        result = &mut run => panic!("exchange ended before pre-apply: {result:?}"),
        reached = timeout(Duration::from_secs(15), gate.reached()) => {
            reached.expect("exchange reached a check after the schema commit");
        }
    }
    fixture.expires_at.store(0, Ordering::Relaxed);
    gate.release();
    let (_, denied) = timeout(Duration::from_secs(15), run)
        .await
        .expect("denied exchange ends");
    assert!(
        matches!(denied, Err(SyncError::PreApply(_))),
        "authorization guard must deny apply: {denied:?}"
    );
    assert!(
        values(&target).await.is_empty(),
        "the schema committed but the denied row did not"
    );
}

async fn values(database: &ofdb_sql::Database) -> Vec<ofdb_sql::Value> {
    database
        .client()
        .translate_and_execute(
            "SELECT value FROM documents ORDER BY value",
            &ofdb_sql::SqlTranslator,
        )
        .await
        .expect("observe SQL")[0]
        .rows
        .iter()
        .map(|row| row.values[0].clone())
        .collect()
}

#[tokio::test]
async fn ws_rejects_changed_identity_unsupported_direction_and_owner_protocol() {
    let fixture = Fixture::new().await;
    fixture
        .databases
        .open_selected(&fixture.namespace, fixture.identity.store_id)
        .expect("open Resource")
        .expect("existing Resource");
    let (_, response) = request_pull_or_push(&fixture, AttachDirection::Push).await;
    assert_eq!(response, SyncMessage::Abort(AbortReason::MalformedMessage));
    let mut socket = fixture.hello().await;
    let mut changed = fixture.identity.clone();
    changed.store_id = uuid::Uuid::now_v7();
    send(
        &mut socket,
        SyncMessage::AttachRequest(AttachRequest {
            store_identity: changed,
            auth_token: AuthToken(b"user-token".to_vec()),
            direction: AttachDirection::Bidirectional,
        }),
    )
    .await;
    assert_eq!(
        receive(&mut socket).await,
        SyncMessage::Abort(AbortReason::MalformedMessage)
    );
    let mut socket = fixture.attach().await;
    send(
        &mut socket,
        SyncMessage::OwnerMessage {
            protocol_id: ProtocolId::Other("kv".into()),
            payload: vec![],
        },
    )
    .await;
    assert_eq!(
        receive(&mut socket).await,
        SyncMessage::Abort(AbortReason::MalformedMessage)
    );
}

async fn request_pull_or_push(
    fixture: &Fixture,
    direction: AttachDirection,
) -> (Socket, SyncMessage) {
    let mut socket = fixture.hello().await;
    send(
        &mut socket,
        SyncMessage::AttachRequest(AttachRequest {
            store_identity: fixture.identity.clone(),
            auth_token: AuthToken(b"user-token".to_vec()),
            direction,
        }),
    )
    .await;
    let response = receive(&mut socket).await;
    (socket, response)
}

#[tokio::test]
async fn ws_pull_does_not_provision_a_selected_resource() {
    for shared in [false, true] {
        let fixture = Fixture::with_storage(shared).await;
        let (_, response) = request_pull_or_push(&fixture, AttachDirection::Pull).await;
        assert_eq!(
            response,
            SyncMessage::Abort(AbortReason::BackendUnavailable)
        );
        assert_eq!(
            fixture.databases.list(&fixture.namespace).expect("catalog"),
            [] as [storage_service::DatabaseResource; 0]
        );
    }
}

#[tokio::test]
async fn ws_pull_needs_read_and_never_accepts_incoming_sql_history() {
    let fixture = Fixture::new().await;
    *fixture.authorization_details.lock().expect("capability") =
        Some(json!([{ "type": "storage", "actions": ["write"] }]));
    let (_, denied) = request_pull_or_push(&fixture, AttachDirection::Pull).await;
    assert_eq!(denied, SyncMessage::Abort(AbortReason::Unauthorized));
    *fixture.authorization_details.lock().expect("capability") =
        Some(json!([{ "type": "storage", "actions": ["read"] }]));
    let remote = fixture
        .databases
        .open_selected(&fixture.namespace, fixture.identity.store_id)
        .expect("remote database")
        .expect("selected resource");
    sql(&remote, "CREATE TABLE documents (id INTEGER PRIMARY KEY, value TEXT); INSERT INTO documents VALUES (1, 'only remote')").await;
    let before = remote.history_manifest().await.expect("source history");
    let (socket, response) = request_pull_or_push(&fixture, AttachDirection::Pull).await;
    assert!(
        matches!(response, SyncMessage::AttachResponse(response) if response.granted_direction == AttachDirection::Pull)
    );
    let restored = ofdb_sql::Database::in_memory();
    restored
        .history_session()
        .restore(
            &mut ClientTransport(socket),
            &SessionConfig::default(),
            b"source".to_vec(),
            || Ok(()),
        )
        .await
        .expect("read-only restore");
    assert_eq!(
        values(&restored).await,
        [ofdb_sql::Value::Text("only remote".into())]
    );
    assert_eq!(
        restored.initial_restore_tag().await.expect("local tag"),
        Some(b"source".to_vec())
    );

    assert_eq!(
        restored.history_manifest().await.expect("tag stays local"),
        before
    );

    let (socket, _) = request_pull_or_push(&fixture, AttachDirection::Pull).await;
    let sender = ofdb_sql::Database::in_memory();
    sql(&sender, "CREATE TABLE documents (id INTEGER PRIMARY KEY, value TEXT); INSERT INTO documents VALUES (2, 'not allowed')").await;
    let result = sender
        .history_session()
        .exchange(
            &mut ClientTransport(socket),
            &SessionConfig::default(),
            SyncRole::Initiator,
            || async { Ok(()) },
        )
        .await;
    assert!(
        matches!(result, Err(SyncError::Transport(error)) if error.to_string().contains("MalformedMessage"))
    );
    assert_eq!(
        remote.history_manifest().await.expect("no remote write"),
        before
    );
    let (mut socket, response) = request_pull_or_push(&fixture, AttachDirection::Pull).await;
    assert!(matches!(response, SyncMessage::AttachResponse(_)));
    fixture.expires_at.store(0, Ordering::Relaxed);
    send(
        &mut socket,
        SyncMessage::OwnerMessage {
            protocol_id: ProtocolId::OfdbSql,
            payload: vec![],
        },
    )
    .await;
    assert_eq!(
        receive(&mut socket).await,
        SyncMessage::Abort(AbortReason::Unauthorized)
    );
}

struct WriteAfterPullManifest {
    transport: ClientTransport,
    writer: Option<Arc<ofdb_sql::Database>>,
}

impl SyncTransport for WriteAfterPullManifest {
    type Error = io::Error;

    async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        self.transport.send(frame).await
    }

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        let frame = self.transport.receive().await?;
        if matches!(
            postcard::from_bytes(&frame),
            Ok(SqlSyncMessage::TableRangeDigests { .. } | SqlSyncMessage::RangeDigestsEnd { .. })
        ) && let Some(writer) = self.writer.take()
        {
            sql(
                &writer,
                "UPDATE documents SET value = 'later'; INSERT INTO documents VALUES (2, 'new')",
            )
            .await;
        }
        Ok(frame)
    }
}

#[tokio::test]
async fn ws_pull_serves_one_snapshot_even_if_a_write_commits_during_exchange() {
    let fixture = Fixture::with_storage(true).await;
    *fixture.authorization_details.lock().expect("capability") =
        Some(json!([{ "type": "storage", "actions": ["read"] }]));
    let remote = fixture
        .databases
        .open_selected(&fixture.namespace, fixture.identity.store_id)
        .expect("open resource")
        .expect("selected resource");
    sql(&remote, "CREATE TABLE documents (id INTEGER PRIMARY KEY, value TEXT); INSERT INTO documents VALUES (1, 'snapshot')").await;
    let snapshot = revision_of(&remote).await;
    let mut socket = fixture.hello().await;
    send(
        &mut socket,
        SyncMessage::RevisionedPull(fixture.publication_request(AttachDirection::Pull), None),
    )
    .await;
    let response = receive(&mut socket).await;
    assert!(
        matches!(response, SyncMessage::AttachResponse(response) if response.granted_direction == AttachDirection::Pull)
    );
    let staged = ofdb_sql::Database::in_memory();
    let mut transport = WriteAfterPullManifest {
        transport: ClientTransport(socket),
        writer: Some(remote.clone()),
    };
    staged
        .history_session()
        .restore(
            &mut transport,
            &SessionConfig::default(),
            Vec::new(),
            || Ok(()),
        )
        .await
        .expect("read a coherent snapshot");
    assert_eq!(
        values(&staged).await,
        [ofdb_sql::Value::Text("snapshot".into())]
    );
    let SyncMessage::SnapshotRevision(delivered, Some(_)) =
        receive(&mut transport.transport.0).await
    else {
        panic!("expected the delivered snapshot revision");
    };
    assert_eq!(delivered, snapshot);
    assert_eq!(revision_of(&staged).await, delivered);
    assert_ne!(revision_of(&remote).await, delivered);
    assert_eq!(values(&remote).await.len(), 2);
}

#[tokio::test]
async fn ws_first_upload_rejects_even_dropped_remote_schema_without_changing_history() {
    let fixture = Fixture::new().await;
    let target = fixture
        .databases
        .open_selected(&fixture.namespace, fixture.identity.store_id)
        .expect("open target")
        .expect("selected target");
    sql(
        &target,
        "CREATE TABLE prior (id UUID PRIMARY KEY); DROP TABLE prior",
    )
    .await;
    let before = target.history_manifest().await.expect("remote history");
    assert_ne!(before, SyncManifest::default());

    let (_, response) = fixture.first_upload().await;
    assert_eq!(response.encode().expect("abort payload"), [4, 4]);
    assert_eq!(
        target.history_manifest().await.expect("retained history"),
        before
    );
}

async fn stage_upload(source: &ofdb_sql::Database, socket: Socket) -> Socket {
    let mut transport = ClientTransport(socket);
    timeout(
        Duration::from_secs(15),
        source.history_session().exchange(
            &mut transport,
            &SessionConfig::default(),
            SyncRole::Initiator,
            || async { Ok(()) },
        ),
    )
    .await
    .expect("SQL exchange deadline")
    .expect("SQL exchange with private staging database");
    transport.0
}

#[tokio::test]
async fn ws_first_upload_publishes_history_and_refuses_replay_on_same_resource() {
    for shared in [false, true] {
        let fixture = Fixture::with_storage(shared).await;
        let unrelated = fixture.directory.0.join("staging");
        std::fs::write(&unrelated, b"unrelated local data").expect("unrelated local file");
        let source = ofdb_sql::Database::in_memory();
        sql(&source, "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); CREATE INDEX by_value ON documents (value); INSERT INTO documents (value) VALUES ('kept'), ('deleted'); DELETE FROM documents WHERE value = 'deleted'").await;
        let before = source.history_manifest().await.expect("source history");
        let target = fixture
            .databases
            .open_selected(&fixture.namespace, fixture.identity.store_id)
            .expect("open target")
            .expect("selected target");
        // A client's upload is new data for this Node's peers, so it wakes replication.
        let mut wake = target.subscribe_local_commits().expect("local commits");
        let baseline = wake.pending();
        wake.acknowledge(&baseline);
        let (socket, response) = fixture.first_upload().await;
        assert!(matches!(response, SyncMessage::AttachResponse(response) if response.accepted));
        let receipt = receive(&mut stage_upload(&source, socket).await).await;
        assert_eq!(
            receipt,
            SyncMessage::FirstUploadPublished(target.change_watermark().expect("watermark"))
        );
        assert_ne!(wake.pending().invalidations().len(), 0);
        assert_eq!(
            values(&target).await,
            [ofdb_sql::Value::Text("kept".into())]
        );
        assert_eq!(
            target.history_manifest().await.expect("published history"),
            before
        );
        assert_eq!(
            source.history_manifest().await.expect("source unchanged"),
            before
        );

        let (_, response) = fixture.first_upload().await;
        assert_eq!(
            response,
            SyncMessage::Abort(AbortReason::DestinationHasHistory)
        );
        assert_eq!(target.history_manifest().await.expect("no replay"), before);
        assert_eq!(
            std::fs::read(unrelated).expect("untouched local file"),
            b"unrelated local data"
        );
    }
}

#[tokio::test]
#[allow(
    clippy::significant_drop_tightening,
    reason = "writer is intentionally held while the competing exchange commits"
)]
async fn ws_first_upload_loses_to_sql_write_after_attach_without_merging_either_side() {
    for shared in [false, true] {
        let fixture = Fixture::with_storage(shared).await;
        let source = ofdb_sql::Database::in_memory();
        sql(&source, "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); INSERT INTO documents (value) VALUES ('local')").await;
        let local = source.history_manifest().await.expect("source history");
        let target = fixture
            .databases
            .open_selected(&fixture.namespace, fixture.identity.store_id)
            .expect("open target")
            .expect("selected target");
        let (socket, response) = fixture.first_upload().await;
        assert!(matches!(response, SyncMessage::AttachResponse(response) if response.accepted));

        let socket = {
            let client = target.client();
            let mut writer = client
                .transaction()
                .await
                .expect("begin writer during upload");
            writer.execute_sql("CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); INSERT INTO documents (value) VALUES ('remote')", None).await.expect("write competing history");
            // Standalone Redb serializes writers. Finish SQL exchange while the competing
            // transaction still owns the writer, then prove it can commit while publish waits.
            let socket = if shared {
                socket
            } else {
                stage_upload(&source, socket).await
            };
            timeout(Duration::from_secs(5), writer.commit())
                .await
                .expect("writer commit deadline")
                .expect("competing commit");
            socket
        };
        let remote = target.history_manifest().await.expect("competing history");
        let mut socket = if shared {
            stage_upload(&source, socket).await
        } else {
            socket
        };
        let receipt = receive(&mut socket).await;
        assert_eq!(
            receipt,
            SyncMessage::Abort(AbortReason::DestinationHasHistory)
        );
        assert_eq!(
            target.history_manifest().await.expect("no remote merge"),
            remote
        );
        assert_eq!(
            source.history_manifest().await.expect("no local merge"),
            local
        );
    }
}

impl Fixture {
    fn publication_request(&self, direction: AttachDirection) -> AttachRequest {
        AttachRequest {
            store_identity: self.identity.clone(),
            auth_token: AuthToken(b"user-token".to_vec()),
            direction,
        }
    }

    async fn compare(&self, publication: HistoryPublication) -> Socket {
        self.compare_with(
            self.publication_request(AttachDirection::Bidirectional),
            publication,
        )
        .await
    }

    async fn compare_with(
        &self,
        request: AttachRequest,
        publication: HistoryPublication,
    ) -> Socket {
        let mut socket = self.hello_with(&request.store_identity).await;
        send(
            &mut socket,
            SyncMessage::ComparePublish(request, publication),
        )
        .await;
        assert!(
            matches!(receive(&mut socket).await, SyncMessage::AttachResponse(response) if response.accepted)
        );
        socket
    }

    async fn receipt(&self, publication: HistoryPublication) -> SyncMessage {
        self.publication_outcome(SyncMessage::CheckPublication(
            self.publication_request(AttachDirection::Bidirectional),
            publication,
        ))
        .await
    }

    async fn resolve(&self, publication: HistoryPublication) -> SyncMessage {
        self.publication_outcome(SyncMessage::ResolvePublication(
            self.publication_request(AttachDirection::Bidirectional),
            publication,
        ))
        .await
    }

    async fn publication_outcome(&self, request: SyncMessage) -> SyncMessage {
        let mut socket = self.hello().await;
        send(&mut socket, request).await;
        match receive(&mut socket).await {
            SyncMessage::AttachResponse(response) if response.accepted => {
                receive(&mut socket).await
            }
            abort => abort,
        }
    }

    async fn revisioned_pull(&self, snapshot: &ofdb_sql::Database) -> HistoryRevision {
        let mut socket = self.hello().await;
        send(
            &mut socket,
            SyncMessage::RevisionedPull(self.publication_request(AttachDirection::Pull), None),
        )
        .await;
        assert!(
            matches!(receive(&mut socket).await, SyncMessage::AttachResponse(response) if response.granted_direction == AttachDirection::Pull)
        );
        let mut transport = ClientTransport(socket);
        snapshot
            .history_session()
            .restore(&mut transport, &SessionConfig::default(), vec![], || Ok(()))
            .await
            .expect("restore private snapshot");
        let SyncMessage::SnapshotRevision(revision, _) = receive(&mut transport.0).await else {
            panic!("expected revision for delivered snapshot");
        };
        assert_eq!(revision, revision_of(snapshot).await);
        let close = timeout(Duration::from_secs(5), transport.0.next())
            .await
            .expect("snapshot session sends a close frame");
        assert!(matches!(close, Some(Ok(Message::Close(_)))), "{close:?}");
        revision
    }
}

async fn revision_of(database: &ofdb_sql::Database) -> HistoryRevision {
    history_revision(&database.export_history().await.expect("snapshot history"))
}

#[tokio::test]
async fn ws_compare_deadline_requires_durable_resolution() {
    let fixture = Fixture::new().await;
    let target = fixture
        .databases
        .open_selected(&fixture.namespace, fixture.identity.store_id)
        .expect("open target")
        .expect("selected target");
    sql(
        &target,
        "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT)",
    )
    .await;
    let snapshot = ofdb_sql::Database::in_memory();
    let expected = fixture.revisioned_pull(&snapshot).await;
    let publication = HistoryPublication {
        operation: uuid::Uuid::now_v7(),
        expected,
        candidate: expected,
    };
    let mut socket = fixture.compare(publication).await;

    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(121)).await;
    tokio::time::resume();

    let response = timeout(Duration::from_secs(5), socket.next())
        .await
        .expect("deadline closes the socket");
    assert!(
        !matches!(response, Some(Ok(Message::Binary(_)))),
        "{response:?}"
    );
    assert_eq!(
        fixture.receipt(publication).await,
        SyncMessage::PublicationStatus(false)
    );
    assert_eq!(
        fixture.resolve(publication).await,
        SyncMessage::PublicationResolved(false)
    );
    let late = fixture.compare(publication).await;
    let mut late = stage_upload(&snapshot, late).await;
    assert_eq!(
        receive(&mut late).await,
        SyncMessage::Abort(AbortReason::PublicationAlreadyUsed)
    );
}

#[tokio::test]
async fn ws_compare_publish_rejects_stale_revision_and_checks_lost_receipt() {
    for shared in [false, true] {
        let fixture = Fixture::with_storage(shared).await;
        let target = fixture
            .databases
            .open_selected(&fixture.namespace, fixture.identity.store_id)
            .expect("open target")
            .expect("selected target");
        sql(&target, "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); INSERT INTO documents (value) VALUES ('remote'), ('deleted'); DELETE FROM documents WHERE value = 'deleted'").await;
        let source = ofdb_sql::Database::in_memory();
        let expected = fixture.revisioned_pull(&source).await;
        sql(&source, "INSERT INTO documents (value) VALUES ('local')").await;
        let publication = HistoryPublication {
            operation: uuid::Uuid::now_v7(),
            expected,
            candidate: revision_of(&source).await,
        };
        assert_eq!(
            fixture.receipt(publication).await,
            SyncMessage::PublicationStatus(false)
        );

        let cancelled = HistoryPublication {
            operation: uuid::Uuid::now_v7(),
            ..publication
        };
        let in_flight = fixture.compare(cancelled).await;
        assert_eq!(
            fixture.resolve(cancelled).await,
            SyncMessage::PublicationResolved(false)
        );
        assert_eq!(
            fixture.resolve(cancelled).await,
            SyncMessage::PublicationResolved(false)
        );
        assert_eq!(
            fixture
                .resolve(HistoryPublication {
                    candidate: [0; 32],
                    ..cancelled
                })
                .await,
            SyncMessage::Abort(AbortReason::PublicationAlreadyUsed)
        );
        let mut delayed = stage_upload(&source, in_flight).await;
        assert_eq!(
            receive(&mut delayed).await,
            SyncMessage::Abort(AbortReason::PublicationAlreadyUsed)
        );
        assert_eq!(revision_of(&target).await, expected);

        let socket = fixture.compare(publication).await;
        sql(&target, "INSERT INTO documents (value) VALUES ('concurrent'); DELETE FROM documents WHERE value = 'concurrent'").await;
        let changed = revision_of(&target).await;
        assert_ne!(changed, expected);
        let mut socket = stage_upload(&source, socket).await;
        assert_eq!(
            receive(&mut socket).await,
            SyncMessage::Abort(AbortReason::DestinationChanged)
        );
        assert_eq!(revision_of(&target).await, changed);
        assert_eq!(
            fixture.receipt(publication).await,
            SyncMessage::PublicationStatus(false)
        );

        let snapshot = ofdb_sql::Database::in_memory();
        let expected = fixture.revisioned_pull(&snapshot).await;
        let local = ofdb_sql::Database::in_memory();
        sql(&local, "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); INSERT INTO documents (value) VALUES ('local')").await;
        let source = local
            .stage_history(
                &snapshot,
                &[ofdb_sql::HistoryRecord {
                    table: "documents",
                    identity: "id",
                    stable: &[],
                    envelope: &["value"],
                    resolve_by: &[],
                }],
            )
            .await
            .expect("reconcile independently populated snapshots")
            .into_memory_database()
            .await
            .expect("open the private candidate");
        let publication = HistoryPublication {
            operation: uuid::Uuid::now_v7(),
            expected,
            candidate: revision_of(&source).await,
        };
        let socket = stage_upload(&source, fixture.compare(publication).await).await;
        // A control-plane response was lost to the caller. Wait for commit without reading it.
        timeout(Duration::from_secs(10), async {
            while revision_of(&target).await != publication.candidate {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("committed without reading original receipt");
        drop(socket);
        assert_eq!(
            values(&target).await,
            [
                ofdb_sql::Value::Text("local".into()),
                ofdb_sql::Value::Text("remote".into())
            ]
        );
        assert_eq!(
            fixture.receipt(publication).await,
            SyncMessage::PublicationStatus(true)
        );
        assert_eq!(
            fixture
                .receipt(HistoryPublication {
                    candidate: [0; 32],
                    ..publication
                })
                .await,
            SyncMessage::Abort(AbortReason::PublicationAlreadyUsed)
        );
        assert_eq!(
            fixture.resolve(publication).await,
            SyncMessage::PublicationResolved(true)
        );
        let mut replay = stage_upload(&source, fixture.compare(publication).await).await;
        assert_eq!(
            receive(&mut replay).await,
            SyncMessage::Abort(AbortReason::PublicationAlreadyUsed)
        );
        // A new consent can confirm the same history, without replaying the old operation.
        let same_history = HistoryPublication {
            operation: uuid::Uuid::now_v7(),
            expected: publication.candidate,
            candidate: publication.candidate,
        };
        let mut confirmed = stage_upload(&source, fixture.compare(same_history).await).await;
        assert_eq!(
            receive(&mut confirmed).await,
            SyncMessage::ComparePublished(
                same_history,
                target.change_watermark().expect("watermark")
            )
        );
        assert_eq!(revision_of(&target).await, publication.candidate);
        sql(&target, "INSERT INTO documents (value) VALUES ('later')").await;
        assert_eq!(
            fixture.receipt(publication).await,
            SyncMessage::PublicationStatus(true)
        );
        fixture.expires_at.store(0, Ordering::Relaxed);
        assert_eq!(
            fixture.receipt(publication).await,
            SyncMessage::Abort(AbortReason::Unauthorized)
        );
        assert_eq!(
            fixture.resolve(cancelled).await,
            SyncMessage::Abort(AbortReason::Unauthorized)
        );
    }
}

#[tokio::test]
#[allow(
    clippy::significant_drop_tightening,
    reason = "writer is intentionally held while the SQL exchange is staged"
)]
async fn ws_compare_publish_denied_while_writer_is_held_leaves_no_receipt() {
    let fixture = Fixture::new().await;
    let target = fixture
        .databases
        .open_selected(&fixture.namespace, fixture.identity.store_id)
        .expect("open target")
        .expect("selected target");
    sql(&target, "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); INSERT INTO documents (value) VALUES ('remote')").await;
    let source = ofdb_sql::Database::in_memory();
    let expected = fixture.revisioned_pull(&source).await;
    sql(&source, "INSERT INTO documents (value) VALUES ('local')").await;
    let publication = HistoryPublication {
        operation: uuid::Uuid::now_v7(),
        expected,
        candidate: revision_of(&source).await,
    };
    let socket = fixture.compare(publication).await;
    let mut socket = {
        let writer = target
            .client()
            .transaction()
            .await
            .expect("hold writer until after SQL exchange");
        let socket = stage_upload(&source, socket).await;
        fixture
            .expires_at
            .store(super::unix_time_seconds() - 1, Ordering::Relaxed);
        writer
            .rollback()
            .await
            .expect("release writer without changes");
        socket
    };
    assert_eq!(
        receive(&mut socket).await,
        SyncMessage::Abort(AbortReason::Unauthorized)
    );
    fixture.expires_at.store(i64::MAX, Ordering::Relaxed);
    assert_eq!(revision_of(&target).await, expected);
    assert_eq!(
        fixture.receipt(publication).await,
        SyncMessage::PublicationStatus(false)
    );
}

#[tokio::test]
async fn ws_retirement_fences_compare_waiting_to_publish_across_path_reuse() {
    let fixture = Fixture::new().await;
    let id = fixture.identity.store_id;
    let target = fixture
        .databases
        .open_selected(&fixture.namespace, id)
        .expect("open target")
        .expect("selected target");
    let source = ofdb_sql::Database::in_memory();
    sql(&source, "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); INSERT INTO documents (value) VALUES ('stale')").await;
    let publication = HistoryPublication {
        operation: uuid::Uuid::now_v7(),
        expected: revision_of(&target).await,
        candidate: revision_of(&source).await,
    };
    let socket = fixture.compare(publication).await;
    let client = target.client();
    let _writer = client.transaction().await.expect("hold destination writer");
    let mut socket = stage_upload(&source, socket).await;

    let other = ResourceOwner {
        user_sub: "bob".into(),
        application_id: Id::now_v7(),
    };
    let other = fixture
        .databases
        .open_selected(&other, Id::now_v7())
        .expect("open other namespace")
        .expect("selected other Replica");
    sql(&other, "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); INSERT INTO documents (value) VALUES ('private')").await;
    let selected = [(
        fixture.namespace.user_sub.clone(),
        fixture.namespace.application_id,
        id,
    )];
    fixture
        .databases
        .reconcile_selected_copies(&selected)
        .await
        .expect("observe selection");
    timeout(
        Duration::from_secs(5),
        fixture.databases.reconcile_selected_copies(&[]),
    )
    .await
    .expect("retirement deadline")
    .expect("retire deselected copy");
    fixture
        .databases
        .reconcile_selected_copies(&selected)
        .await
        .expect("reselect");
    let replacement = fixture
        .databases
        .open_selected(&fixture.namespace, id)
        .expect("open replacement")
        .expect("reselected Replica");
    assert!(matches!(receive(&mut socket).await, SyncMessage::Abort(_)));
    assert_eq!(revision_of(&replacement).await, publication.expected);
    assert_eq!(
        fixture.receipt(publication).await,
        SyncMessage::PublicationStatus(false)
    );
    assert_eq!(
        values(&other).await,
        [ofdb_sql::Value::Text("private".into())]
    );
    target.history_manifest().await.unwrap_err();
}

#[tokio::test]
#[allow(
    clippy::significant_drop_tightening,
    reason = "both writers are intentionally held while both exchanges are staged"
)]
async fn ws_deletion_fences_pending_publish_while_other_namespace_publishes() {
    use std::fs;

    let fixture = Fixture::with_storage(true).await;
    let id = fixture.identity.store_id;
    let other = ResourceOwner {
        user_sub: "bob".into(),
        application_id: fixture.other_application,
    };
    let other_id = Id::now_v7();
    let [target, other_target] =
        [(&fixture.namespace, id), (&other, other_id)].map(|(scope, id)| {
            fixture
                .databases
                .open_selected(scope, id)
                .expect("open named Replica")
                .expect("selected Replica")
        });
    let source = ofdb_sql::Database::in_memory();
    let other_source = ofdb_sql::Database::in_memory();
    sql(&target, "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); INSERT INTO documents (value) VALUES ('accepted')").await;
    let expected = fixture.revisioned_pull(&source).await;
    sql(&source, "INSERT INTO documents (value) VALUES ('stale')").await;
    sql(&other_source, "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); INSERT INTO documents (value) VALUES ('other-namespace-content-marker')").await;
    let operation = uuid::Uuid::now_v7();
    let publication = HistoryPublication {
        operation,
        expected,
        candidate: revision_of(&source).await,
    };
    let other_publication = HistoryPublication {
        operation,
        expected: revision_of(&other_target).await,
        candidate: revision_of(&other_source).await,
    };
    let socket = fixture.compare(publication).await;
    let mut other_request = fixture.publication_request(AttachDirection::Bidirectional);
    other_request.auth_token = AuthToken(b"other-user-token".to_vec());
    other_request.store_identity.store_id = other_id;
    let other_socket = fixture
        .compare_with(other_request.clone(), other_publication)
        .await;
    let client = target.client();
    let other_client = other_target.client();
    let writer = client.transaction().await.expect("hold first writer");
    let other_writer = other_client
        .transaction()
        .await
        .expect("hold second writer");
    let (mut socket, mut other_socket) = tokio::join!(
        Box::pin(stage_upload(&source, socket)),
        Box::pin(stage_upload(&other_source, other_socket))
    );

    assert!(
        fixture
            .databases
            .delete(&fixture.namespace, id)
            .expect("record deletion")
    );
    other_writer.rollback().await.expect("release other writer");
    assert!(matches!(
        receive(&mut other_socket).await,
        SyncMessage::ComparePublished(receipt, Some(_)) if receipt == other_publication
    ));
    writer.rollback().await.expect("release deleted writer");
    assert_eq!(
        receive(&mut socket).await,
        SyncMessage::Abort(AbortReason::Unauthorized)
    );
    assert_eq!(revision_of(&target).await, publication.expected);
    assert_eq!(
        values(&target).await,
        [ofdb_sql::Value::Text("accepted".into())]
    );
    assert_eq!(
        fixture.receipt(publication).await,
        SyncMessage::Abort(AbortReason::BackendUnavailable)
    );
    let mut other_socket = fixture.hello_with(&other_request.store_identity).await;
    send(
        &mut other_socket,
        SyncMessage::CheckPublication(other_request, other_publication),
    )
    .await;
    assert!(
        matches!(receive(&mut other_socket).await, SyncMessage::AttachResponse(reply) if reply.accepted)
    );
    assert_eq!(
        receive(&mut other_socket).await,
        SyncMessage::PublicationStatus(true)
    );
    assert_eq!(
        values(&other_target).await,
        [ofdb_sql::Value::Text(
            "other-namespace-content-marker".into()
        )]
    );
    assert!(
        fixture
            .databases
            .open_selected(&fixture.namespace, id)
            .expect("check deleted selection")
            .is_none()
    );
    let node_store = fixture.directory.0.join("server");
    assert!(!fixture.directory.0.join("sync-staging").exists());
    assert!(!node_store.join("sync-staging").exists());
    let control = fs::read(node_store.join("unified.redb")).expect("read Node control store");
    let marker = b"other-namespace-content-marker";
    assert!(!control.windows(marker.len()).any(|bytes| bytes == marker));
}

#[tokio::test]
#[allow(
    clippy::significant_drop_tightening,
    reason = "writer is intentionally held while the compare publish waits"
)]
async fn ws_detached_root_fences_compare_waiting_for_writer() {
    use std::fs;

    let fixture = Fixture::new().await;
    let target = fixture
        .databases
        .open_selected(&fixture.namespace, fixture.identity.store_id)
        .expect("open target")
        .expect("selected target");
    let source = ofdb_sql::Database::in_memory();
    sql(&source, "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); INSERT INTO documents (value) VALUES ('candidate')").await;
    let publication = HistoryPublication {
        operation: uuid::Uuid::now_v7(),
        expected: revision_of(&target).await,
        candidate: revision_of(&source).await,
    };
    let socket = fixture.compare(publication).await;
    let client = target.client();
    let writer = client.transaction().await.expect("hold destination writer");
    let mut socket = stage_upload(&source, socket).await;
    let root = fixture.directory.0.join("replicas");
    let moved = fixture.directory.0.join("detached");
    fs::rename(&root, &moved).expect("detach Device Replica root");
    writer.rollback().await.expect("release destination writer");
    assert_eq!(
        receive(&mut socket).await,
        SyncMessage::Abort(AbortReason::Unauthorized)
    );
    assert!(!root.exists(), "sync did not recreate the root");
    fs::rename(moved, &root).expect("restore the original root");
    assert_eq!(revision_of(&target).await, publication.expected);
    assert_eq!(
        fixture.receipt(publication).await,
        SyncMessage::PublicationStatus(false)
    );
    let mut retry = stage_upload(&source, fixture.compare(publication).await).await;
    assert_eq!(
        receive(&mut retry).await,
        SyncMessage::ComparePublished(publication, target.change_watermark().expect("watermark"))
    );
}

struct DisconnectBeforeRecovery {
    transport: ClientTransport,
}

impl SyncTransport for DisconnectBeforeRecovery {
    type Error = io::Error;

    async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        if matches!(
            postcard::from_bytes(&frame),
            Ok(SqlSyncMessage::RequestSnapshots { .. })
        ) {
            self.transport
                .0
                .close(None)
                .await
                .map_err(io::Error::other)?;
            return Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "test interrupted upload",
            ));
        }
        self.transport.send(frame).await
    }

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        self.transport.receive().await
    }
}

#[tokio::test]
async fn ws_first_upload_disconnect_before_completion_can_retry_same_resource() {
    let fixture = Fixture::with_storage(true).await;
    let source = ofdb_sql::Database::in_memory();
    sql(&source, "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); INSERT INTO documents (value) VALUES ('local')").await;
    let before = source.history_manifest().await.expect("source history");
    let target = fixture
        .databases
        .open_selected(&fixture.namespace, fixture.identity.store_id)
        .expect("open target")
        .expect("selected target");
    let (socket, response) = fixture.first_upload().await;
    assert!(matches!(response, SyncMessage::AttachResponse(response) if response.accepted));
    let error = source
        .history_session()
        .exchange(
            &mut DisconnectBeforeRecovery {
                transport: ClientTransport(socket),
            },
            &SessionConfig::default(),
            SyncRole::Initiator,
            || async { Ok(()) },
        )
        .await
        .expect_err("interrupted after the first SQL transfer round");
    assert!(
        matches!(error, SyncError::Transport(error) if error.kind() == io::ErrorKind::ConnectionAborted)
    );
    assert_eq!(
        target.history_manifest().await.expect("target history"),
        SyncManifest::default()
    );
    assert_eq!(
        source.history_manifest().await.expect("source unchanged"),
        before
    );

    let (socket, response) = fixture.first_upload().await;
    assert!(matches!(response, SyncMessage::AttachResponse(response) if response.accepted));
    assert!(matches!(
        receive(&mut stage_upload(&source, socket).await).await,
        SyncMessage::FirstUploadPublished(Some(_))
    ));
    assert_eq!(
        target.history_manifest().await.expect("published retry"),
        before
    );
}

fn insufficient_storage_details() -> [Option<Value>; 3] {
    [
        Some(json!([{ "type": "storage", "actions": ["read"] }])),
        Some(json!([{ "type": "storage", "actions": ["write"] }])),
        None,
    ]
}

#[tokio::test]
async fn ws_bidirectional_admission_requires_both_storage_actions() {
    let fixture = Fixture::new().await;
    for details in insufficient_storage_details() {
        *fixture
            .authorization_details
            .lock()
            .expect("authorization details lock") = details;
        let (_, response) = fixture.request_attach().await;
        assert_eq!(response, SyncMessage::Abort(AbortReason::Unauthorized));
        let (_, response) = fixture.first_upload().await;
        assert_eq!(response, SyncMessage::Abort(AbortReason::Unauthorized));
    }
}

#[tokio::test]
async fn ws_bidirectional_rechecks_require_both_storage_actions() {
    let fixture = Fixture::with_storage(true).await;
    fixture
        .databases
        .open_selected(&fixture.namespace, fixture.identity.store_id)
        .expect("open Resource")
        .expect("existing Resource");
    let idp = fixture.state.idp_client.as_ref().expect("IdP client");
    let resources = local_resources(Some(fixture.databases.clone()), None);
    let expected = super::authorize_session(
        &resources,
        idp,
        "user-token",
        &fixture.identity,
        AttachDirection::Bidirectional,
        true,
    )
    .await
    .expect("bidirectional capability");
    let authorization = super::SessionAuthorization {
        resources: &resources,
        idp,
        token: "user-token",
        identity: &fixture.identity,
        expected: &expected,
        selected_owner: None,
        renew: false,
    };
    let baseline = fixture
        .authorization_details
        .lock()
        .expect("authorization details lock")
        .clone();
    authorization
        .check()
        .await
        .expect("initial publish authorization");
    for details in insufficient_storage_details() {
        *fixture
            .authorization_details
            .lock()
            .expect("authorization details lock") = baseline.clone();
        let mut socket = fixture.attach().await;
        *fixture
            .authorization_details
            .lock()
            .expect("authorization details lock") = details;
        send(
            &mut socket,
            SyncMessage::OwnerMessage {
                protocol_id: ProtocolId::OfdbSql,
                payload: vec![0],
            },
        )
        .await;
        assert_eq!(
            receive(&mut socket).await,
            SyncMessage::Abort(AbortReason::Unauthorized)
        );
        assert_eq!(
            authorization
                .check()
                .await
                .expect_err("publish requires both actions"),
            AbortReason::Unauthorized
        );
    }
}

#[tokio::test]
async fn ws_first_upload_publishes_user_history_using_storage_authorization() {
    let fixture = Fixture::with_storage(true).await;
    let source = ofdb_sql::Database::in_memory();
    sql(&source, "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); INSERT INTO documents (value) VALUES ('local')").await;
    let before = source.history_manifest().await.expect("source history");
    let target = fixture
        .databases
        .open_selected(&fixture.namespace, fixture.identity.store_id)
        .expect("open target")
        .expect("selected target");
    let (socket, response) = fixture.first_upload().await;
    assert!(matches!(response, SyncMessage::AttachResponse(response) if response.accepted));
    assert!(matches!(
        receive(&mut stage_upload(&source, socket).await).await,
        SyncMessage::FirstUploadPublished(Some(_))
    ));
    assert_eq!(
        target.history_manifest().await.expect("published history"),
        before
    );
}

#[tokio::test]
#[allow(
    clippy::significant_drop_tightening,
    reason = "writer is intentionally held while the exchange is staged"
)]
async fn ws_first_upload_rechecks_token_expiration_before_publish() {
    let fixture = Fixture::new().await;
    let source = ofdb_sql::Database::in_memory();
    sql(&source, "CREATE TABLE documents (id UUID PRIMARY KEY, value TEXT); INSERT INTO documents (value) VALUES ('local')").await;
    let before = source.history_manifest().await.expect("source history");
    let target = fixture
        .databases
        .open_selected(&fixture.namespace, fixture.identity.store_id)
        .expect("open target")
        .expect("selected target");
    let (socket, response) = fixture.first_upload().await;
    assert!(matches!(response, SyncMessage::AttachResponse(response) if response.accepted));

    let client = target.client();
    let writer = client
        .transaction()
        .await
        .expect("hold empty destination writer");
    let mut socket = stage_upload(&source, socket).await;
    fixture.expires_at.store(0, Ordering::Relaxed);
    writer
        .rollback()
        .await
        .expect("release unchanged destination");

    assert_eq!(
        receive(&mut socket).await,
        SyncMessage::Abort(AbortReason::Unauthorized)
    );
    assert_eq!(
        target
            .history_manifest()
            .await
            .expect("destination history"),
        SyncManifest::default()
    );
    assert_eq!(
        source.history_manifest().await.expect("source history"),
        before
    );
}

#[tokio::test]
async fn ws_sql_exchanges_a_manifest_larger_than_one_frame() {
    let fixture = Fixture::new().await;
    let source = ofdb_sql::Database::open(fixture.directory.0.join("source.redb")).expect("source");
    let target = fixture
        .databases
        .open_selected(&fixture.namespace, fixture.identity.store_id)
        .expect("target")
        .expect("selected");
    let table = format!("items_{}", "x".repeat(ofdb_sql::MAX_TABLE_NAME_BYTES - 6));
    sql(
        &source,
        &format!("CREATE TABLE {table} (n INTEGER PRIMARY KEY)"),
    )
    .await;
    for start in (0..4500).step_by(100) {
        let values = (start..start + 100)
            .map(|n| format!("({n})"))
            .collect::<Vec<_>>()
            .join(",");
        sql(&source, &format!("INSERT INTO {table} VALUES {values}")).await;
    }
    sql(&source, &format!("DELETE FROM {table} WHERE n < 10")).await;
    let manifest = source.history_manifest().await.expect("source manifest");
    assert!(manifest.entries.len() * table.len() > MAX_FRAME_PAYLOAD as usize);

    let before = target
        .history_revision()
        .await
        .expect("initial target revision");
    let mut interrupted = ClientTransport(fixture.attach().await);
    let hello = SqlSyncMessage::Hello(ofdb_sql::history::SyncHello {
        protocol_version: ofdb_sql::history::PROTOCOL_VERSION,
        max_frame_bytes: u32::try_from(ofdb_sql::history::DEFAULT_MAX_FRAME_BYTES)
            .expect("fits u32"),
        selection_mode: ofdb_sql::history::SelectionMode::All,
        resumable: false,
        pull_side: PullSide::Exchange,
        cursor: None,
        catalog_digest: ofdb_sql::history::StateDigest::from_metadata(&[]),
    });
    interrupted
        .send(postcard::to_allocvec(&hello).expect("encode Hello"))
        .await
        .expect("send Hello");
    interrupted.receive().await.expect("receive Hello");
    let dict = SqlSyncMessage::TableDictionary(vec![ofdb_sql::history::TableDictionaryEntry {
        id: 0,
        name: table.clone(),
    }]);
    interrupted
        .send(postcard::to_allocvec(&dict).expect("encode table dictionary"))
        .await
        .expect("send table dictionary");
    let ofdb_sql::history::SyncKey::Row { row: first_row, .. } = manifest.entries[0].0;
    let partial = SqlSyncMessage::TableRangeDigests {
        level: 0,
        entries: vec![ofdb_sql::history::TableRangeDigest {
            table_id: 0,
            start: first_row,
            end: first_row,
            count: 1,
            digest: manifest.entries[0].1,
        }],
    };
    interrupted
        .send(postcard::to_allocvec(&partial).expect("encode partial range digests"))
        .await
        .expect("send partial range digests");
    interrupted
        .0
        .close(None)
        .await
        .expect("disconnect during manifest");
    assert_eq!(
        target.history_revision().await.expect("target revision"),
        before
    );

    let config = SessionConfig::default();
    let mut transport = ClientTransport(fixture.attach().await);
    source
        .history_session()
        .exchange(&mut transport, &config, SyncRole::Initiator, || async {
            Ok(())
        })
        .await
        .expect("exchange large manifest over Storage WebSocket");

    assert_eq!(
        target.history_manifest().await.expect("target manifest"),
        manifest
    );
    let mut transport = ClientTransport(fixture.attach().await);
    let unchanged = source
        .history_session()
        .exchange(&mut transport, &config, SyncRole::Initiator, || async {
            Ok(())
        })
        .await
        .expect("reconnect with equal history");
    assert_eq!((unchanged.sent_units, unchanged.received_units), (0, 0));
}

#[tokio::test]
async fn ws_rejects_hello_without_sql_in_supported_protocols() {
    let fixture = Fixture::new().await;
    let (mut socket, _) = connect_async(&fixture.url)
        .await
        .expect("actual WS upgrade");
    send(
        &mut socket,
        SyncMessage::Hello(Hello {
            protocol_version: super::SYNC_PROTOCOL_VERSION,
            manifest: Vec::new(),
            store_identity: fixture.identity.clone(),
            supported_protocols: vec![ProtocolId::Other("unknown".into())],
        }),
    )
    .await;
    assert_eq!(
        receive(&mut socket).await,
        SyncMessage::Abort(AbortReason::UnsupportedProtocol)
    );
}

#[tokio::test]
async fn ws_rejects_another_protocol_version_explicitly() {
    let fixture = Fixture::new().await;
    let (mut socket, _) = connect_async(&fixture.url)
        .await
        .expect("actual WS upgrade");
    send(
        &mut socket,
        SyncMessage::Hello(Hello {
            protocol_version: super::SYNC_PROTOCOL_VERSION + 1,
            manifest: Vec::new(),
            store_identity: fixture.identity.clone(),
            supported_protocols: vec![ProtocolId::OfdbSql],
        }),
    )
    .await;
    assert_eq!(
        receive(&mut socket).await,
        SyncMessage::Abort(AbortReason::UnsupportedProtocol)
    );
}
