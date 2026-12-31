#![cfg(feature = "sync")]
#![allow(
    clippy::cast_possible_truncation,
    reason = "length already bounded by MAX_FRAME_PAYLOAD (u32)"
)]
use std::{
    io,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::{
    Router,
    extract::{
        State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::StatusCode,
    response::Response,
    routing::get,
};
use data_node::sync_limits::SESSION_TIMEOUT;
use ofdb_sql::{
    Database, SessionConfig, SyncRole, SyncTransport,
    history::{DEFAULT_MAX_SESSION_BYTES, HistoryPublication, HistoryRevision, SyncError},
};
use serde::{Deserialize, Serialize};
use storage_service::{MemberRole, ResourceOwner, database_runtime::DatabaseRuntime};
use tokio::time::timeout;
use uuid::Uuid;

use crate::{
    idp_client::IdpClient,
    router::{
        resource_access::resolve_sql_sync_access,
        state::RouterState,
        storage_authorization::{StorageAuthorizationError, inspect_storage_token_read_only},
    },
};

pub const MAX_FRAME_PAYLOAD: u32 = 1024 * 1024;
pub const MAX_SESSION_BYTES: u64 = DEFAULT_MAX_SESSION_BYTES as u64;
pub const FRAMING_VERSION: u8 = 1;
pub const SYNC_PROTOCOL_VERSION: u16 = 3;
const PUBLISH_AUTH_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ProtocolId {
    OfdbSqlV10,
    Other(String),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct StoreIdentity {
    pub store_id: Uuid,
    pub replica_id: Uuid,
    pub creation_epoch: u64,
    pub schema_fingerprint: [u8; 32],
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AuthToken(pub Vec<u8>);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[repr(u8)]
pub enum AttachDirection {
    Push = 0,
    Pull = 1,
    Bidirectional = 2,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol_version: u16,
    pub manifest: Vec<u8>,
    pub store_identity: StoreIdentity,
    pub supported_protocols: Vec<ProtocolId>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AttachRequest {
    pub store_identity: StoreIdentity,
    pub auth_token: AuthToken,
    pub direction: AttachDirection,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AttachResponse {
    pub accepted: bool,
    pub backend_replica_id: Uuid,
    pub session_id: Uuid,
    pub granted_direction: AttachDirection,
    pub max_frame_bytes: u32,
    pub max_session_bytes: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum AbortReason {
    Unauthorized,
    BackendUnavailable,
    MalformedMessage,
    InternalError(String),
    DestinationHasHistory,
    DestinationChanged,
    PublicationAlreadyUsed,
    UnsupportedProtocol,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum SyncMessage {
    Hello(Hello),
    AttachRequest(AttachRequest),
    AttachResponse(AttachResponse),
    OwnerMessage {
        protocol_id: ProtocolId,
        payload: Vec<u8>,
    },
    Abort(AbortReason),
    Ping,
    Pong,
    FirstUpload(AttachRequest),
    /// Carries the post-publication change watermark when this publication alone advanced it.
    FirstUploadPublished(Option<String>),
    /// Carries the watermark of the initiator's last pull, so only later changes are compared.
    RevisionedPull(AttachRequest, Option<String>),
    /// Carries the change watermark that the snapshot covers.
    SnapshotRevision(HistoryRevision, Option<String>),
    ComparePublish(AttachRequest, HistoryPublication),
    ComparePublished(HistoryPublication, Option<String>),
    CheckPublication(AttachRequest, HistoryPublication),
    PublicationStatus(bool),
    ResolvePublication(AttachRequest, HistoryPublication),
    PublicationResolved(bool),
}

impl SyncMessage {
    pub fn encode(&self) -> Result<Vec<u8>, postcard::Error> {
        postcard::to_allocvec(self)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, postcard::Error> {
        let (message, remaining) = postcard::take_from_bytes(bytes)?;
        if !remaining.is_empty() {
            return Err(postcard::Error::DeserializeBadEncoding);
        }
        Ok(message)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Frame {
    pub version: u8,
    pub flags: u8,
    pub payload: Vec<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FrameError {
    FrameTooLarge { size: u32, max: u32 },
    InvalidVersion { version: u8 },
    InvalidFlags,
    CrcMismatch { expected: u32, actual: u32 },
    Truncated,
    TrailingBytes,
}

pub struct FrameCodec;

impl FrameCodec {
    pub fn encode(frame: &Frame) -> Result<Vec<u8>, FrameError> {
        if frame.version != FRAMING_VERSION {
            return Err(FrameError::InvalidVersion {
                version: frame.version,
            });
        }
        if frame.flags != 0 {
            return Err(FrameError::InvalidFlags);
        }
        let length = frame.payload.len();
        if length > MAX_FRAME_PAYLOAD as usize {
            return Err(FrameError::FrameTooLarge {
                size: length.min(u32::MAX as usize) as u32,
                max: MAX_FRAME_PAYLOAD,
            });
        }
        let mut bytes = Vec::with_capacity(length + 10);
        bytes.extend_from_slice(&[frame.version, frame.flags]);
        bytes.extend_from_slice(&(length as u32).to_le_bytes());
        bytes.extend_from_slice(&frame.payload);
        bytes.extend_from_slice(&crc32fast::hash(&frame.payload).to_le_bytes());
        Ok(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Result<Frame, FrameError> {
        if bytes.len() < 10 {
            return Err(FrameError::Truncated);
        }
        if bytes[0] != FRAMING_VERSION {
            return Err(FrameError::InvalidVersion { version: bytes[0] });
        }
        if bytes[1] != 0 {
            return Err(FrameError::InvalidFlags);
        }
        let length = u32::from_le_bytes(bytes[2..6].try_into().expect("four length bytes"));
        if length as usize > MAX_FRAME_PAYLOAD as usize {
            return Err(FrameError::FrameTooLarge {
                size: length,
                max: MAX_FRAME_PAYLOAD,
            });
        }
        let end = 6 + length as usize;
        if bytes.len() < end + 4 {
            return Err(FrameError::Truncated);
        }
        if bytes.len() != end + 4 {
            return Err(FrameError::TrailingBytes);
        }
        let expected = u32::from_le_bytes(bytes[end..].try_into().expect("four CRC bytes"));
        let actual = crc32fast::hash(&bytes[6..end]);
        if actual != expected {
            return Err(FrameError::CrcMismatch { expected, actual });
        }
        Ok(Frame {
            version: bytes[0],
            flags: bytes[1],
            payload: bytes[6..end].to_vec(),
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SyncAuth {
    pub subject: String,
    pub owner: ResourceOwner,
    pub store_id: Uuid,
    pub direction: AttachDirection,
    pub expires_at: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyncAuthError {
    Unauthorized,
    BackendUnavailable,
    UnsupportedDirection,
}

fn unix_time_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            duration.as_secs().min(i64::MAX as u64).cast_signed()
        })
}

async fn authorize_session(
    databases: &DatabaseRuntime,
    idp: &IdpClient,
    token: &str,
    identity: &StoreIdentity,
    direction: AttachDirection,
    renew_credentials: bool,
) -> Result<SyncAuth, SyncAuthError> {
    let authorization = inspect_storage_token_read_only(idp, token, renew_credentials)
        .await
        .map_err(|error| match error {
            StorageAuthorizationError::InvalidToken => SyncAuthError::Unauthorized,
            StorageAuthorizationError::ServiceUnavailable => SyncAuthError::BackendUnavailable,
        })?;
    if authorization.resource != "storage:sync"
        || (direction != AttachDirection::Push && !authorization.can_read)
        || (direction == AttachDirection::Bidirectional && !authorization.can_write)
    {
        return Err(SyncAuthError::Unauthorized);
    }
    let access = resolve_sql_sync_access(databases, &authorization, identity.store_id)
        .await
        .map_err(|status| match status {
            StatusCode::UNAUTHORIZED => SyncAuthError::Unauthorized,
            // Preserve the reply for a store that cannot be opened in the caller's namespace.
            _ => SyncAuthError::BackendUnavailable,
        })?;
    match direction {
        AttachDirection::Push if access.member_role != Some(MemberRole::ReadOnly) => {
            return Err(SyncAuthError::UnsupportedDirection);
        }
        AttachDirection::Push => return Err(SyncAuthError::Unauthorized),
        AttachDirection::Pull if !access.can_read => return Err(SyncAuthError::Unauthorized),
        AttachDirection::Bidirectional if !access.can_read || !access.can_write => {
            return Err(SyncAuthError::Unauthorized);
        }
        _ => {}
    }
    Ok(SyncAuth {
        subject: authorization.subject,
        owner: access.owner,
        store_id: identity.store_id,
        direction,
        expires_at: authorization.expires_at,
    })
}

pub type SelectedSqlOwner = Arc<dyn Fn(&ResourceOwner, Uuid) -> bool + Send + Sync>;

pub struct SyncState {
    pub router_state: RouterState,
    pub databases: Arc<DatabaseRuntime>,
    selected_owner: Option<SelectedSqlOwner>,
}

pub fn sync_router(state: RouterState, databases: Arc<DatabaseRuntime>) -> Router {
    sql_sync_router(state, databases, None)
}

pub fn sql_sync_router(
    state: RouterState,
    databases: Arc<DatabaseRuntime>,
    selected_owner: Option<SelectedSqlOwner>,
) -> Router {
    Router::new()
        .route("/storage/sync/ws", get(sync_ws_handler))
        .with_state(Arc::new(SyncState {
            router_state: state,
            databases,
            selected_owner,
        }))
}

async fn sync_ws_handler(ws: WebSocketUpgrade, State(state): State<Arc<SyncState>>) -> Response {
    ws.max_message_size(MAX_FRAME_PAYLOAD as usize + 10)
        .max_frame_size(MAX_FRAME_PAYLOAD as usize + 10)
        .on_upgrade(move |socket| handle_socket(socket, state))
}

struct SessionAuthorization<'a> {
    databases: &'a DatabaseRuntime,
    idp: &'a IdpClient,
    token: &'a str,
    identity: &'a StoreIdentity,
    expected: &'a SyncAuth,
    selected_owner: Option<&'a SelectedSqlOwner>,
}

impl SessionAuthorization<'_> {
    async fn check(&self) -> io::Result<()> {
        self.check_authority(self.expected.direction != AttachDirection::Pull)
            .await
    }

    async fn check_publish(&self) -> io::Result<()> {
        self.check_authority(false).await
    }

    async fn check_authority(&self, renew_credentials: bool) -> io::Result<()> {
        self.require_current(
            authorize_session(
                self.databases,
                self.idp,
                self.token,
                self.identity,
                self.expected.direction,
                renew_credentials,
            )
            .await,
        )
    }

    fn require_current(&self, result: Result<SyncAuth, SyncAuthError>) -> io::Result<()> {
        self.require_selected_owner()?;
        match result {
            Ok(current)
                if &current == self.expected && current.expires_at > unix_time_seconds() =>
            {
                Ok(())
            }
            _ => Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "sync authorization unavailable or revoked",
            )),
        }
    }
    fn require_selected_owner(&self) -> io::Result<()> {
        if let Some(selected) = self.selected_owner
            && (self.expected.owner.user_sub != self.expected.subject
                || !selected(&self.expected.owner, self.expected.store_id))
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "SQL Replica is not selected for this owner",
            ));
        }
        Ok(())
    }
}

struct WireSocket {
    socket: WebSocket,
    bytes: u64,
}

impl WireSocket {
    fn account(&mut self, bytes: usize) -> io::Result<()> {
        self.bytes = self.bytes.saturating_add(bytes as u64);
        if self.bytes > MAX_SESSION_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "sync session byte limit exceeded",
            ));
        }
        Ok(())
    }

    async fn receive(&mut self) -> io::Result<SyncMessage> {
        loop {
            match self.socket.recv().await {
                Some(Ok(Message::Binary(bytes))) => {
                    self.account(bytes.len())?;
                    let frame = FrameCodec::decode(&bytes).map_err(|error| {
                        io::Error::new(io::ErrorKind::InvalidData, format!("{error:?}"))
                    })?;
                    return SyncMessage::decode(&frame.payload).map_err(io::Error::other);
                }
                Some(Ok(Message::Ping(bytes) | Message::Pong(bytes))) => {
                    self.account(bytes.len())?;
                }
                Some(Ok(Message::Close(_))) | None => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "sync socket closed",
                    ));
                }
                Some(Ok(Message::Text(_))) => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "binary sync frame required",
                    ));
                }
                Some(Err(error)) => return Err(io::Error::other(error)),
            }
        }
    }

    async fn send(&mut self, message: SyncMessage) -> io::Result<()> {
        let payload = message.encode().map_err(io::Error::other)?;
        let bytes = FrameCodec::encode(&Frame {
            version: FRAMING_VERSION,
            flags: 0,
            payload,
        })
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, format!("{error:?}")))?;
        self.account(bytes.len())?;
        self.socket
            .send(Message::Binary(bytes.into()))
            .await
            .map_err(io::Error::other)
    }
}

struct WebSocketTransport<'a> {
    wire: &'a mut WireSocket,
    authorization: &'a SessionAuthorization<'a>,
    compare: bool,
}

impl WebSocketTransport<'_> {
    #[allow(
        clippy::needless_pass_by_ref_mut,
        reason = "mutable receiver keeps the transport Send across await points"
    )]
    async fn check(&mut self) -> io::Result<()> {
        if self.compare {
            self.authorization.check_publish().await
        } else {
            self.authorization.check().await
        }
    }
}

impl SyncTransport for WebSocketTransport<'_> {
    type Error = io::Error;

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        loop {
            self.check().await?;
            let message = self.wire.receive().await?;
            self.check().await?;
            match message {
                SyncMessage::OwnerMessage {
                    protocol_id: ProtocolId::OfdbSqlV10,
                    payload,
                } if payload.len() <= MAX_FRAME_PAYLOAD as usize => return Ok(payload),
                SyncMessage::OwnerMessage { .. } => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "SQL sync frame exceeds protocol limit",
                    ));
                }
                SyncMessage::Ping => self.wire.send(SyncMessage::Pong).await?,
                _ => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "unexpected sync owner message",
                    ));
                }
            }
        }
    }

    async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        self.check().await?;
        if frame.len() > MAX_FRAME_PAYLOAD as usize {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "SQL sync frame exceeds protocol limit",
            ));
        }
        self.wire
            .send(SyncMessage::OwnerMessage {
                protocol_id: ProtocolId::OfdbSqlV10,
                payload: frame,
            })
            .await
    }
}

async fn handle_socket(socket: WebSocket, state: Arc<SyncState>) {
    let mut wire = WireSocket { socket, bytes: 0 };
    // If the deadline expires, the peer must resolve an uncertain publication by its tuple.
    let _ = timeout(SESSION_TIMEOUT, async {
        if let Err(reason) = attach_and_sync(&mut wire, &state).await {
            let _ = wire.send(SyncMessage::Abort(reason)).await;
        }
        // Give the peer a WebSocket close handshake after the final protocol frame.
        if wire.socket.send(Message::Close(None)).await.is_ok() {
            let _ = timeout(Duration::from_secs(1), wire.socket.recv()).await;
        }
    })
    .await;
}

#[derive(Clone)]
enum Intent {
    Exchange,
    FirstUpload,
    RevisionedPull(Option<String>),
    Compare(HistoryPublication),
    Check(HistoryPublication),
    Resolve(HistoryPublication),
}

impl Intent {
    fn direction_is_valid(&self, direction: AttachDirection) -> bool {
        match self {
            Self::Exchange => true,
            Self::RevisionedPull(_) => direction == AttachDirection::Pull,
            _ => direction == AttachDirection::Bidirectional,
        }
    }
}

async fn attach_and_sync(wire: &mut WireSocket, state: &SyncState) -> Result<(), AbortReason> {
    let hello = match wire.receive().await {
        Ok(SyncMessage::Hello(hello))
            if hello.protocol_version == SYNC_PROTOCOL_VERSION
                && hello.supported_protocols.contains(&ProtocolId::OfdbSqlV10) =>
        {
            hello
        }
        Ok(SyncMessage::Hello(_)) => return Err(AbortReason::UnsupportedProtocol),
        _ => return Err(AbortReason::MalformedMessage),
    };
    wire.send(SyncMessage::Hello(Hello {
        protocol_version: SYNC_PROTOCOL_VERSION,
        manifest: Vec::new(),
        store_identity: hello.store_identity.clone(),
        supported_protocols: vec![ProtocolId::OfdbSqlV10],
    }))
    .await
    .map_err(|_| AbortReason::MalformedMessage)?;
    let (request, intent) = match wire.receive().await {
        Ok(SyncMessage::AttachRequest(request)) => (request, Intent::Exchange),
        Ok(SyncMessage::FirstUpload(request)) => (request, Intent::FirstUpload),
        Ok(SyncMessage::RevisionedPull(request, since)) => (request, Intent::RevisionedPull(since)),
        Ok(SyncMessage::ComparePublish(request, publication)) => {
            (request, Intent::Compare(publication))
        }
        Ok(SyncMessage::CheckPublication(request, publication)) => {
            (request, Intent::Check(publication))
        }
        Ok(SyncMessage::ResolvePublication(request, publication)) => {
            (request, Intent::Resolve(publication))
        }
        _ => return Err(AbortReason::MalformedMessage),
    };
    if request.store_identity != hello.store_identity
        || !intent.direction_is_valid(request.direction)
    {
        return Err(AbortReason::MalformedMessage);
    }
    let token = String::from_utf8(request.auth_token.0).map_err(|_| AbortReason::Unauthorized)?;
    let idp = state
        .router_state
        .idp_client
        .as_ref()
        .ok_or(AbortReason::BackendUnavailable)?;

    let auth = authorize_session(
        &state.databases,
        idp,
        &token,
        &request.store_identity,
        request.direction,
        true,
    )
    .await
    .map_err(|error| match error {
        SyncAuthError::Unauthorized => AbortReason::Unauthorized,
        SyncAuthError::BackendUnavailable => AbortReason::BackendUnavailable,
        SyncAuthError::UnsupportedDirection => AbortReason::MalformedMessage,
    })?;
    let authorization = SessionAuthorization {
        databases: &state.databases,
        idp,
        token: &token,
        identity: &request.store_identity,
        expected: &auth,
        selected_owner: state.selected_owner.as_ref(),
    };
    authorization
        .require_selected_owner()
        .map_err(|_| AbortReason::Unauthorized)?;
    let database = match intent {
        Intent::Check(_) | Intent::Resolve(_) => state
            .databases
            .open_existing_for_receipt(&auth.owner, auth.store_id),
        Intent::RevisionedPull(_) | Intent::Compare(_) => state
            .databases
            .open_existing_for_pull(&auth.owner, auth.store_id),
        Intent::Exchange if auth.direction == AttachDirection::Pull => state
            .databases
            .open_existing_for_pull(&auth.owner, auth.store_id),
        _ => state.databases.open_existing(&auth.owner, auth.store_id),
    }
    .map_err(|_| AbortReason::BackendUnavailable)?
    .ok_or(AbortReason::BackendUnavailable)?;
    if matches!(intent, Intent::FirstUpload) {
        database
            .history_session()
            .admit_first_upload(|| async {
                authorization
                    .check()
                    .await
                    .map_err(|error| error.to_string())
            })
            .await
            .map_err(|error| match error {
                SyncError::DestinationHasHistory => AbortReason::DestinationHasHistory,
                SyncError::PreApply(_) => AbortReason::Unauthorized,
                _ => AbortReason::BackendUnavailable,
            })?;
    } else {
        let result = if matches!(
            intent,
            Intent::Compare(_) | Intent::Check(_) | Intent::Resolve(_)
        ) {
            authorization.check_publish().await
        } else {
            authorization.check().await
        };
        result.map_err(|_error| AbortReason::Unauthorized)?;
    }
    wire.send(SyncMessage::AttachResponse(AttachResponse {
        accepted: true,
        backend_replica_id: Uuid::now_v7(),
        session_id: Uuid::now_v7(),
        granted_direction: auth.direction,
        max_frame_bytes: MAX_FRAME_PAYLOAD,
        max_session_bytes: MAX_SESSION_BYTES,
    }))
    .await
    .map_err(|_| AbortReason::BackendUnavailable)?;
    if let Intent::Check(publication) | Intent::Resolve(publication) = intent {
        let result = if matches!(intent, Intent::Resolve(_)) {
            database
                .history_session()
                .resolve_publication(publication, || check_publish(&authorization))
                .await
                .map(SyncMessage::PublicationResolved)
        } else {
            let status = database
                .history_session()
                .publication_receipt(publication)
                .await;
            authorization
                .check_publish()
                .await
                .map_err(|_| AbortReason::Unauthorized)?;
            status.map(SyncMessage::PublicationStatus)
        };
        let response = result.map_err(|error| match error {
            SyncError::PublicationAlreadyUsed => AbortReason::PublicationAlreadyUsed,
            SyncError::PreApply(_) => AbortReason::Unauthorized,
            _ => AbortReason::BackendUnavailable,
        })?;
        return wire
            .send(response)
            .await
            .map_err(|_| AbortReason::BackendUnavailable);
    }
    exchange_attached_history(
        WebSocketTransport {
            wire,
            authorization: &authorization,
            compare: matches!(intent, Intent::Compare(_)),
        },
        &database,
        intent,
    )
    .await
}

async fn check_publish(authorization: &SessionAuthorization<'_>) -> Result<(), String> {
    timeout(PUBLISH_AUTH_TIMEOUT, authorization.check_publish())
        .await
        .map_err(|_elapsed| "publish authorization timed out".to_owned())?
        .map_err(|error| error.to_string())
}

async fn exchange_attached_history(
    mut transport: WebSocketTransport<'_>,
    database: &Database,
    intent: Intent,
) -> Result<(), AbortReason> {
    let authorization = transport.authorization;
    let check = || async {
        if matches!(intent, Intent::Compare(_)) {
            authorization.check_publish().await
        } else {
            authorization.check().await
        }
        .map_err(|error| error.to_string())
    };
    let config = SessionConfig::default();
    if let Intent::Compare(_) | Intent::FirstUpload = intent {
        let publication = match intent {
            Intent::Compare(publication) => Some(publication),
            _ => None,
        };
        let before = database.change_watermark().ok().flatten();
        let receipt = database
            .history_session()
            .receive_publication(&mut transport, &config, publication, check, || {
                check_publish(authorization)
            })
            .await
            .map_err(exchange_abort)?;
        let watermark = published_watermark(
            before.as_deref(),
            database.change_watermark().ok().flatten(),
        );
        transport
            .wire
            .send(match receipt {
                Some(receipt) => SyncMessage::ComparePublished(receipt, watermark),
                None => SyncMessage::FirstUploadPublished(watermark),
            })
            .await
            .map_err(|_| AbortReason::BackendUnavailable)?;
    } else if authorization.expected.direction == AttachDirection::Pull {
        let since = match &intent {
            Intent::RevisionedPull(since) => since.as_deref(),
            _ => None,
        };
        let (_, revision, watermark) = database
            .history_session()
            .serve_pull(&mut transport, &config, since)
            .await
            .map_err(exchange_abort)?;
        if matches!(intent, Intent::RevisionedPull(_)) {
            authorization
                .check_publish()
                .await
                .map_err(|_| AbortReason::Unauthorized)?;
            transport
                .wire
                .send(SyncMessage::SnapshotRevision(revision, watermark))
                .await
                .map_err(|_| AbortReason::BackendUnavailable)?;
        }
    } else {
        database
            .history_session()
            .exchange(&mut transport, &config, SyncRole::Responder, check)
            .await
            .map_err(exchange_abort)?;
    }
    Ok(())
}

/// A publisher may record the watermark as seen only if no other commit is inside it.
fn published_watermark(before: Option<&str>, after: Option<String>) -> Option<String> {
    fn split(watermark: &str) -> Option<(&str, u64)> {
        let (epoch, revision) = watermark.rsplit_once(':')?;
        Some((epoch, revision.parse().ok()?))
    }
    let after = after?;
    let (epoch, revision) = split(before?)?;
    let (published_epoch, published) = split(&after)?;
    (epoch == published_epoch && published.checked_sub(revision)? <= 1).then_some(after)
}

fn exchange_abort(error: SyncError<io::Error>) -> AbortReason {
    match error {
        SyncError::DestinationHasHistory => AbortReason::DestinationHasHistory,
        SyncError::DestinationChanged => AbortReason::DestinationChanged,
        SyncError::PublicationAlreadyUsed => AbortReason::PublicationAlreadyUsed,
        SyncError::PreApply(_) => AbortReason::Unauthorized,
        SyncError::Transport(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            AbortReason::Unauthorized
        }
        error => {
            log::debug!("Storage WebSocket sync failed: {error}");
            AbortReason::MalformedMessage
        }
    }
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "sync_authorization_tests.rs"]
mod authorization_tests;
