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
use data_node::{
    resources::{
        Event, Exchange, Resources, Stopped,
        api::{Done, Failure, Open, Session},
    },
    sync_limits::SESSION_TIMEOUT,
};
use ofdb_sql::history::{DEFAULT_MAX_SESSION_BYTES, HistoryPublication, HistoryRevision};
use serde::{Deserialize, Serialize};
use storage_service::{MemberRole, ResourceOwner};
use tokio::time::{Instant, interval_at, timeout};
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
pub const SYNC_PROTOCOL_VERSION: u16 = 1;
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
/// A session that waits for its peer still notices withdrawn access.
const RECHECK: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ProtocolId {
    OfdbSql,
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
    /// The caller has no such Resource, or its grant was withdrawn.
    NotFound,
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
    resources: &Resources,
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
    let access = resolve_sql_sync_access(resources, &authorization, identity.store_id)
        .await
        .map_err(|status| match status {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => SyncAuthError::Unauthorized,
            StatusCode::NOT_FOUND => SyncAuthError::NotFound,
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
    pub resources: Resources,
    selected_owner: Option<SelectedSqlOwner>,
}

pub fn sync_router(state: RouterState, resources: Resources) -> Router {
    sql_sync_router(state, resources, None)
}

pub fn sql_sync_router(
    state: RouterState,
    resources: Resources,
    selected_owner: Option<SelectedSqlOwner>,
) -> Router {
    Router::new()
        .route("/storage/sync/ws", get(sync_ws_handler))
        .with_state(Arc::new(SyncState {
            router_state: state,
            resources,
            selected_owner,
        }))
}

async fn sync_ws_handler(ws: WebSocketUpgrade, State(state): State<Arc<SyncState>>) -> Response {
    ws.max_message_size(MAX_FRAME_PAYLOAD as usize + 10)
        .max_frame_size(MAX_FRAME_PAYLOAD as usize + 10)
        .on_upgrade(move |socket| handle_socket(socket, state))
}

struct SessionAuthorization<'a> {
    resources: &'a Resources,
    idp: &'a IdpClient,
    token: &'a str,
    identity: &'a StoreIdentity,
    expected: &'a SyncAuth,
    selected_owner: Option<&'a SelectedSqlOwner>,
    /// Publication sessions never renew Storage's own credentials.
    renew: bool,
}

impl SessionAuthorization<'_> {
    /// Allows nothing unless the access is unchanged. Only an outage is reported as retryable.
    async fn check(&self) -> Result<(), AbortReason> {
        self.require_selected_owner()
            .map_err(|_| AbortReason::Unauthorized)?;
        if self.expected.expires_at <= unix_time_seconds() {
            return Err(AbortReason::Unauthorized);
        }
        let current = authorize_session(
            self.resources,
            self.idp,
            self.token,
            self.identity,
            self.expected.direction,
            self.renew,
        );
        match timeout(CHECK_TIMEOUT, current).await {
            Err(_) | Ok(Err(SyncAuthError::BackendUnavailable)) => {
                Err(AbortReason::BackendUnavailable)
            }
            Ok(Ok(current)) if &current == self.expected => Ok(()),
            Ok(_) => Err(AbortReason::Unauthorized),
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
    const fn is_publication(&self) -> bool {
        matches!(self, Self::Compare(_) | Self::Check(_) | Self::Resolve(_))
    }

    fn session(&self, direction: AttachDirection) -> Session {
        match self {
            Self::Exchange if direction == AttachDirection::Pull => {
                Session::SqlPull { since: None }
            }
            Self::Exchange => Session::SqlExchange,
            Self::FirstUpload => Session::SqlFirstUpload,
            Self::RevisionedPull(since) => Session::SqlPull {
                since: since.clone(),
            },
            Self::Compare(publication) => Session::SqlPublish(*publication),
            Self::Check(publication) => Session::SqlReceipt(*publication),
            Self::Resolve(publication) => Session::SqlSettle(*publication),
        }
    }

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
                && hello.supported_protocols.contains(&ProtocolId::OfdbSql) =>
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
        supported_protocols: vec![ProtocolId::OfdbSql],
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
        &state.resources,
        idp,
        &token,
        &request.store_identity,
        request.direction,
        true,
    )
    .await
    .map_err(|error| match error {
        SyncAuthError::Unauthorized => AbortReason::Unauthorized,
        SyncAuthError::NotFound | SyncAuthError::BackendUnavailable => {
            AbortReason::BackendUnavailable
        }
        SyncAuthError::UnsupportedDirection => AbortReason::MalformedMessage,
    })?;
    let authorization = SessionAuthorization {
        resources: &state.resources,
        idp,
        token: &token,
        identity: &request.store_identity,
        expected: &auth,
        selected_owner: state.selected_owner.as_ref(),
        renew: request.direction != AttachDirection::Pull && !intent.is_publication(),
    };
    authorization
        .require_selected_owner()
        .map_err(|_| AbortReason::Unauthorized)?;
    let mut session = state
        .resources
        .open(&Open {
            owner: auth.owner.clone(),
            id: auth.store_id,
            read: true,
            write: auth.direction == AttachDirection::Bidirectional,
            session: intent.session(auth.direction),
        })
        .await
        .map_err(abort)?;
    let check = || authorization.check();
    session
        .ready(check)
        .await
        .map_err(|stopped| match stopped {
            Stopped::Refused(reason) => reason,
            Stopped::Failed(failure) => abort(failure),
        })?;
    authorization.check().await?;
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
    let done = relay(wire, &authorization, session).await?;
    if matches!(intent, Intent::RevisionedPull(_) | Intent::Check(_)) {
        authorization.check().await?;
    }
    let response = match (intent, done) {
        (
            Intent::RevisionedPull(_),
            Done::Pulled {
                revision,
                watermark,
            },
        ) => SyncMessage::SnapshotRevision(revision, watermark),
        (
            Intent::Compare(_),
            Done::Published {
                receipt: Some(receipt),
                watermark,
            },
        ) => SyncMessage::ComparePublished(receipt, watermark),
        (Intent::FirstUpload, Done::Published { watermark, .. }) => {
            SyncMessage::FirstUploadPublished(watermark)
        }
        (Intent::Check(_), Done::Receipt(applied)) => SyncMessage::PublicationStatus(applied),
        (Intent::Resolve(_), Done::Receipt(applied)) => SyncMessage::PublicationResolved(applied),
        (Intent::Exchange, _) => return Ok(()),
        _ => return Err(AbortReason::BackendUnavailable),
    };
    wire.send(response)
        .await
        .map_err(|_| AbortReason::BackendUnavailable)
}

/// Relays history frames between a browser and the Node. Every frame and every step that the
/// Node asks about needs current access. An error drops the session, which withdraws it.
async fn relay(
    wire: &mut WireSocket,
    authorization: &SessionAuthorization<'_>,
    mut session: Exchange,
) -> Result<Done, AbortReason> {
    let mut recheck = interval_at(Instant::now() + RECHECK, RECHECK);
    let mut receiving = true;
    loop {
        tokio::select! {
            event = session.next() => match event {
                // `can_send` is read again at the next turn.
                Event::Ready | Event::Credit => {}
                Event::Frame(payload) => {
                    authorization.check().await?;
                    wire.send(SyncMessage::OwnerMessage {
                        protocol_id: ProtocolId::OfdbSql,
                        payload,
                    })
                    .await
                    .map_err(|_| AbortReason::MalformedMessage)?;
                }
                Event::Check(check) => {
                    authorization.check().await?;
                    session.allow(check).await.map_err(abort)?;
                }
                Event::Finished(result) => return result.map_err(abort),
            },
            message = wire.receive(), if receiving && session.can_send() => {
                match message {
                    Ok(SyncMessage::OwnerMessage {
                        protocol_id: ProtocolId::OfdbSql,
                        payload,
                    }) => {
                        authorization.check().await?;
                        session.send(payload).await.map_err(abort)?;
                    }
                    Ok(SyncMessage::Ping) => {
                        authorization.check().await?;
                        wire.send(SyncMessage::Pong)
                            .await
                            .map_err(|_| AbortReason::MalformedMessage)?;
                    }
                    // The Node can still publish the frames that it has.
                    Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
                        receiving = false;
                        session.end().await.map_err(abort)?;
                    }
                    _ => return Err(AbortReason::MalformedMessage),
                }
            }
            _ = recheck.tick() => authorization.check().await?,
        }
    }
}

const fn abort(failure: Failure) -> AbortReason {
    match failure {
        Failure::Denied => AbortReason::Unauthorized,
        Failure::DestinationHasHistory => AbortReason::DestinationHasHistory,
        Failure::DestinationChanged => AbortReason::DestinationChanged,
        Failure::PublicationAlreadyUsed => AbortReason::PublicationAlreadyUsed,
        Failure::Malformed | Failure::TooLarge => AbortReason::MalformedMessage,
        _ => AbortReason::BackendUnavailable,
    }
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "sync_authorization_tests.rs"]
mod authorization_tests;
