use std::{io, sync::Arc, time::Duration};

use file_system::{
    Error, FileFuture, FileSystem, FileSystemId, OperationControl, OrderedFrames, RemoteOperation,
};
use iroh::EndpointId;
use of_model::id::Id;
use ofdb_sql::{
    Database, SessionConfig, SyncRole, SyncTransport,
    history::{HistoryPublication, SyncError},
};
use storage_service::{
    ResourceOwner, database_runtime::DatabaseRuntime,
    scoped_file_system::CONTENT_UNAVAILABLE_PREFIX,
};
use tokio::{
    sync::mpsc,
    time::{Instant, sleep_until, timeout, timeout_at},
};
use uuid::Uuid;

use super::{
    api::{Done, Failure, Open, Session, residency},
    checkpoints::Holder,
    proto::{FromNode, to_node},
    statements,
    store::ResourceStore,
    wire::{Inbound, NodeWire},
};
use crate::{
    filesystem_residency,
    sync_limits::{SESSION_TIMEOUT, kv_sync_config},
};

const OPEN_TIMEOUT: Duration = Duration::from_secs(15);
const DONE: [u8; 1] = [0];
const MAX_SQL_FRAME: usize = 1024 * 1024;
const MAX_READ_ROWS: usize = 65_536;
const MAX_READ_BYTES: usize = 8 * 1024 * 1024;

/// Serves one session stream until its result is sent.
pub(super) async fn serve(
    store: Arc<ResourceStore>,
    mut inbound: Inbound,
    to_storage: mpsc::Sender<FromNode>,
) {
    use super::proto::from_node::Kind;
    use futures::StreamExt;

    let Ok(Some(Ok(first))) = timeout(OPEN_TIMEOUT, inbound.next()).await else {
        return;
    };
    let (wire, split) = NodeWire::new(inbound, to_storage);
    let session = async {
        let result = match first.kind {
            Some(to_node::Kind::Open(open)) => match serde_json::from_slice::<Open>(&open) {
                Ok(open) => Box::pin(run(&store, open, &wire)).await,
                Err(_) => Err(Failure::Malformed),
            },
            _ => Err(Failure::Malformed),
        };
        let encode = "session results encode as JSON";
        let _ = wire
            .message(match result {
                Ok(done) => Kind::Done(serde_json::to_vec(&done).expect(encode)),
                Err(failure) => Kind::Failed(serde_json::to_vec(&failure).expect(encode)),
            })
            .await;
    };
    tokio::pin!(session);
    // An apply that passed its check finishes even if Storage closes the stream.
    tokio::select! {
        () = &mut session => {}
        () = split => session.await,
    }
}

/// Refuses a session unless Storage allowed its operations.
const fn permit(open: &Open, (reads, writes): (bool, bool)) -> Result<(), Failure> {
    if (reads && !open.read) || (writes && !open.write) {
        return Err(Failure::Denied);
    }
    Ok(())
}

async fn run(store: &ResourceStore, open: Open, wire: &NodeWire) -> Result<Done, Failure> {
    permit(&open, open.session.needs())?;
    let access = Access {
        wire: wire.clone(),
        read: open.read,
        write: open.write,
    };
    match open.session {
        Session::FileMetadata { .. }
        | Session::FileUpload { .. }
        | Session::FileDownload { .. } => files(store, open, access).await,
        Session::SetResidency(_) => set_residency(store, open, access).await,
        _ => timeout(SESSION_TIMEOUT, sql(store, open, access))
            .await
            .map_err(|_elapsed| Failure::Unavailable)?,
    }
}

/// The operations that Storage allowed, checked at each use.
#[derive(Clone)]
struct Access {
    wire: NodeWire,
    read: bool,
    write: bool,
}

impl Access {
    /// Every frame to Storage discloses Resource content or state.
    async fn send(&self, frame: Vec<u8>) -> io::Result<()> {
        if !self.read {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.wire.send(frame).await
    }

    async fn check(&self, writes: bool) -> io::Result<()> {
        if writes && !self.write {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.wire.check().await
    }

    async fn check_apply(&self) -> Result<(), String> {
        self.check(true).await.map_err(|error| error.to_string())
    }

    async fn ready(&self) -> Result<(), Failure> {
        self.wire
            .message(super::proto::from_node::Kind::Ready(()))
            .await
            .map_err(|_| Failure::Unavailable)
    }
}

impl SyncTransport for Access {
    type Error = io::Error;

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        let frame = self.wire.receive().await?;
        if frame.len() > MAX_SQL_FRAME {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "SQL sync frame exceeds protocol limit",
            ));
        }
        Ok(frame)
    }

    async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        Self::send(self, frame).await
    }
}

fn sql_failure<E: std::fmt::Display>(error: SyncError<E>) -> Failure {
    match error {
        SyncError::DestinationHasHistory => Failure::DestinationHasHistory,
        SyncError::DestinationChanged => Failure::DestinationChanged,
        SyncError::PublicationAlreadyUsed => Failure::PublicationAlreadyUsed,
        SyncError::PreApply(_) => Failure::Denied,
        error => {
            log::debug!("SQL session failed: {error}");
            Failure::Malformed
        }
    }
}

/// Failures of a session that exchanges no history frames.
const fn receipt_failure<E>(error: &SyncError<E>) -> Failure {
    match error {
        SyncError::PublicationAlreadyUsed => Failure::PublicationAlreadyUsed,
        SyncError::DestinationHasHistory => Failure::DestinationHasHistory,
        SyncError::PreApply(_) => Failure::Denied,
        _ => Failure::Unavailable,
    }
}

async fn sql(store: &ResourceStore, open: Open, mut access: Access) -> Result<Done, Failure> {
    let databases = store.databases().map_err(|_| Failure::Unavailable)?;
    if let Session::SqlExecute(statements) = open.session {
        let batch = statements::parse(statements).await?;
        if (batch.reads && !open.read) || (batch.writes && !open.write) {
            return Err(Failure::Denied);
        }
        return execute(databases, &open.owner, open.id, batch, access).await;
    }
    let database = match open.session {
        Session::SqlReceipt(_) | Session::SqlSettle(_) => {
            databases.open_existing_for_receipt(&open.owner, open.id)
        }
        Session::SqlPull { .. } | Session::SqlPublish(_) => {
            databases.open_existing_for_pull(&open.owner, open.id)
        }
        _ => databases.open_existing(&open.owner, open.id),
    }
    .ok()
    .flatten()
    .ok_or(Failure::Unavailable)?;
    if matches!(open.session, Session::SqlFirstUpload) {
        database
            .history_session()
            .admit_first_upload(|| access.check_apply())
            .await
            .map_err(|error| receipt_failure(&error))?;
    }
    access.ready().await?;
    let config = SessionConfig::default();
    match open.session {
        Session::SqlExchange => {
            let check = access.clone();
            database
                .history_session()
                .exchange(&mut access, &config, SyncRole::Responder, || {
                    check.check_apply()
                })
                .await
                .map_err(sql_failure)?;
            Ok(Done::Finished)
        }
        Session::SqlPull { since } => {
            let (_, revision, watermark) = database
                .history_session()
                .serve_pull(&mut access, &config, since.as_deref())
                .await
                .map_err(sql_failure)?;
            Ok(Done::Pulled {
                revision,
                watermark,
            })
        }
        Session::SqlFirstUpload => publish(&database, access, None).await,
        Session::SqlPublish(publication) => publish(&database, access, Some(publication)).await,
        Session::SqlReceipt(publication) => database
            .history_session()
            .publication_receipt(publication)
            .await
            .map(Done::Receipt)
            .map_err(|error| receipt_failure(&error)),
        Session::SqlSettle(publication) => database
            .history_session()
            .resolve_publication(publication, || access.check_apply())
            .await
            .map(Done::Receipt)
            .map_err(|error| receipt_failure(&error)),
        _ => Err(Failure::Malformed),
    }
}

#[allow(
    clippy::significant_drop_tightening,
    reason = "the transaction stays open until the response fits its limits"
)]
async fn execute(
    databases: &DatabaseRuntime,
    owner: &ResourceOwner,
    id: Id,
    batch: statements::Batch,
    access: Access,
) -> Result<Done, Failure> {
    let local = || {
        databases
            .require_local_copy(owner, id)
            .map_err(|error| fenced(&error))
    };
    let database = databases
        .open_existing(owner, id)
        .map_err(|error| fenced(&error))?
        .ok_or(Failure::NotFound)?;
    // Storage answers over the network, so no transaction can be open.
    access
        .check(batch.writes)
        .await
        .map_err(|_| Failure::Denied)?;
    let client = database.client();
    let mut transaction = client.transaction().await.map_err(statements::failure)?;
    transaction
        .set_read_limits(MAX_READ_ROWS, MAX_READ_BYTES)
        .await
        .map_err(|_| Failure::Unavailable)?;
    local()?;
    let results = transaction
        .execute(batch.statements)
        .await
        .map_err(statements::failure)?;
    let response = statements::response(results)?;
    local()?;
    transaction.commit().await.map_err(statements::failure)?;
    Ok(Done::Executed(response))
}

async fn publish(
    database: &Database,
    mut access: Access,
    publication: Option<HistoryPublication>,
) -> Result<Done, Failure> {
    let check = access.clone();
    let before = database.change_watermark().ok().flatten();
    let receipt = database
        .history_session()
        .receive_publication(
            &mut access,
            &SessionConfig::default(),
            publication,
            || check.check_apply(),
            || check.check_apply(),
        )
        .await
        .map_err(sql_failure)?;
    let watermark = published_watermark(
        before.as_deref(),
        database.change_watermark().ok().flatten(),
    );
    Ok(Done::Published { receipt, watermark })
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

fn fenced(error: &io::Error) -> Failure {
    if error.kind() == io::ErrorKind::PermissionDenied {
        Failure::Fenced
    } else {
        Failure::Unavailable
    }
}

fn file_system_id(open: &Open) -> Result<FileSystemId, Failure> {
    FileSystemId::parse(&open.id.to_string()).map_err(|_| Failure::NotFound)
}

struct ResidencyFailure(Failure);

impl From<String> for ResidencyFailure {
    fn from(error: String) -> Self {
        log::warn!("File System Residency update failed: {error}");
        Self(if error.starts_with(CONTENT_UNAVAILABLE_PREFIX) {
            Failure::Unavailable
        } else {
            Failure::Failed
        })
    }
}

async fn set_residency(store: &ResourceStore, open: Open, access: Access) -> Result<Done, Failure> {
    let id = file_system_id(&open)?;
    let files = store.files().map_err(|_| Failure::Unavailable)?;
    let Session::SetResidency(mode) = open.session else {
        return Err(Failure::Malformed);
    };
    let local = || {
        files
            .require_local_copy(&open.owner, id)
            .map_err(|_| Failure::Fenced)
    };
    local()?;
    access.ready().await?;
    files
        .set_resource_residency_checked(&open.owner, id, residency(mode), || async {
            access
                .check(true)
                .await
                .map_err(|_| ResidencyFailure(Failure::Denied))?;
            local().map_err(ResidencyFailure)
        })
        .await
        .map_err(|error| error.0)?;
    Ok(Done::Finished)
}

#[derive(Clone)]
struct Frames {
    access: Access,
    /// Fails after the local copy is fenced.
    local: Arc<dyn Fn() -> bool + Send + Sync>,
    deadline: Instant,
}

impl OrderedFrames for Frames {
    async fn send(&self, frame: Vec<u8>) -> Result<(), Error> {
        self.check()?;
        timeout_at(self.deadline, self.access.send(frame))
            .await
            .map_err(|_| Error::Cancelled)?
            .map_err(frame_error)
    }

    async fn receive(&self, max_bytes: usize) -> Result<Vec<u8>, Error> {
        self.check()?;
        let frame = timeout_at(self.deadline, self.access.wire.receive())
            .await
            .map_err(|_| Error::Cancelled)?
            .map_err(frame_error)?;
        self.check()?;
        if frame.len() > max_bytes {
            return Err(Error::SyncFrameTooLarge);
        }
        Ok(frame)
    }

    fn check(&self) -> Result<(), Error> {
        if Instant::now() >= self.deadline {
            return Err(Error::Cancelled);
        }
        if !self.access.wire.is_open() || !(self.local)() {
            return Err(Error::Offline);
        }
        Ok(())
    }
}

#[allow(clippy::needless_pass_by_value, reason = "used by map_err")]
fn frame_error(error: io::Error) -> Error {
    if error.kind() == io::ErrorKind::PermissionDenied {
        Error::PermissionDenied
    } else {
        Error::Offline
    }
}

fn file_failure(error: &Error) -> Failure {
    match error {
        Error::PermissionDenied => Failure::Denied,
        Error::ContentIntegrity => Failure::ContentMismatch,
        Error::SyncValidation(_) => Failure::Invalid,
        Error::InvalidSyncFrame(_) => Failure::Malformed,
        Error::SyncFrameTooLarge
        | Error::SyncSessionTooLarge { .. }
        | Error::SyncCapacity { .. }
        | Error::ContentTooLarge => Failure::TooLarge,
        error => {
            log::debug!("File System session failed: {error}");
            Failure::Unavailable
        }
    }
}

async fn files(store: &ResourceStore, open: Open, access: Access) -> Result<Done, Failure> {
    let id = file_system_id(&open)?;
    let files = store.files().map_err(|_| Failure::Unavailable)?;
    let local: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new({
        let files = Arc::clone(files);
        let owner = open.owner.clone();
        move || files.require_local_copy(&owner, id).is_ok()
    });
    if !local() {
        return Err(Failure::Unavailable);
    }
    let fs = files
        .open_resource(&open.owner, id)
        .await
        .map_err(|_| Failure::Unavailable)?;
    access.ready().await?;
    let deadline = Instant::now() + SESSION_TIMEOUT;
    let control = control(&fs, &open.session, &access);
    let frames = Frames {
        access,
        local,
        deadline,
    };
    let exchange = exchange_files(store, &fs, &open, id, &frames, &control);
    tokio::pin!(exchange);
    tokio::select! {
        biased;
        () = sleep_until(deadline) => {
            control.cancel();
            // An owner mutation that already passed admission must be allowed to finish.
            exchange.await
        }
        result = &mut exchange => result,
    }
    .map(|()| Done::Finished)
    .map_err(|error| file_failure(&error))
}

#[derive(Clone, Copy)]
enum Transfer {
    Metadata,
    Upload,
    Download,
}

/// Allows the operations of this transfer only, after Storage checks the User again.
fn control(
    fs: &Arc<FileSystem<EndpointId>>,
    session: &Session,
    access: &Access,
) -> OperationControl<EndpointId> {
    let transfer = match session {
        Session::FileUpload { .. } => Transfer::Upload,
        Session::FileDownload { .. } => Transfer::Download,
        _ => Transfer::Metadata,
    };
    let fs = Arc::clone(fs);
    let access = access.clone();
    OperationControl::new(move |_, operation| {
        let fs = Arc::clone(&fs);
        let access = access.clone();
        Box::pin(async move {
            let writes = match (transfer, &operation) {
                (Transfer::Metadata, RemoteOperation::ImportSnapshots)
                | (Transfer::Upload, RemoteOperation::PublishContent { .. }) => true,
                (Transfer::Metadata, RemoteOperation::ExportSnapshots)
                | (Transfer::Download, RemoteOperation::Session { .. }) => false,
                _ => return false,
            };
            access.check(writes).await.is_ok()
                && filesystem_residency::allows(&fs, &operation).await
        })
    })
}

async fn exchange_files(
    store: &ResourceStore,
    fs: &Arc<FileSystem<EndpointId>>,
    open: &Open,
    id: FileSystemId,
    frames: &Frames,
    control: &OperationControl<EndpointId>,
) -> Result<(), Error> {
    // This alias identifies the session to the File System, not a Device or a provider.
    let peer = EndpointId::from_bytes(&[0; 32]).expect("valid session alias");
    let transfer: FileFuture<'_, Result<(), file_system::SyncError>> = match &open.session {
        Session::FileMetadata { caller, checkpoint } => {
            let holder = Holder {
                owner: open.owner.clone(),
                caller: caller.clone(),
                id,
            };
            return metadata(store, fs, holder, *checkpoint, peer, frames, control).await;
        }
        Session::FileUpload { path } => {
            Box::pin(fs.fetch_file(path, peer, frames.clone(), control.clone()))
        }
        Session::FileDownload { path } => {
            Box::pin(fs.serve_file(path, peer, frames.clone(), control.clone()))
        }
        _ => return Err(Error::InvalidPath),
    };
    transfer.await.map_err(file_system::SyncError::into_cause)?;
    if matches!(open.session, Session::FileUpload { .. }) {
        return frames.send(DONE.to_vec()).await;
    }
    if frames.receive(DONE.len()).await? != DONE {
        return Err(Error::InvalidSyncFrame(
            "expected download acknowledgement".into(),
        ));
    }
    Ok(())
}

async fn metadata(
    store: &ResourceStore,
    fs: &Arc<FileSystem<EndpointId>>,
    holder: Holder,
    checkpoint: Option<Uuid>,
    peer: EndpointId,
    frames: &Frames,
    control: &OperationControl<EndpointId>,
) -> Result<(), Error> {
    let cached = match checkpoint {
        Some(token) => store
            .checkpoints
            .take(token, &holder, fs)
            .await
            .map(|changes| (token, changes)),
        None => None,
    };
    let (retry, mut changes) = match cached {
        Some((token, changes)) => (Some(token), changes),
        None => (
            None,
            fs.content_changes()
                .await
                .map_err(file_system::SyncError::into_cause)?,
        ),
    };
    let exchanged = Box::pin(fs.exchange_metadata(
        peer,
        frames.clone(),
        control.clone(),
        ofdb_kv::SyncRole::Responder,
        kv_sync_config(),
        Some(&mut changes),
    ))
    .await
    .map_err(file_system::SyncError::into_cause);
    if let Err(error) = exchanged {
        if let Some(token) = retry
            && matches!(
                error,
                Error::Offline | Error::Cancelled | Error::Metadata(_)
            )
        {
            store.checkpoints.insert(token, holder, fs, changes).await;
        }
        return Err(error);
    }
    let token = Uuid::now_v7();
    store.checkpoints.insert(token, holder, fs, changes).await;
    frames.send(token.to_string().into_bytes()).await
}
