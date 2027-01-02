#![cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "browser transports stay on the calling thread"
    )
)]

use core::{
    convert::identity,
    fmt::{Debug, Display},
};

use serde::{Serialize, de::DeserializeOwned};
use tokio::sync::{broadcast, mpsc};

use ofdb_kv::{
    KvInvalidation, MAX_SYNC_FRAME_BYTES, SyncConfig, SyncError as HistoryError, SyncRole,
    SyncTransport, Value,
    history::{CandidateValidator, Continuation, LocalBindings, Message, Rejection},
};
use ofdb_platform::{BoxFuture, MaybeSend, MaybeSync};

use crate::{
    ContentChanges, Entry, Error, FileFuture, FileHandle, FileHandleId, FileMeta, FileOperation,
    FileResponse, FileServiceError, FileSessionService, FileSystem, OpenRequest, OperationControl,
    RemoteOperation, ScanPage, SessionRequest, SyncError,
    managed_copy::ManagedCopy,
    path::file,
    replica::{
        RETIREMENT_MARKER, RETIREMENT_PREFIX, Replica, ReplicaAccess, entry_key, parse_entry,
        revision_key,
    },
    retirement_history::validate_retirement_history,
};

// Leave room for the response fields within the ordered transport's frame limit.
const READ_LENGTH: u32 = 64 * 1024;

/// One dedicated, ordered, bidirectional connection to an authorized peer.
///
/// Clones share the connection. The host binds the peer to the connection and supplies one
/// connection per exchange or file session. `check` verifies that the connection is still
/// authorized; `OperationControl` separately admits metadata and content operations.
pub trait OrderedFrames: Clone + MaybeSend + MaybeSync + 'static {
    fn send(&self, frame: Vec<u8>) -> impl Future<Output = Result<(), Error>> + MaybeSend;
    /// Rejects frames above the caller's limit before copying them into a session buffer.
    fn receive(&self, max_bytes: usize)
    -> impl Future<Output = Result<Vec<u8>, Error>> + MaybeSend;
    /// Checks the current connection authorization.
    ///
    /// # Errors
    ///
    /// Returns an error if the connection is no longer authorized or usable.
    fn check(&self) -> Result<(), Error>;
}

#[derive(Clone)]
struct CheckedFrames<F>(F);

impl<F: OrderedFrames> CheckedFrames<F> {
    async fn send(&self, frame: Vec<u8>) -> Result<(), Error> {
        self.0.check()?;
        check_frame_size(&frame)?;
        self.0.send(frame).await
    }

    async fn receive(&self, max_bytes: usize) -> Result<Vec<u8>, Error> {
        self.0.check()?;
        let frame = self.0.receive(max_bytes).await?;
        self.0.check()?;
        if frame.len() > max_bytes {
            return Err(Error::SyncFrameTooLarge);
        }
        Ok(frame)
    }

    async fn send_value(&self, value: &(impl Serialize + MaybeSync)) -> Result<(), Error> {
        self.send(postcard::to_allocvec(value).map_err(|_error| invalid_frame())?)
            .await
    }

    async fn receive_value<T: DeserializeOwned>(&self) -> Result<T, Error> {
        let frame = self.receive(MAX_FILESYSTEM_SYNC_FRAME_SIZE).await?;
        let (value, rest) = postcard::take_from_bytes(&frame).map_err(|_error| invalid_frame())?;
        if !rest.is_empty() {
            return Err(invalid_frame());
        }
        Ok(value)
    }
}

fn invalid_frame() -> Error {
    Error::InvalidSyncFrame("invalid file session frame".into())
}

#[derive(Clone)]
struct OrderedPeer<PeerId, F> {
    peer: PeerId,
    frames: CheckedFrames<F>,
}

impl<PeerId, F> OrderedPeer<PeerId, F> {
    const fn new(peer: PeerId, frames: F) -> Self {
        Self {
            peer,
            frames: CheckedFrames(frames),
        }
    }
}

impl<PeerId, F> FileSessionService<PeerId> for OrderedPeer<PeerId, F>
where
    PeerId: Clone + Eq + Serialize + MaybeSend + MaybeSync,
    F: OrderedFrames,
{
    type Error = Error;
    fn peers(&self) -> Vec<PeerId> {
        vec![self.peer.clone()]
    }

    type Handle = ReadHandle<F>;

    async fn open(&self, peer: PeerId, request: OpenRequest) -> Result<Self::Handle, Error> {
        if peer != self.peer {
            return Err(Error::NoReachableProvider);
        }
        self.frames
            .send_value(&FileOperation::Open(request))
            .await?;
        match self.frames.receive_value::<FileResponse<String>>().await? {
            FileResponse::Opened { handle, .. } => Ok(ReadHandle {
                handle,
                frames: self.frames.clone(),
            }),
            FileResponse::Error(_) => Err(Error::Offline),
            _ => Err(invalid_frame()),
        }
    }

    fn subscribe_file_sessions(&self) -> broadcast::Receiver<SessionRequest<PeerId>> {
        broadcast::channel(1).1
    }
}

struct ReadHandle<F> {
    handle: FileHandleId,
    frames: CheckedFrames<F>,
}

impl<PeerId, F: OrderedFrames> FileHandle<PeerId> for ReadHandle<F> {
    type Error = Error;

    fn read(&mut self, offset: u64, length: u32) -> FileFuture<'_, Result<bytes::Bytes, Error>> {
        Box::pin(async move {
            let length = length.min(READ_LENGTH);
            self.frames
                .send_value(&FileOperation::Read {
                    handle: self.handle.clone(),
                    offset,
                    length,
                })
                .await?;
            match self.frames.receive_value::<FileResponse<String>>().await? {
                FileResponse::ReadChunk(bytes) if bytes.len() <= length as usize => {
                    match self.frames.receive_value::<FileResponse<String>>().await? {
                        FileResponse::ReadEnd => Ok(bytes),
                        _ => Err(invalid_frame()),
                    }
                }
                FileResponse::Error(_) => Err(Error::Offline),
                _ => Err(invalid_frame()),
            }
        })
    }

    fn write(&mut self, _: u64, _: bytes::Bytes) -> FileFuture<'_, Result<u32, Error>> {
        Box::pin(async { Err(Error::PermissionDenied) })
    }

    fn scan(
        &mut self,
        _: Option<String>,
        _: u32,
    ) -> FileFuture<'_, Result<ScanPage<PeerId>, Error>> {
        Box::pin(async { Err(Error::PermissionDenied) })
    }

    fn close(self: Box<Self>) -> FileFuture<'static, Result<(), Error>> {
        Box::pin(async move {
            self.frames
                .send_value(&FileOperation::Close {
                    handle: self.handle,
                })
                .await?;
            match self.frames.receive_value::<FileResponse<String>>().await? {
                FileResponse::Closed => Ok(()),
                _ => Err(invalid_frame()),
            }
        })
    }
}

const fn check_frame_size(frame: &[u8]) -> Result<(), Error> {
    if frame.len() > MAX_FILESYSTEM_SYNC_FRAME_SIZE {
        return Err(Error::SyncFrameTooLarge);
    }
    Ok(())
}

pub const MAX_FILESYSTEM_SYNC_FRAME_SIZE: usize = MAX_SYNC_FRAME_BYTES;

struct MetadataFrames<'a, PeerId, F> {
    config: SyncConfig,
    owner: &'a ManagedCopy,
    peer: PeerId,
    frames: F,
    control: &'a OperationControl<PeerId>,
    continuation: Option<&'a mut Continuation>,
}

impl<PeerId, F> SyncTransport for MetadataFrames<'_, PeerId, F>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + MaybeSend + MaybeSync + 'static,
    F: OrderedFrames,
{
    type Error = Error;

    fn continuation(&mut self) -> Option<&mut Continuation> {
        self.continuation.as_deref_mut()
    }

    async fn send(&mut self, frame: Vec<u8>) -> Result<(), Error> {
        self.owner
            .wait(self.control.wait(async {
                self.control
                    .admit(self.peer.clone(), RemoteOperation::ExportSnapshots)
                    .await?;
                CheckedFrames(self.frames.clone()).send(frame).await
            }))
            .await??
    }

    async fn receive(&mut self) -> Result<Vec<u8>, Error> {
        self.owner
            .wait(
                self.control
                    .wait(CheckedFrames(self.frames.clone()).receive(self.config.max_frame_bytes)),
            )
            .await??
    }

    fn validate_batch(&self, message: &Message) -> Result<(), Error> {
        validate_retirement_history(message)
    }
}

struct ValidateMetadata<'a, 'fs, PeerId>(&'a ReplicaAccess<'fs, PeerId>)
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static;

impl<PeerId> CandidateValidator for ValidateMetadata<'_, '_, PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + MaybeSend + MaybeSync + 'static,
{
    fn validate<'a>(
        &'a self,
        candidates: Vec<(String, Option<Value>)>,
        bindings: &'a mut dyn LocalBindings,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            for (key, candidate) in candidates {
                if let Some(retired) = key.strip_prefix(RETIREMENT_PREFIX) {
                    file(retired).map_err(|error| format!("{key}: {error}"))?;
                    if retired.ends_with("/.offs-conflict") || candidate != Some(RETIREMENT_MARKER)
                    {
                        return Err(format!("{key}: retirement marker must be permanent"));
                    }
                    continue;
                }
                file(entry_key(&key).0).map_err(|error| format!("{key}: {error}"))?;
                let Some(value) = candidate else { continue };
                let meta = parse_entry(&key, value, self.0.valid_provider)
                    .map_err(|error| error.to_string())?
                    .meta;
                if let Some(digest) = meta.content_digest {
                    let revision = revision_key(meta.file_id, meta.revision);
                    if !bindings
                        .bind(&revision, &digest)
                        .await
                        .map_err(|error| error.to_string())?
                    {
                        return Err(format!("{key}: conflicting Content Revision digest"));
                    }
                    self.0
                        .verify_metadata_content(meta.file_id, meta.revision, digest)
                        .await
                        .map_err(|error| format!("{key}: {error}"))?;
                }
            }
            Ok(())
        })
    }
}

impl<PeerId> FileSystem<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + MaybeSend + MaybeSync + 'static,
{
    /// Reconciles both peers' pending metadata changes through the checked KV history protocol
    /// on a dedicated connection. Discard the connection on failure.
    ///
    /// Without `changes`, the comparison is broad.
    /// A missing checkpoint, gap, or failed exchange requires broad reconciliation.
    /// A retained checkpoint can resume at a verified range. Use a separate checkpoint
    /// for content selection.
    ///
    /// Each batch commits after `control` admits it. Batches that committed before a failure
    /// stay committed.
    ///
    /// # Errors
    ///
    /// Returns an error for a foreign checkpoint, denial, cancellation, invalid frames, or
    /// storage failure.
    pub async fn exchange_metadata<F: OrderedFrames>(
        &self,
        peer: PeerId,
        frames: F,
        control: OperationControl<PeerId>,
        role: SyncRole,
        config: SyncConfig,
        changes: Option<&mut ContentChanges>,
    ) -> Result<(), SyncError> {
        let replica = self.sync_replica()?;
        let control = self.sync_control(control);
        Ok(exchange_metadata(&replica, peer, frames, control, role, config, changes).await?)
    }

    /// Fetches the current revision from this exact authorized connection if it is not stored
    /// locally. The connection peer need not appear in the entry's provider metadata.
    ///
    /// # Errors
    ///
    /// Returns an error for a missing or stale revision, denial, or transport or storage
    /// failures.
    pub async fn fetch_file<F: OrderedFrames>(
        &self,
        path: &str,
        peer: PeerId,
        frames: F,
        control: OperationControl<PeerId>,
    ) -> Result<(), SyncError> {
        frames.check()?;
        Ok(self
            .file_sessions(OrderedPeer::new(peer.clone(), frames), control)
            .fetch_revision(path, Some(peer))
            .await?)
    }

    /// Serves one read-only, revision-bound session for the specified path.
    ///
    /// # Errors
    ///
    /// Returns an error for denied or invalid operations, cancellation, or transport or
    /// storage failures.
    pub async fn serve_file<F: OrderedFrames>(
        &self,
        path: &str,
        peer: PeerId,
        frames: F,
        control: OperationControl<PeerId>,
    ) -> Result<(), SyncError>
    where
        PeerId: Display,
    {
        Ok(serve_file(self, path, peer, frames, control).await?)
    }
}

#[allow(clippy::too_many_lines, reason = "one checked metadata exchange")]
async fn exchange_metadata<PeerId, F>(
    fs: &Replica<PeerId>,
    peer: PeerId,
    frames: F,
    control: OperationControl<PeerId>,
    role: SyncRole,
    mut config: SyncConfig,
    changes: Option<&mut ContentChanges>,
) -> Result<(), Error>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + MaybeSend + MaybeSync + 'static,
    F: OrderedFrames,
{
    frames.check()?;
    config.max_frame_bytes = config.max_frame_bytes.min(MAX_FILESYSTEM_SYNC_FRAME_SIZE);
    let access = fs.owner.wait(control.wait(fs.access())).await???;
    let (mut checkpoint, invalidations) = if let Some(changes) = changes {
        #[cfg(target_arch = "wasm32")]
        access
            .database()
            .refresh_commit_hints()
            .await
            .map_err(|error| Error::Metadata(error.to_string()))?;
        let (work, invalidations) = changes.begin_metadata(fs, access.database())?;
        (Some((changes, work)), invalidations)
    } else {
        (None, vec![KvInvalidation::All])
    };
    let mut transport = MetadataFrames {
        config,
        owner: &fs.owner,
        peer: peer.clone(),
        frames: frames.clone(),
        control: &control,
        continuation: checkpoint
            .as_mut()
            .map(|(changes, _)| changes.metadata_continuation()),
    };
    let validate = ValidateMetadata(&access);
    access
        .database()
        .exchange_history_validated(
            &mut transport,
            role,
            config,
            &invalidations,
            || async {
                fs.owner
                    .wait(control.admit(peer.clone(), RemoteOperation::ImportSnapshots))
                    .await
                    .and_then(identity)
                    .and_then(|()| frames.check())
                    .map_err(|error| error.to_string())
            },
            (
                || async {
                    fs.owner
                        .wait(control.wait(fs.owner.execution.lock()))
                        .await?
                },
                Some(&validate),
            ),
        )
        .await
        .map_err(|error| match error {
            HistoryError::Transport(error) | HistoryError::BatchRejected(error) => error,
            HistoryError::FrameTooLarge => Error::SyncFrameTooLarge,
            // The peer does not say which limit it reached.
            HistoryError::Rejected(Rejection::Capacity) => Error::SyncCapacity {
                item: "peer capacity",
                max: 0,
            },
            HistoryError::SessionTooLarge { size, max } => Error::SyncSessionTooLarge { size, max },
            HistoryError::PreApply(_) if control.is_cancelled() => Error::Cancelled,
            HistoryError::PreApply(_) | HistoryError::Rejected(Rejection::Access) => {
                Error::PermissionDenied
            }
            HistoryError::Capacity { item, max } => Error::SyncCapacity { item, max },
            HistoryError::Interrupted | HistoryError::Rejected(Rejection::Interrupted) => {
                Error::Offline
            }
            HistoryError::Rejected(Rejection::Validation) => {
                Error::SyncValidation(error.to_string())
            }
            HistoryError::Rejected(Rejection::Storage) => Error::Metadata(error.to_string()),
            HistoryError::Validation(reason) => Error::SyncValidation(reason),
            HistoryError::Storage(reason) => Error::Metadata(reason),
            _ => Error::InvalidSyncFrame(error.to_string()),
        })?;
    drop(access);
    frames.check()?;
    if let Some((changes, work)) = checkpoint {
        changes.finish_metadata(&work);
    }
    Ok(())
}

async fn serve_file<PeerId, F>(
    fs: &FileSystem<PeerId>,
    path: &str,
    peer: PeerId,
    frames: F,
    control: OperationControl<PeerId>,
) -> Result<(), Error>
where
    PeerId: Clone
        + Debug
        + Display
        + Ord
        + Serialize
        + DeserializeOwned
        + MaybeSend
        + MaybeSync
        + 'static,
    F: OrderedFrames,
{
    let transport = OrderedPeer::new(peer.clone(), frames);
    let frames = &transport.frames;
    let mut sync = fs.file_sessions(transport.clone(), control);
    let mut opened = false;
    loop {
        let operation: FileOperation = sync.wait(frames.receive_value()).await??;
        let allowed = match &operation {
            FileOperation::Open(request) => {
                !opened && request.path == path && request.revision.is_some()
            }
            FileOperation::Read { length, .. } => opened && *length <= READ_LENGTH,
            FileOperation::Close { .. } => opened,
            _ => false,
        };
        if !allowed {
            sync.wait(frames.send_value(&FileResponse::<String>::Error(
                FileServiceError::PermissionDenied,
            )))
            .await??;
            return Err(Error::PermissionDenied);
        }
        let (response, mut responses) = mpsc::channel(2);
        sync.receive_session(peer.clone(), operation, response)
            .await?;
        while let Some(response) = responses.recv().await {
            let response = read_response(response)?;
            sync.wait(frames.send_value(&response)).await??;
            match response {
                FileResponse::Opened { .. } => opened = true,
                FileResponse::Closed => return Ok(()),
                FileResponse::Error(_) => return Err(Error::Offline),
                _ => {}
            }
        }
    }
}

fn read_response<PeerId: Display>(
    response: FileResponse<PeerId>,
) -> Result<FileResponse<String>, Error> {
    Ok(match response {
        FileResponse::Opened {
            handle,
            entry,
            revision,
        } => FileResponse::Opened {
            handle,
            entry: Entry {
                path: entry.path,
                meta: FileMeta {
                    file_id: entry.meta.file_id,
                    revision: entry.meta.revision,
                    content_digest: entry.meta.content_digest,
                    kind: entry.meta.kind,
                    providers: entry
                        .meta
                        .providers
                        .into_iter()
                        .map(|peer| peer.to_string())
                        .collect(),
                    local: entry.meta.local,
                    mode: entry.meta.mode,
                    owner: entry.meta.owner,
                    group: entry.meta.group,
                },
            },
            revision,
        },
        FileResponse::ReadChunk(bytes) => FileResponse::ReadChunk(bytes),
        FileResponse::ReadEnd => FileResponse::ReadEnd,
        FileResponse::Closed => FileResponse::Closed,
        FileResponse::Error(error) => FileResponse::Error(error),
        _ => return Err(invalid_frame()),
    })
}
