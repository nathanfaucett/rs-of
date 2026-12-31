use std::{collections::BTreeMap, sync::Arc, time::Duration};

use axum::{
    extract::{
        Path, Query, State,
        ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade, close_code},
    },
    http::StatusCode,
    response::Response,
};
use file_system::{
    ContentChanges, Error, FileFuture, FileSystem, FileSystemId, MAX_FILESYSTEM_SYNC_FRAME_SIZE,
    OperationControl, OrderedFrames, RemoteOperation, exchange_ordered_metadata_selected,
    fetch_ordered_file, serve_ordered_file,
};
use iroh::EndpointId;
use of_model::storage::resource_catalog::ResourceKind;
use serde::Deserialize;
use tokio::{
    sync::Mutex,
    time::{Instant, sleep_until, timeout, timeout_at},
};
use tungstenite::error::ProtocolError;

use uuid::Uuid;

use storage_service::{
    ResourceOwner, database_runtime::DatabaseRuntime, scoped_file_system::ScopedFileSystemRuntime,
};

use crate::idp_client::IdpClient;
use data_node::filesystem_residency;

use super::{
    resource_access::resolve_resource_access,
    resources::{ResourceState, namespace},
    storage_authorization::{StorageAuthorizationError, inspect_storage_token_read_only},
};

const RESOURCE: &str = "storage:filesystems";
const ADMISSION_TIMEOUT: Duration = Duration::from_secs(15);
const DONE: [u8; 1] = [0];
const MAX_CHECKPOINTS: usize = 256;

#[derive(Clone, Default)]
pub struct MetadataCheckpoints(Arc<Mutex<BTreeMap<Uuid, MetadataCheckpoint>>>);

struct MetadataCheckpoint {
    scope: ResourceOwner,
    subject: String,
    id: FileSystemId,
    replica: std::sync::Weak<FileSystem<EndpointId>>,
    changes: ContentChanges,
}

impl MetadataCheckpoints {
    async fn take(
        &self,
        token: Uuid,
        access: &Access,
        fs: &Arc<FileSystem<EndpointId>>,
    ) -> Option<ContentChanges> {
        let mut checkpoints = self.0.lock().await;
        let checkpoint = checkpoints.get(&token)?;
        if checkpoint.scope != access.scope
            || checkpoint.subject != access.subject
            || checkpoint.id != access.id
            || !checkpoint.replica.ptr_eq(&Arc::downgrade(fs))
        {
            return None;
        }
        checkpoints
            .remove(&token)
            .map(|checkpoint| checkpoint.changes)
    }

    async fn insert(
        &self,
        token: Uuid,
        access: &Access,
        fs: &Arc<FileSystem<EndpointId>>,
        changes: ContentChanges,
    ) {
        let mut checkpoints = self.0.lock().await;
        if checkpoints.contains_key(&token) {
            return;
        }
        if checkpoints.len() == MAX_CHECKPOINTS {
            checkpoints.pop_first();
        }
        checkpoints.insert(
            token,
            MetadataCheckpoint {
                scope: access.scope.clone(),
                subject: access.subject.clone(),
                id: access.id,
                replica: Arc::downgrade(fs),
                changes,
            },
        );
    }
}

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
    let file_systems = state.file_systems.ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let (access, fs) = timeout(ADMISSION_TIMEOUT, async {
        let (scope, subject) = authorize(
            &idp,
            &access_token,
            true,
            mode,
            state.databases.as_deref(),
            &file_systems,
            id,
        )
        .await?;
        let access = Access {
            idp,
            token: access_token,
            scope,
            subject,
            mode,
            databases: state.databases,
            id,
            file_systems,
        };
        access.check_local_copy()?;
        let fs = access
            .file_systems
            .open_resource(&access.scope, id)
            .await
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        Ok::<_, StatusCode>((Arc::new(access), fs))
    })
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)??;
    Ok(upgrade
        .max_message_size(MAX_FILESYSTEM_SYNC_FRAME_SIZE)
        .max_frame_size(MAX_FILESYSTEM_SYNC_FRAME_SIZE)
        .write_buffer_size(0)
        .max_write_buffer_size(2 * MAX_FILESYSTEM_SYNC_FRAME_SIZE)
        .on_upgrade(move |socket| {
            serve(
                socket,
                access,
                fs,
                mode,
                path,
                (state.metadata_checkpoints, checkpoint),
            )
        }))
}

async fn authorize(
    idp: &IdpClient,
    token: &str,
    renew: bool,
    mode: Mode,
    databases: Option<&DatabaseRuntime>,
    file_systems: &ScopedFileSystemRuntime<EndpointId>,
    id: FileSystemId,
) -> Result<(ResourceOwner, String), StatusCode> {
    let auth = inspect_storage_token_read_only(idp, token, renew)
        .await
        .map_err(|error| match error {
            StorageAuthorizationError::InvalidToken => StatusCode::UNAUTHORIZED,
            StorageAuthorizationError::ServiceUnavailable => StatusCode::SERVICE_UNAVAILABLE,
        })?;
    let (_, read, write) = namespace(auth.clone(), RESOURCE)?;
    if !mode.permits(read, write) {
        return Err(StatusCode::FORBIDDEN);
    }
    let access = resolve_resource_access(
        databases,
        Some(file_systems),
        &auth,
        ResourceKind::FileSystem,
        id.as_uuid(),
    )
    .await?;
    if !mode.permits(access.can_read, access.can_write) {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok((access.owner, auth.subject))
}

struct Access {
    idp: IdpClient,
    token: String,
    scope: ResourceOwner,
    subject: String,
    mode: Mode,
    databases: Option<Arc<DatabaseRuntime>>,
    id: FileSystemId,
    file_systems: Arc<ScopedFileSystemRuntime<EndpointId>>,
}

impl Access {
    fn check_local_copy(&self) -> Result<(), StatusCode> {
        self.file_systems
            .require_local_copy(&self.scope, self.id)
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
    }

    async fn recheck(&self) -> Result<(), Error> {
        let (scope, subject) = authorize(
            &self.idp,
            &self.token,
            false,
            self.mode,
            self.databases.as_deref(),
            &self.file_systems,
            self.id,
        )
        .await
        .map_err(|status| {
            if status == StatusCode::SERVICE_UNAVAILABLE {
                Error::Offline
            } else {
                Error::PermissionDenied
            }
        })?;
        if scope != self.scope || subject != self.subject {
            return Err(Error::PermissionDenied);
        }
        self.check_local_copy().map_err(|_| Error::Offline)
    }
}

#[derive(Clone)]
struct SocketFrames {
    socket: Arc<Mutex<WebSocket>>,
    access: Arc<Access>,
    deadline: Instant,
}

impl OrderedFrames for SocketFrames {
    async fn send(&self, frame: Vec<u8>) -> Result<(), Error> {
        self.check()?;
        timeout_at(self.deadline, async {
            self.access.recheck().await?;
            self.check()?;
            self.socket
                .lock()
                .await
                .send(Message::Binary(frame.into()))
                .await
                .map_err(|_| Error::Offline)
        })
        .await
        .map_err(|_| Error::Cancelled)?
    }

    async fn receive(&self, max_bytes: usize) -> Result<Vec<u8>, Error> {
        self.check()?;
        timeout_at(self.deadline, async {
            self.access.recheck().await?;
            loop {
                match self.socket.lock().await.recv().await {
                    Some(Ok(Message::Binary(frame))) => {
                        self.access.recheck().await?;
                        if frame.len() > max_bytes {
                            return Err(Error::SyncFrameTooLarge);
                        }
                        return Ok(frame.to_vec());
                    }
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                    Some(Ok(Message::Text(_))) => {
                        return Err(Error::InvalidSyncFrame("expected a binary frame".into()));
                    }
                    Some(Err(error)) => {
                        return Err(error.into_inner().downcast::<tungstenite::Error>().map_or(
                            Error::Offline,
                            |error| match *error {
                                // A lost connection, not a malformed frame.
                                tungstenite::Error::Protocol(
                                    ProtocolError::ResetWithoutClosingHandshake,
                                ) => Error::Offline,
                                tungstenite::Error::Capacity(_) => Error::SyncFrameTooLarge,
                                tungstenite::Error::Protocol(_) | tungstenite::Error::Utf8(_) => {
                                    Error::InvalidSyncFrame("invalid WebSocket frame".into())
                                }
                                _ => Error::Offline,
                            },
                        ));
                    }
                    _ => return Err(Error::Offline),
                }
            }
        })
        .await
        .map_err(|_| Error::Cancelled)?
    }

    fn check(&self) -> Result<(), Error> {
        if Instant::now() >= self.deadline {
            return Err(Error::Cancelled);
        }
        Ok(())
    }
}

async fn serve(
    socket: WebSocket,
    access: Arc<Access>,
    fs: Arc<FileSystem<EndpointId>>,
    mode: Mode,
    path: Option<String>,
    (checkpoints, checkpoint): (MetadataCheckpoints, Option<Uuid>),
) {
    // This alias identifies the connection to offs, not a Device or an advertised provider.
    let peer = EndpointId::from_bytes(&[0; 32]).expect("valid browser connection alias");
    let deadline = Instant::now() + data_node::sync_limits::SESSION_TIMEOUT;
    let frames = SocketFrames {
        socket: Arc::new(Mutex::new(socket)),
        access,
        deadline,
    };
    let control = OperationControl::new({
        let access = Arc::clone(&frames.access);
        let fs = Arc::clone(&fs);
        move |_, operation| {
            let access = Arc::clone(&access);
            let fs = Arc::clone(&fs);
            Box::pin(async move {
                matches!(
                    (mode, &operation),
                    (
                        Mode::Metadata,
                        RemoteOperation::ImportSnapshots | RemoteOperation::ExportSnapshots
                    ) | (Mode::Upload, RemoteOperation::PublishContent { .. })
                        | (Mode::Download, RemoteOperation::Session { .. })
                ) && access.recheck().await.is_ok()
                    && filesystem_residency::allows(&fs, &operation).await
            })
        }
    });
    let exchange = async {
        timeout_at(deadline, frames.access.recheck())
            .await
            .map_err(|_| Error::Cancelled)??;
        let (retry_token, mut changes) = if matches!(mode, Mode::Metadata) {
            let cached = match checkpoint {
                Some(token) => checkpoints.take(token, &frames.access, &fs).await,
                None => None,
            };
            match cached {
                Some(changes) => (checkpoint, Some(changes)),
                None => (None, Some(fs.content_changes().await?)),
            }
        } else {
            (None, None)
        };
        let operation: FileFuture<'_, Result<(), Error>> = match (mode, path.as_deref()) {
            (Mode::Metadata, None) => Box::pin(exchange_ordered_metadata_selected(
                &fs,
                peer,
                frames.clone(),
                control.clone(),
                ofdb_kv::SyncRole::Responder,
                data_node::sync_limits::kv_sync_config(),
                changes.as_mut(),
            )),
            (Mode::Upload, Some(path)) => Box::pin(fetch_ordered_file(
                &fs,
                path,
                peer,
                frames.clone(),
                control.clone(),
            )),
            (Mode::Download, Some(path)) => Box::pin(serve_ordered_file(
                &fs,
                path,
                peer,
                frames.clone(),
                control.clone(),
            )),
            _ => return Err(Error::InvalidPath),
        };
        if let Err(error) = operation.await {
            if matches!(
                error,
                Error::Offline | Error::Cancelled | Error::Metadata(_)
            ) && let (Some(token), Some(changes)) = (retry_token, changes)
            {
                checkpoints
                    .insert(token, &frames.access, &fs, changes)
                    .await;
            }
            return Err(error);
        }
        match mode {
            Mode::Metadata => {
                let changes = changes.expect("metadata exchange has a checkpoint");
                let token = Uuid::now_v7();
                checkpoints
                    .insert(token, &frames.access, &fs, changes)
                    .await;
                frames.send(token.to_string().into_bytes()).await?;
            }
            Mode::Upload => frames.send(DONE.to_vec()).await?,
            Mode::Download => {
                if frames.receive(DONE.len()).await? != DONE {
                    return Err(Error::InvalidSyncFrame(
                        "expected download acknowledgement".into(),
                    ));
                }
            }
        }
        Ok(())
    };
    tokio::pin!(exchange);
    tokio::select! {
        biased;
        () = sleep_until(deadline) => {
            control.cancel();
            // An owner mutation that already passed admission must be allowed to finish.
            let _ = exchange.await;
        }
        result = &mut exchange => {
            let (code, reason) = match result {
                Ok(()) => (close_code::NORMAL, String::new()),
                Err(Error::PermissionDenied) => (close_code::POLICY, "File System access denied".into()),
                Err(Error::ContentIntegrity) => (close_code::INVALID, "content digest mismatch".into()),
                Err(Error::SyncValidation(_)) => (close_code::INVALID, "File System validation failed".into()),
                Err(Error::InvalidSyncFrame(_)) => (close_code::PROTOCOL, "invalid File System sync frame".into()),
                Err(Error::SyncFrameTooLarge | Error::SyncSessionTooLarge { .. }
                    | Error::SyncCapacity { .. } | Error::ContentTooLarge) =>
                    (close_code::SIZE, "File System sync capacity exceeded".into()),
                Err(_) => return,
            };
            let _ = timeout_at(deadline, async {
                frames.socket.lock().await.send(Message::Close(Some(CloseFrame {
                    code, reason: reason.into(),
                }))).await
            }).await;
        }
    }
}
