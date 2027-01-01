use std::time::Duration;

use axum::{
    extract::{
        Path, Query, State,
        ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade, close_code},
    },
    http::StatusCode,
    response::Response,
};
use data_node::{
    resources::{
        Event, Exchange, Resources,
        api::{Failure, Open, Session},
    },
    sync_limits::SESSION_TIMEOUT,
};
use file_system::{FileSystemId, MAX_FILESYSTEM_SYNC_FRAME_SIZE};
use of_model::{id::Id, storage::resource_catalog::ResourceKind};
use serde::Deserialize;
use storage_service::ResourceOwner;
use tokio::time::{Instant, interval_at, timeout};
use tungstenite::error::ProtocolError;
use uuid::Uuid;

use super::{
    resource_access::resolve_resource_access,
    resources::{ResourceState, namespace},
    storage_authorization::{StorageAuthorizationError, inspect_storage_token_read_only},
};
use crate::idp_client::IdpClient;

const RESOURCE: &str = "storage:filesystems";
const ADMISSION_TIMEOUT: Duration = Duration::from_secs(15);
/// A session that waits for its peer still notices withdrawn access.
const RECHECK: Duration = Duration::from_secs(5);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Metadata,
    Upload,
    Download,
}

impl Mode {
    const fn permits(self, read: bool, write: bool) -> bool {
        // Upload requests expose the server's current file revision to the client.
        read && (matches!(self, Self::Download) || write)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyncQuery {
    access_token: String,
    mode: Mode,
    path: Option<String>,
    checkpoint: Option<Uuid>,
}

#[utoipa::path(
    get,
    path = "/storage/filesystems/{filesystem_id}/sync",
    description = "One binary offs exchange. Requires a User token with resource and audience storage:filesystems with read for download and both read and write for metadata and upload. Metadata returns a UTF-8 UUID checkpoint in a binary frame after server publication. Supply it on the next metadata exchange for the same Replica. A missing or unavailable checkpoint triggers full reconciliation. Upload returns binary byte 0 after server publication; download requires Full Residency at the server path and waits for binary byte 0 from the client after client publication. Terminal failures close the socket with code 1002 for malformed frames, 1007 for validation or digest mismatch, 1008 for denied access, or 1009 for capacity limits. Generated HTTP clients do not implement the exchange.",
    params(
        ("filesystem_id" = String, Path, description = "Filesystem ID in the verified User/Application namespace"),
        ("Upgrade" = String, Header, description = "websocket"),
        ("Connection" = String, Header, description = "Upgrade"),
        ("Sec-WebSocket-Key" = String, Header),
        ("Sec-WebSocket-Version" = String, Header, description = "13"),
        ("access_token" = String, Query, description = "User access token"),
        ("mode" = String, Query, description = "metadata, upload, or download"),
        ("path" = Option<String>, Query, description = "Relative file path; required for upload and download, absent for metadata"),
        ("checkpoint" = Option<Uuid>, Query, description = "Previous metadata checkpoint, accepted only for metadata")
    ),
    responses(
        (status = 101, description = "WebSocket connection upgraded"),
        (status = 400, description = "Invalid filesystem ID, query, or upgrade request"),
        (status = 401, description = "Invalid storage authorization"),
        (status = 403, description = "Token or Resource Grant does not permit the requested mode"),
        (status = 404, description = "No live filesystem in this namespace"),
        (status = 503, description = "Filesystem Replica, catalog, or IdP unavailable")
    ),
    tag = "resources"
)]
pub async fn upgrade_file_system_sync(
    State(state): State<ResourceState>,
    Path(id): Path<String>,
    Query(SyncQuery {
        access_token,
        mode,
        path,
        checkpoint,
    }): Query<SyncQuery>,
    upgrade: WebSocketUpgrade,
) -> Result<Response, StatusCode> {
    match (mode, path.as_deref(), checkpoint) {
        (Mode::Metadata, None, _) => {}
        (Mode::Upload | Mode::Download, Some(path), None) if !path.is_empty() => {}
        _ => return Err(StatusCode::BAD_REQUEST),
    }
    let id = FileSystemId::parse(&id).map_err(|_| StatusCode::BAD_REQUEST)?;
    let idp = state
        .router
        .idp_client
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let mut access = Access {
        idp,
        token: access_token,
        resources: state.resources,
        id: id.as_uuid(),
        mode,
        expected: None,
    };
    let session = timeout(ADMISSION_TIMEOUT, async {
        let caller = access.authorize(true).await?;
        let session = match (mode, path) {
            (Mode::Metadata, None) => Session::FileMetadata {
                caller: caller.subject.clone(),
                checkpoint,
            },
            (Mode::Upload, Some(path)) => Session::FileUpload { path },
            (Mode::Download, Some(path)) => Session::FileDownload { path },
            _ => return Err(StatusCode::BAD_REQUEST),
        };
        let open = Open {
            owner: caller.owner.clone(),
            id: access.id,
            read: true,
            write: caller.write,
            session,
        };
        access.expected = Some(caller);
        let unavailable = |_| StatusCode::SERVICE_UNAVAILABLE;
        let mut session = access.resources.open(&open).await.map_err(unavailable)?;
        session
            .ready(|| access.recheck())
            .await
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        Ok(session)
    })
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)??;
    Ok(upgrade
        .max_message_size(MAX_FILESYSTEM_SYNC_FRAME_SIZE)
        .max_frame_size(MAX_FILESYSTEM_SYNC_FRAME_SIZE)
        .write_buffer_size(0)
        .max_write_buffer_size(2 * MAX_FILESYSTEM_SYNC_FRAME_SIZE)
        .on_upgrade(move |socket| serve(socket, access, session)))
}

/// The User decision that a session started with. It cannot change during the session.
#[derive(Eq, PartialEq)]
struct Caller {
    owner: ResourceOwner,
    subject: String,
    write: bool,
}

struct Access {
    idp: IdpClient,
    token: String,
    resources: Resources,
    id: Id,
    mode: Mode,
    expected: Option<Caller>,
}

/// Why Storage ends a session. Every other reason closes the socket without a code.
enum Ended {
    Denied,
    Offline,
    Failed(Failure),
}

impl Access {
    async fn authorize(&self, renew: bool) -> Result<Caller, StatusCode> {
        let auth = inspect_storage_token_read_only(&self.idp, &self.token, renew)
            .await
            .map_err(|error| match error {
                StorageAuthorizationError::InvalidToken => StatusCode::UNAUTHORIZED,
                StorageAuthorizationError::ServiceUnavailable => StatusCode::SERVICE_UNAVAILABLE,
            })?;
        let (_, read, write) = namespace(auth.clone(), RESOURCE)?;
        if !self.mode.permits(read, write) {
            return Err(StatusCode::FORBIDDEN);
        }
        let access =
            resolve_resource_access(&self.resources, &auth, ResourceKind::FileSystem, self.id)
                .await?;
        if !self.mode.permits(access.can_read, access.can_write) {
            return Err(StatusCode::FORBIDDEN);
        }
        Ok(Caller {
            owner: access.owner,
            subject: auth.subject,
            write: access.can_write,
        })
    }

    async fn recheck(&self) -> Result<(), Ended> {
        match self.authorize(false).await {
            Ok(caller) if Some(&caller) == self.expected.as_ref() => Ok(()),
            Err(StatusCode::SERVICE_UNAVAILABLE) => Err(Ended::Offline),
            _ => Err(Ended::Denied),
        }
    }
}

async fn serve(mut socket: WebSocket, access: Access, session: Exchange) {
    let ended = timeout(SESSION_TIMEOUT, relay(&mut socket, &access, session))
        .await
        .unwrap_or(Err(Ended::Offline));
    let (code, reason) = match ended {
        Ok(()) => (close_code::NORMAL, ""),
        Err(Ended::Denied | Ended::Failed(Failure::Denied)) => {
            (close_code::POLICY, "File System access denied")
        }
        Err(Ended::Failed(Failure::ContentMismatch)) => {
            (close_code::INVALID, "content digest mismatch")
        }
        Err(Ended::Failed(Failure::Invalid)) => {
            (close_code::INVALID, "File System validation failed")
        }
        Err(Ended::Failed(Failure::Malformed)) => {
            (close_code::PROTOCOL, "invalid File System sync frame")
        }
        Err(Ended::Failed(Failure::TooLarge)) => {
            (close_code::SIZE, "File System sync capacity exceeded")
        }
        Err(_) => return,
    };
    let close = Message::Close(Some(CloseFrame {
        code,
        reason: reason.into(),
    }));
    let _ = timeout(CLOSE_TIMEOUT, socket.send(close)).await;
}

/// Relays frames between a browser and the Node. Every frame and every step that the Node asks
/// about needs current access. An error drops the session, which withdraws it.
async fn relay(
    socket: &mut WebSocket,
    access: &Access,
    mut session: Exchange,
) -> Result<(), Ended> {
    let mut recheck = interval_at(Instant::now() + RECHECK, RECHECK);
    let mut receiving = true;
    loop {
        tokio::select! {
            event = session.next() => match event {
                // `can_send` is read again at the next turn.
                Event::Ready | Event::Credit => {}
                Event::Frame(frame) => {
                    access.recheck().await?;
                    socket
                        .send(Message::Binary(frame.into()))
                        .await
                        .map_err(|_| Ended::Offline)?;
                }
                Event::Check(check) => {
                    access.recheck().await?;
                    session.allow(check).await.map_err(Ended::Failed)?;
                }
                Event::Finished(result) => {
                    return result.map(|_| ()).map_err(Ended::Failed);
                }
            },
            message = socket.recv(), if receiving && session.can_send() => match message {
                Some(Ok(Message::Binary(frame))) => {
                    access.recheck().await?;
                    session.send(frame.into()).await.map_err(Ended::Failed)?;
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                Some(Ok(Message::Text(_))) => return Err(Ended::Failed(Failure::Malformed)),
                closed => {
                    if let Some(Err(error)) = closed
                        && let Some(failure) = socket_failure(error)
                    {
                        return Err(Ended::Failed(failure));
                    }
                    // The Node can still publish the frames that it has.
                    receiving = false;
                    session.end().await.map_err(Ended::Failed)?;
                }
            },
            _ = recheck.tick() => access.recheck().await?,
        }
    }
}

/// Returns `None` for a lost connection, which is not a malformed frame.
fn socket_failure(error: axum::Error) -> Option<Failure> {
    match *error.into_inner().downcast::<tungstenite::Error>().ok()? {
        tungstenite::Error::Protocol(ProtocolError::ResetWithoutClosingHandshake) => None,
        tungstenite::Error::Capacity(_) => Some(Failure::TooLarge),
        tungstenite::Error::Protocol(_) | tungstenite::Error::Utf8(_) => Some(Failure::Malformed),
        _ => None,
    }
}
