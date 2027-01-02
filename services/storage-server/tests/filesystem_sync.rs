#![cfg(feature = "network")]

use std::{
    env, fs,
    mem::replace,
    path::PathBuf,
    sync::{
        Arc, Mutex as StdMutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use file_system::{
    Error, FileResponse, FileSystem, FileSystemId, OperationControl, OrderedFrames, Residency,
};
use futures::{SinkExt as _, StreamExt as _};
use iroh::{EndpointId, SecretKey};
use of_model::{
    contract::{
        authorization_details::{
            AuthorizationDetail, StorageAuthorizationAction, StorageAuthorizationDetail,
        },
        principal_type::PrincipalType,
        standard_claims::StandardClaims,
        token_type::TokenType,
        token_use::TokenUse,
    },
    id::Id,
    idp::contract::introspection_response::IntrospectionResponse,
};
use ofdb_kv::history::{Message as KvMessage, decode_frame, encode_frame};
use ofdb_kv::{SyncConfig, SyncRole};
use serde_json::Value;
use storage_server::{IdpClient, IdpIntrospectionError, RouterState, resource_router};
use storage_service::{StorageNamespace, scoped_file_system::ScopedFileSystemRuntime};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::Mutex,
    task::JoinHandle,
    time::{advance, pause, resume, sleep, timeout},
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Error as WebSocketError, Message, protocol::frame::coding::CloseCode},
};
use tower::ServiceExt;
use uuid::Uuid;

fn receipt_uuid(receipt: &[u8]) -> Uuid {
    Uuid::try_parse_ascii(receipt).expect("Storage returns a checkpoint")
}

struct Owner(Id);

impl StorageNamespace for Owner {
    fn user_sub(&self) -> &'static str {
        "owner"
    }

    fn application_id(&self) -> Id {
        self.0
    }
}

struct Fixture {
    router: Router,
    root: PathBuf,
    endpoint: EndpointId,
    owner_allowed: Arc<AtomicBool>,
    idp_online: Arc<AtomicBool>,
    file_systems: Arc<ScopedFileSystemRuntime<EndpointId>>,
    application: Id,
}

impl Fixture {
    #[allow(clippy::too_many_lines, reason = "one complete fixture")]
    fn new() -> Self {
        let root = env::temp_dir().join(format!("storage-filesystem-sync-{}", Id::now_v7()));
        let replicas = root.join("replicas");
        fs::create_dir_all(&replicas).expect("Replica root");
        let endpoint = SecretKey::generate().public();
        let file_systems: ScopedFileSystemRuntime<EndpointId> =
            ScopedFileSystemRuntime::new(root.join("storage"), &replicas, endpoint)
                .expect("filesystem runtime");
        let application = Id::now_v7();
        let other_application = Id::now_v7();
        let owner_allowed = Arc::new(AtomicBool::new(true));
        let idp_online = Arc::new(AtomicBool::new(true));
        let idp = IdpClient::local({
            let owner_allowed = Arc::clone(&owner_allowed);
            let idp_online = Arc::clone(&idp_online);
            move |token| {
                let allowed = owner_allowed.load(Ordering::SeqCst);
                let online = idp_online.load(Ordering::SeqCst);
                async move {
                    if !online {
                        return Err(IdpIntrospectionError::ServiceUnavailable);
                    }
                    let (subject, application, actions) = match token.as_str() {
                        "owner" if !allowed => return Err(IdpIntrospectionError::InvalidToken),
                        "owner" | "wrong-audience" | "wrong-resource" => (
                            "owner",
                            application,
                            vec![
                                StorageAuthorizationAction::Read,
                                StorageAuthorizationAction::Write,
                            ],
                        ),
                        "read-only" => {
                            ("owner", application, vec![StorageAuthorizationAction::Read])
                        }
                        "write-only" => (
                            "owner",
                            application,
                            vec![StorageAuthorizationAction::Write],
                        ),
                        "other-user" => (
                            "other",
                            application,
                            vec![
                                StorageAuthorizationAction::Read,
                                StorageAuthorizationAction::Write,
                            ],
                        ),
                        "other-app" => (
                            "owner",
                            other_application,
                            vec![
                                StorageAuthorizationAction::Read,
                                StorageAuthorizationAction::Write,
                            ],
                        ),
                        _ => return Err(IdpIntrospectionError::InvalidToken),
                    };
                    Ok(IntrospectionResponse {
                        claims: StandardClaims {
                            r#type: TokenType::Bearer,
                            r#use: TokenUse::Access,
                            exp: i64::MAX,
                            iat: 0,
                            nbf: 0,
                            iss: "https://idp.example".into(),
                            aud: if matches!(token.as_str(), "wrong-audience" | "wrong-resource") {
                                "storage:databases"
                            } else {
                                "storage:filesystems"
                            }
                            .into(),
                            client_id: "browser".into(),
                            sub: subject.into(),
                            principal_type: PrincipalType::User,
                            resource: Some(
                                if token == "wrong-resource" {
                                    "storage:databases"
                                } else {
                                    "storage:filesystems"
                                }
                                .into(),
                            ),
                            authorization_details: Some(vec![AuthorizationDetail::Storage(
                                StorageAuthorizationDetail { actions },
                            )]),
                            scope: vec![],
                        },
                        application_id: application.to_string(),
                    })
                }
            }
        });
        let state =
            RouterState::new("https://storage.example", endpoint.to_string()).with_idp_client(idp);
        let file_systems = Arc::new(file_systems);
        let router = resource_router(state, None, Some(Arc::clone(&file_systems)));
        Self {
            router,
            root,
            endpoint,
            owner_allowed,
            idp_online,
            file_systems,
            application,
        }
    }

    async fn native_replica(&self, id: &str) -> Arc<FileSystem<EndpointId>> {
        self.file_systems
            .open_resource(
                &Owner(self.application),
                FileSystemId::parse(id).expect("resource ID"),
            )
            .await
            .expect("open native Replica")
    }

    async fn ensure_pictures(&self) -> String {
        let (status, resource) = self
            .json(
                "PUT",
                "/storage/filesystems/by-name",
                r#"{"name":"Pictures"}"#,
            )
            .await;
        assert_eq!(status, StatusCode::OK);
        resource["id"].as_str().expect("filesystem ID").to_owned()
    }

    async fn websocket_server(&self) -> (String, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("test server listener");
        let base = format!(
            "ws://{}",
            listener.local_addr().expect("test server address")
        );
        let router = self.router.clone();
        let server =
            tokio::spawn(async move { axum::serve(listener, router).await.expect("test server") });
        (base, server)
    }

    async fn json(&self, method: &str, path: &str, body: &'static str) -> (StatusCode, Value) {
        let response = self
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .header("authorization", "Bearer owner")
                    .header("content-type", "application/json")
                    .body(Body::from(body))
                    .expect("request"),
            )
            .await
            .expect("response");
        let status = response.status();
        let body = to_bytes(response.into_body(), 4096)
            .await
            .expect("response body");
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[tokio::test]
async fn concurrent_exact_name_ensures_return_the_same_resource() {
    let fixture = Fixture::new();
    let path = "/storage/filesystems/by-name";
    let name = r#"{"name":"Pictures"}"#;
    let (first, second) = tokio::join!(
        fixture.json("PUT", path, name),
        fixture.json("PUT", path, name)
    );
    assert_eq!(first.0, StatusCode::OK);
    assert_eq!(second, first);
    assert_eq!(first.1["name"], "Pictures");
    assert!(first.1["id"].is_string());

    let other_case = fixture.json("PUT", path, r#"{"name":"pictures"}"#).await;
    assert_eq!(other_case.0, StatusCode::OK);
    assert_ne!(other_case.1["id"], first.1["id"]);

    assert_eq!(
        fixture.json("POST", "/storage/filesystems", name).await.0,
        StatusCode::CREATED
    );
    assert_eq!(
        fixture.json("PUT", path, name).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        fixture.json("PUT", path, "{}").await.0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn websocket_requires_mode_actions_and_the_exact_user_application_namespace() {
    let fixture = Fixture::new();
    let id = fixture.ensure_pictures().await;
    let (base, server) = fixture.websocket_server().await;
    for (token, mode, expected) in [
        ("invalid", "metadata", StatusCode::UNAUTHORIZED),
        ("wrong-audience", "metadata", StatusCode::UNAUTHORIZED),
        ("wrong-resource", "metadata", StatusCode::UNAUTHORIZED),
        ("read-only", "metadata", StatusCode::FORBIDDEN),
        ("write-only", "metadata", StatusCode::FORBIDDEN),
        ("read-only", "upload&path=photo", StatusCode::FORBIDDEN),
        ("write-only", "upload&path=photo", StatusCode::FORBIDDEN),
        ("write-only", "download&path=photo", StatusCode::FORBIDDEN),
        ("other-user", "metadata", StatusCode::NOT_FOUND),
        ("other-app", "metadata", StatusCode::NOT_FOUND),
    ] {
        let url = format!("{base}/storage/filesystems/{id}/sync?access_token={token}&mode={mode}");
        let Err(WebSocketError::Http(response)) = connect_async(url).await else {
            panic!("unexpected WebSocket handshake result for {token} in {mode}");
        };
        assert_eq!(response.status(), expected, "{token} in {mode}");
    }
    server.abort();
}

#[derive(Clone)]
struct ClientFrames(Arc<Mutex<WebSocketStream<MaybeTlsStream<TcpStream>>>>);

impl ClientFrames {
    async fn connect(url: &str) -> Self {
        let (socket, _) = timeout(Duration::from_secs(5), connect_async(url))
            .await
            .expect("upgrade deadline")
            .expect("upgrade accepted");
        Self(Arc::new(Mutex::new(socket)))
    }

    async fn next_message(&self) -> Option<Result<Message, WebSocketError>> {
        self.0.lock().await.next().await
    }
}

impl OrderedFrames for ClientFrames {
    async fn send(&self, frame: Vec<u8>) -> Result<(), Error> {
        self.0
            .lock()
            .await
            .send(Message::Binary(frame.into()))
            .await
            .map_err(|_error| Error::Offline)
    }

    async fn receive(&self, max_bytes: usize) -> Result<Vec<u8>, Error> {
        match timeout(Duration::from_secs(5), self.next_message())
            .await
            .expect("frame deadline")
        {
            Some(Ok(Message::Binary(bytes))) if bytes.len() <= max_bytes => Ok(bytes.to_vec()),
            Some(Ok(Message::Binary(_))) => Err(Error::SyncFrameTooLarge),
            _ => Err(Error::Offline),
        }
    }

    fn check(&self) -> Result<(), Error> {
        Ok(())
    }
}

#[derive(Clone)]
struct CorruptUpload(ClientFrames);

impl OrderedFrames for CorruptUpload {
    async fn send(&self, frame: Vec<u8>) -> Result<(), Error> {
        let frame = if let Ok((FileResponse::<String>::ReadChunk(bytes), [])) =
            postcard::take_from_bytes(&frame)
            && !bytes.is_empty()
        {
            let mut bytes = bytes.to_vec();
            bytes[0] ^= 1;
            postcard::to_allocvec(&FileResponse::<String>::ReadChunk(bytes.into()))
                .expect("encode corrupted chunk")
        } else {
            frame
        };
        self.0.send(frame).await
    }

    async fn receive(&self, max_bytes: usize) -> Result<Vec<u8>, Error> {
        self.0.receive(max_bytes).await
    }

    fn check(&self) -> Result<(), Error> {
        self.0.check()
    }
}

fn allow_all() -> OperationControl<String> {
    OperationControl::new(|_, _| Box::pin(async { true }))
}

async fn full_replica(root: PathBuf) -> FileSystem<String> {
    let fs = FileSystem::open(root, SecretKey::generate().public().to_string())
        .await
        .expect("open Replica");
    fs.set_residency("", Residency::Full)
        .await
        .expect("Full Replica");
    fs
}

async fn exchange_metadata(fs: &FileSystem<String>, url: &str, peer: &str) {
    let frames = ClientFrames::connect(&format!("{url}&mode=metadata")).await;
    Box::pin(fs.exchange_metadata(
        peer.to_owned(),
        frames.clone(),
        allow_all(),
        ofdb_kv::SyncRole::Initiator,
        ofdb_kv::SyncConfig::default(),
        None,
    ))
    .await
    .expect("metadata exchange");
    let receipt = frames.receive(36).await.expect("metadata receipt");
    receipt_uuid(&receipt);
}

#[derive(Clone)]
struct MetadataTrace {
    frames: ClientFrames,
    received: Arc<StdMutex<Vec<KvMessage>>>,
}

impl OrderedFrames for MetadataTrace {
    async fn send(&self, frame: Vec<u8>) -> Result<(), Error> {
        self.frames.send(frame).await
    }

    async fn receive(&self, max_bytes: usize) -> Result<Vec<u8>, Error> {
        let frame = self.frames.receive(max_bytes).await?;
        if let Ok(message) = decode_frame::<Error>(&frame, SyncConfig::default()) {
            self.received
                .lock()
                .expect("metadata trace lock")
                .push(message);
        }
        Ok(frame)
    }

    fn check(&self) -> Result<(), Error> {
        self.frames.check()
    }
}

#[tokio::test]
async fn filesystem_metadata_checkpoint_reconciles_only_pending_keys() {
    let fixture = Fixture::new();
    let id = fixture.ensure_pictures().await;
    let (base, server) = fixture.websocket_server().await;
    let url = format!("{base}/storage/filesystems/{id}/sync?access_token=owner&mode=metadata");
    let source = full_replica(fixture.root.join("source")).await;
    let native = fixture.native_replica(&id).await;
    for index in 0..32 {
        source
            .client()
            .write(&format!("pictures/{index}"), b"original")
            .await
            .expect("seed file");
    }
    let mut changes = source.content_changes().await.expect("open checkpoint");
    let mut checkpoint = String::new();
    let mut consumed = String::new();
    for round in 0..5 {
        if round == 3 {
            native
                .client()
                .write("pictures/0", b"remote edit")
                .await
                .expect("edit remote file");
        }
        let token = if round == 4 { &consumed } else { &checkpoint };
        let frames = ClientFrames::connect(&format!("{url}{token}")).await;
        let trace = MetadataTrace {
            frames: frames.clone(),
            received: Arc::default(),
        };
        Box::pin(source.exchange_metadata(
            fixture.endpoint.to_string(),
            trace.clone(),
            allow_all(),
            SyncRole::Initiator,
            SyncConfig::default(),
            Some(&mut changes),
        ))
        .await
        .expect("metadata exchange");
        let receipt = frames.receive(36).await.expect("metadata receipt");
        let next = receipt_uuid(&receipt);
        consumed = replace(&mut checkpoint, format!("&checkpoint={next}"));
        let received = trace.received.lock().expect("metadata trace lock");
        assert!(matches!(
            received.first(),
            Some(KvMessage::Selection { all, .. }) if *all == (round == 0 || round == 4)
        ));
        if round == 2 || round == 3 {
            let keys: Vec<_> = received
                .iter()
                .flat_map(|message| match message {
                    KvMessage::Keys { keys, .. } => keys.as_slice(),
                    _ => &[],
                })
                .map(String::as_str)
                .collect();
            let expected: &[&str] = if round == 2 { &[] } else { &["pictures/0"] };
            assert_eq!(keys, expected);
        }
        drop(received);
    }
    assert_eq!(
        source
            .client()
            .entry("pictures/0")
            .await
            .expect("merged file")
            .meta
            .revision,
        native
            .client()
            .entry("pictures/0")
            .await
            .expect("remote file")
            .meta
            .revision,
    );
    server.abort();
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "upload and restore verify one revision across a Residency change"
)]
async fn filesystem_sync_publishes_upload_and_restores_to_a_clean_replica() {
    let fixture = Fixture::new();
    let id = fixture.ensure_pictures().await;
    let (base, server) = fixture.websocket_server().await;
    let url = format!("{base}/storage/filesystems/{id}/sync?access_token=owner");
    let peer = fixture.endpoint.to_string();
    let source = full_replica(fixture.root.join("source")).await;
    let path = "pictures/photo.bin";
    let bytes = b"Offline picture contents".repeat(4096);
    let written = source
        .client()
        .write(path, &bytes)
        .await
        .expect("source write");
    let native = fixture.native_replica(&id).await;
    native
        .set_residency("", Residency::Passthrough)
        .await
        .expect("demote before metadata and upload");
    exchange_metadata(&source, &url, &peer).await;
    let entry = native.client().entry(path).await.expect("native metadata");
    assert_eq!(entry.meta.revision, written.meta.revision);
    assert_eq!(
        native
            .client()
            .list("pictures")
            .await
            .expect("native listing"),
        [entry]
    );

    let upload_url = format!("{url}&mode=upload&path={path}");
    let corrupt = ClientFrames::connect(&upload_url).await;
    source
        .serve_file(
            path,
            peer.clone(),
            CorruptUpload(corrupt.clone()),
            allow_all(),
        )
        .await
        .expect("serve substituted bytes");
    assert!(matches!(
        timeout(Duration::from_secs(5), corrupt.next_message()).await.expect("close deadline"),
        Some(Ok(Message::Close(Some(frame))))
            if frame.code == CloseCode::Invalid && frame.reason == "content digest mismatch"
    ));
    assert!(matches!(
        native.client().read(path).await,
        Err(Error::ContentUnavailable)
    ));

    let upload = ClientFrames::connect(&upload_url).await;
    source
        .serve_file(path, peer.clone(), upload.clone(), allow_all())
        .await
        .expect("serve source revision");
    assert_eq!(
        upload
            .receive(1)
            .await
            .expect("server upload acknowledgement"),
        [0]
    );
    assert_eq!(
        native
            .client()
            .read(path)
            .await
            .expect("native uploaded content"),
        bytes
    );
    assert_eq!(
        native
            .residency(path)
            .expect("upload does not change Residency"),
        Residency::Passthrough
    );
    assert!(matches!(
        native.client().write(path, b"blocked").await,
        Err(Error::PassthroughWrite)
    ));
    drop(source);

    let duplicate = ClientFrames::connect(&upload_url).await;
    assert_eq!(
        duplicate
            .receive(1)
            .await
            .expect("duplicate upload needs no file request"),
        [0]
    );

    let clean = full_replica(fixture.root.join("clean")).await;
    exchange_metadata(&clean, &url, &peer).await;
    assert!(
        !clean
            .client()
            .has_content(path)
            .await
            .expect("metadata alone is not a backup")
    );

    let denied_download = ClientFrames::connect(&format!("{url}&mode=download&path={path}")).await;
    assert!(
        clean
            .fetch_file(path, peer.clone(), denied_download, allow_all())
            .await
            .is_err()
    );
    assert!(
        !clean
            .client()
            .has_content(path)
            .await
            .expect("no denied bytes published")
    );
    native
        .set_residency("", Residency::Full)
        .await
        .expect("promote with explicitly uploaded content");

    let download = ClientFrames::connect(&format!(
        "{base}/storage/filesystems/{id}/sync?access_token=read-only&mode=download&path={path}"
    ))
    .await;
    clean
        .fetch_file(path, peer, download.clone(), allow_all())
        .await
        .expect("publish downloaded revision");
    assert_eq!(
        clean.client().read(path).await.expect("restored file"),
        bytes
    );
    assert!(
        timeout(Duration::from_millis(50), download.next_message())
            .await
            .is_err(),
        "server must wait for the client publish acknowledgement"
    );
    download
        .send(vec![0])
        .await
        .expect("client publish acknowledgement");
    assert!(matches!(
        timeout(Duration::from_secs(5), download.next_message()).await.expect("close deadline"),
        Some(Ok(Message::Close(Some(frame)))) if frame.code == CloseCode::Normal
    ));
    server.abort();
}

#[tokio::test]
async fn websocket_metadata_deadline_closes_a_stalled_exchange() {
    let fixture = Fixture::new();
    let id = fixture.ensure_pictures().await;
    let (base, server) = fixture.websocket_server().await;
    let client = ClientFrames::connect(&format!(
        "{base}/storage/filesystems/{id}/sync?access_token=owner&mode=metadata"
    ))
    .await;
    let config = ofdb_kv::SyncConfig::default();
    let hello = encode_frame(
        &KvMessage::Selection {
            all: true,
            limits: config,
        },
        config,
    )
    .expect("encode selection");
    client.send(hello.clone()).await.expect("send hello");
    assert_eq!(
        client.receive(hello.len()).await.expect("server hello"),
        hello
    );

    pause();
    advance(Duration::from_secs(121)).await;
    resume();

    assert!(matches!(
        timeout(Duration::from_secs(5), client.next_message())
            .await
            .expect("deadline closes socket"),
        None | Some(Err(_))
    ));
    server.abort();
}

#[tokio::test]
async fn websocket_reports_malformed_and_oversized_metadata_frames() {
    let fixture = Fixture::new();
    let id = fixture.ensure_pictures().await;
    let (base, server) = fixture.websocket_server().await;
    let url = format!("{base}/storage/filesystems/{id}/sync?access_token=owner&mode=metadata");
    for (frame, expected) in [
        (
            Message::Text("not a binary frame".into()),
            CloseCode::Protocol,
        ),
        (
            Message::Binary(vec![0; file_system::MAX_FILESYSTEM_SYNC_FRAME_SIZE + 1].into()),
            CloseCode::Size,
        ),
    ] {
        let client = ClientFrames::connect(&url).await;
        client.0.lock().await.send(frame).await.expect("send frame");
        let message = timeout(Duration::from_secs(5), client.next_message())
            .await
            .expect("close deadline");
        assert!(
            matches!(message, Some(Ok(Message::Close(Some(ref frame)))) if frame.code == expected),
            "expected {expected:?}, got {message:?}"
        );
    }
    server.abort();
}

/// Loses access after the first frame and returns how Storage ends the socket.
async fn close_after_first_frame(lose_access: impl Fn(&Fixture)) -> Option<Message> {
    let fixture = Fixture::new();
    let id = fixture.ensure_pictures().await;
    let (base, server) = fixture.websocket_server().await;
    let client = ClientFrames::connect(&format!(
        "{base}/storage/filesystems/{id}/sync?access_token=owner&mode=metadata"
    ))
    .await;
    let config = ofdb_kv::SyncConfig::default();
    let hello = encode_frame(
        &KvMessage::Selection {
            all: true,
            limits: config,
        },
        config,
    )
    .expect("encode selection");
    client.send(hello.clone()).await.expect("send hello");
    assert_eq!(
        client.receive(hello.len()).await.expect("server hello"),
        hello
    );
    lose_access(&fixture);
    client
        .send(
            encode_frame(
                &KvMessage::Manifest {
                    entries: Vec::new(),
                    more: false,
                },
                config,
            )
            .expect("encode manifest"),
        )
        .await
        .expect("send after the change");
    let message = timeout(Duration::from_secs(5), client.next_message())
        .await
        .expect("close deadline");
    server.abort();
    message.and_then(Result::ok)
}

#[tokio::test]
async fn websocket_closes_as_denied_only_after_a_rejection() {
    let rejected =
        close_after_first_frame(|fixture| fixture.owner_allowed.store(false, Ordering::SeqCst))
            .await;
    assert!(
        matches!(rejected, Some(Message::Close(Some(ref frame))) if frame.code == CloseCode::Policy),
        "expected policy close, got: {rejected:?}"
    );
    // The browser retries a socket that closes without a code.
    let unreachable =
        close_after_first_frame(|fixture| fixture.idp_online.store(false, Ordering::SeqCst)).await;
    assert!(
        matches!(unreachable, None | Some(Message::Close(None))),
        "an IdP outage is not a denial: {unreachable:?}"
    );
}

#[tokio::test]
async fn storage_rejects_metadata_with_invalid_provider_identity() {
    let fixture = Fixture::new();
    let id = fixture.ensure_pictures().await;
    let native = fixture.native_replica(&id).await;
    let (base, server) = fixture.websocket_server().await;
    let url = format!("{base}/storage/filesystems/{id}/sync?access_token=owner&mode=metadata");
    for (index, invalid) in ["local", "11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo="]
        .into_iter()
        .enumerate()
    {
        let source = FileSystem::open(
            fixture.root.join(format!("invalid-{index}")),
            invalid.to_owned(),
        )
        .await
        .expect("source");
        source
            .set_residency("", Residency::Full)
            .await
            .expect("full");
        source
            .client()
            .write("bad", b"bad provider")
            .await
            .expect("author invalid fixture");
        let frames = ClientFrames::connect(&url).await;
        let result = timeout(
            Duration::from_secs(10),
            Box::pin(source.exchange_metadata(
                fixture.endpoint.to_string(),
                frames,
                allow_all(),
                SyncRole::Initiator,
                SyncConfig::default(),
                None,
            )),
        )
        .await
        .expect("server rejects promptly");
        assert!(result.is_err());
        assert!(matches!(
            native.client().entry("bad").await,
            Err(Error::NotFound)
        ));
    }
    server.abort();
}

/// Loses the connection, without a close handshake, after the frames in `left`.
#[derive(Clone)]
struct LostConnection {
    frames: ClientFrames,
    left: Arc<StdMutex<usize>>,
    after_range: bool,
}

impl OrderedFrames for LostConnection {
    async fn send(&self, frame: Vec<u8>) -> Result<(), Error> {
        self.frames.send(frame).await
    }

    async fn receive(&self, max_bytes: usize) -> Result<Vec<u8>, Error> {
        if *self.left.lock().expect("frame budget") == 0 {
            return Err(Error::Offline);
        }
        let frame = self.frames.receive(max_bytes).await?;
        let range_done = matches!(
            decode_frame::<Error>(&frame, SyncConfig::default()),
            Ok(KvMessage::RangeReceipt(_))
        );
        if !self.after_range || range_done {
            let mut left = self.left.lock().expect("frame budget");
            *left -= 1;
        }
        Ok(frame)
    }

    fn check(&self) -> Result<(), Error> {
        Ok(())
    }
}

#[tokio::test]
async fn websocket_keeps_checkpoint_progress_across_lost_connections() {
    let fixture = Fixture::new();
    let id = fixture.ensure_pictures().await;
    let (base, server) = fixture.websocket_server().await;
    let url = format!("{base}/storage/filesystems/{id}/sync?access_token=owner&mode=metadata");
    let source = full_replica(fixture.root.join("source")).await;
    let mut changes = source.content_changes().await.expect("open checkpoint");
    let peer = fixture.endpoint.to_string();
    macro_rules! exchange {
        ($url:expr, $frames:expr) => {
            Box::pin(source.exchange_metadata(
                peer.clone(),
                $frames,
                allow_all(),
                SyncRole::Initiator,
                SyncConfig::default(),
                Some(&mut changes),
            ))
            .await
        };
    }
    let first = ClientFrames::connect(&url).await;
    exchange!(url, first.clone()).expect("first exchange");
    let token = receipt_uuid(&first.receive(36).await.expect("metadata receipt"));
    drop(first);
    let url = format!("{url}&checkpoint={token}");
    // More entries than one 256-entry inventory page, so a broad exchange has ranges.
    for index in 0..300 {
        source
            .client()
            .create_dir(&format!("offline-{index:03}"))
            .await
            .expect("offline entry");
    }
    // The first loss leaves a selected exchange. The second follows a completed range.
    for (left, after_range) in [(1, false), (1, true)] {
        let lost = LostConnection {
            frames: ClientFrames::connect(&url).await,
            left: Arc::new(StdMutex::new(left)),
            after_range,
        };
        exchange!(url, lost).expect_err("connection lost");
        sleep(Duration::from_millis(500)).await;
    }
    let trace = MetadataTrace {
        frames: ClientFrames::connect(&url).await,
        received: Arc::default(),
    };
    exchange!(url, trace.clone()).expect("resumed exchange");
    let resumed = trace
        .received
        .lock()
        .expect("metadata trace lock")
        .iter()
        .any(|message| matches!(message, KvMessage::Continue { point: Some(_), .. }));
    assert!(resumed, "Storage keeps its range progress");
    server.abort();
}
