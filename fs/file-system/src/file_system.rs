#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::{
    fmt::{self, Debug},
    sync::Arc,
};

use ofdb_platform::{MaybeSend, MaybeSync};
use serde::{Serialize, de::DeserializeOwned};
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::{
    ContentAdapter, ContentChanges, ContentWork, Error, FileClient, FileOperations,
    FileSystemReadiness, OperationControl, Residency, SyncError,
    client::{Backend, Connection},
    memory,
    replica::Replica,
};

/// Provider identity of a File System that never synchronizes.
const LOCAL_PEER: &str = "local";

/// An open embedded root, or a connection to a remote File System.
///
/// This handle owns the lifecycle, Residency, change observation, and synchronization.
/// [`FileSystem::client`] creates handles for path operations.
///
/// Clones share one open root. [`FileSystem::close`] closes it for every clone, client, open
/// file, and transaction. Dropping the last of them also releases it. A root that was opened
/// twice stays open until both are closed.
///
/// It does not expose path operations:
/// ```compile_fail
/// async fn no_operations(files: &file_system::FileSystem<u8>) {
///     let _ = files.read("note").await;
/// }
/// ```
pub struct FileSystem<PeerId = Uuid>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    connection: Arc<Connection<PeerId>>,
}

impl<PeerId> Debug for FileSystem<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileSystem").finish_non_exhaustive()
    }
}

impl<PeerId> Clone for FileSystem<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    fn clone(&self) -> Self {
        Self {
            connection: Arc::clone(&self.connection),
        }
    }
}

impl FileSystem<String> {
    /// Opens or initializes a native root that cannot synchronize. It starts with Full
    /// Residency.
    ///
    /// # Errors
    ///
    /// Returns an error for storage, path, or lifecycle failures.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn open_local(root: impl AsRef<Path>) -> Result<Self, Error> {
        let replica = Replica::open(root, LOCAL_PEER.to_owned()).await?;
        Ok(Self::embedded(replica.local_only().full()))
    }

    /// Opens a browser root that cannot synchronize.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or lifecycle failures.
    #[cfg(all(target_arch = "wasm32", feature = "browser"))]
    pub async fn open_browser_local(root: String) -> Result<Self, Error> {
        let replica = Replica::open_browser(root, LOCAL_PEER.to_owned()).await?;
        Ok(Self::embedded(replica.local_only()))
    }

    /// Opens an empty File System that keeps its data in memory and cannot synchronize. It
    /// has Full Residency. Its data ends when it closes.
    #[must_use]
    pub fn in_memory() -> Self {
        let replica = Replica::new(memory::open(), LOCAL_PEER.to_owned());
        Self::embedded(replica.local_only().full())
    }
}

impl<PeerId> FileSystem<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + MaybeSend + MaybeSync + 'static,
{
    fn embedded(replica: Replica<PeerId>) -> Self {
        Self::with_backend(Backend::Embedded(Arc::new(replica)))
    }

    fn with_backend(backend: Backend<PeerId>) -> Self {
        Self {
            connection: Arc::new(Connection::new(backend)),
        }
    }

    /// Opens or initializes a native root with a stable peer identity.
    ///
    /// # Errors
    ///
    /// Returns an error for storage, path, or lifecycle failures.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn open(root: impl AsRef<Path>, node_id: PeerId) -> Result<Self, Error> {
        Replica::open(root, node_id).await.map(Self::embedded)
    }

    /// Opens or initializes a native Replica under an existing parent directory.
    ///
    /// # Errors
    ///
    /// Returns an error if the parent is missing or the filesystem is invalid or unavailable.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn open_replica(root: impl AsRef<Path>, node_id: PeerId) -> Result<Self, Error> {
        Replica::open_replica(root, node_id)
            .await
            .map(Self::embedded)
    }

    /// Opens a persisted native filesystem without creating missing data.
    ///
    /// # Errors
    ///
    /// Returns an error if the filesystem is missing, invalid, or unavailable.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn open_existing(root: impl AsRef<Path>, node_id: PeerId) -> Result<Self, Error> {
        Replica::open_existing(root, node_id)
            .await
            .map(Self::embedded)
    }

    /// Reopens a Replica with the root Residency retained by its owner.
    ///
    /// Restoring Full permits metadata access even if some synchronized file
    /// revisions are missing locally. A request to promote Residency must use
    /// `set_residency`, which checks that content is available.
    ///
    /// # Errors
    ///
    /// Returns an error if the Replica is unavailable or Passthrough cleanup fails.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn open_existing_with_residency(
        root: impl AsRef<Path>,
        node_id: PeerId,
        residency: Residency,
    ) -> Result<Self, Error> {
        Replica::open_existing_with_residency(root, node_id, residency)
            .await
            .map(Self::embedded)
    }

    /// Removes an owner-managed native Replica and fences its current handles.
    /// The owner must block new opens until this call succeeds.
    ///
    /// # Errors
    ///
    /// Returns an error if safe retirement or removal cannot finish.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn remove_replica(root: impl AsRef<Path>) -> Result<(), Error> {
        Replica::<PeerId>::remove_replica(root).await
    }

    /// Opens a browser root with a stable peer identity.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or lifecycle failures.
    #[cfg(all(target_arch = "wasm32", feature = "browser"))]
    pub async fn open_browser(
        root: String,
        node_id: PeerId,
        valid_provider: Option<fn(&PeerId) -> bool>,
    ) -> Result<Self, Error> {
        let replica = Replica::open_browser(root, node_id).await?;
        Ok(Self::embedded(match valid_provider {
            Some(valid) => replica.validate_providers(valid),
            None => replica,
        }))
    }

    /// Uses a remote File System through a caller-supplied adapter. The adapter owns the
    /// connection, credentials, and protocol. Residency and synchronization belong to the
    /// remote owner, so this handle rejects them with [`Error::Unsupported`].
    #[must_use]
    pub fn connect(operations: Arc<dyn FileOperations<PeerId>>) -> Self {
        Self::with_backend(Backend::Remote(operations))
    }

    /// Creates an independent handle for path operations.
    #[must_use]
    pub fn client(&self) -> FileClient<PeerId> {
        FileClient::new(Arc::clone(&self.connection))
    }

    /// Rejects new calls of every clone, client, open file, and transaction with
    /// [`Error::Closed`]. Admitted calls settle, then the root is released. An adapter of a
    /// remote File System is dropped.
    pub fn close(&self) {
        self.connection.close();
    }

    pub(crate) fn sync_control(
        &self,
        control: OperationControl<PeerId>,
    ) -> OperationControl<PeerId> {
        control.until_closed(self.connection.subscribe_closed())
    }

    pub(crate) async fn closed(&self) {
        let mut closed = self.connection.subscribe_closed();
        let _ = closed.wait_for(|closed| *closed).await;
    }

    pub(crate) fn replica(&self) -> Result<Arc<Replica<PeerId>>, Error> {
        match self.connection.backend()? {
            Backend::Embedded(replica) => Ok(replica),
            Backend::Remote(_) => Err(Error::Unsupported(
                "a remote filesystem owns its Residency and synchronization",
            )),
        }
    }

    /// The open root, if it can synchronize.
    pub(crate) fn sync_replica(&self) -> Result<Arc<Replica<PeerId>>, Error> {
        let replica = self.replica()?;
        replica.synchronizes()?;
        Ok(replica)
    }

    /// Returns the residency rule for a path.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid path or an unavailable filesystem.
    pub fn residency(&self, path: &str) -> Result<Residency, Error> {
        self.replica()?.residency(path)
    }

    /// Changes a path residency rule and applies its content requirements.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid paths, unavailable content, or storage failures.
    pub async fn set_residency(&self, path: &str, residency: Residency) -> Result<(), Error> {
        self.replica()?.set_residency(path, residency).await
    }

    /// Validates a Residency change, then persists owner policy before applying it.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid paths, unavailable content, or storage failures.
    pub async fn set_residency_with_policy(
        &self,
        path: &str,
        residency: Residency,
        persist: impl FnOnce() -> Result<(), Error> + MaybeSend,
    ) -> Result<(), Error> {
        self.replica()?
            .set_residency_with_policy(path, residency, persist)
            .await
    }

    /// Inspects whether the visible filesystem content is readable offline.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid metadata, content integrity mismatch, or storage failures.
    pub async fn inspect_offline_readiness(&self) -> Result<FileSystemReadiness, Error> {
        self.replica()?.inspect_offline_readiness().await
    }

    /// Returns whether any file under `path` is missing its current local content bytes.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid/missing paths or storage failures.
    pub async fn needs_content_materialization(&self, path: &str) -> Result<bool, Error> {
        self.replica()?.needs_content_materialization(path).await
    }

    /// Subscribes to local metadata commits. A lagged subscriber must read again. The
    /// channel closes when the File System closes.
    ///
    /// # Errors
    ///
    /// Returns an error if the File System is closed or remote.
    pub fn subscribe_metadata_changes(&self) -> Result<broadcast::Receiver<()>, Error> {
        Ok(self.replica()?.changes.subscribe())
    }

    /// Returns an opaque watermark of metadata commits and received content.
    ///
    /// # Errors
    ///
    /// Returns an error if the Replica or committed change signal is unavailable.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn change_watermark(&self) -> Result<String, Error> {
        self.replica()?.change_watermark().await
    }

    /// Returns an opaque watermark of metadata commits.
    ///
    /// # Errors
    ///
    /// Returns an error if the Replica or committed change signal is unavailable.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn metadata_watermark(&self) -> Result<String, Error> {
        self.replica()?.metadata_watermark().await
    }

    /// Starts the progress of one synchronization attachment. Its first selection reads the
    /// current metadata. The progress stays bound to this open root.
    ///
    /// # Errors
    ///
    /// Returns an error if the File System cannot synchronize or is unavailable.
    pub async fn content_changes(&self) -> Result<ContentChanges, SyncError> {
        Ok(self.sync_replica()?.content_changes().await?)
    }

    /// Selects current Content Revisions after metadata reconciliation. A new
    /// attachment, explicit verification, or a gap starts a paged metadata scan.
    ///
    /// # Errors
    ///
    /// Returns an error if the attachment belongs to another Replica or metadata is unavailable.
    pub async fn content_work(
        &self,
        changes: &mut ContentChanges,
        verify: bool,
    ) -> Result<ContentWork<PeerId>, SyncError> {
        self.content_work_after(changes, verify, None).await
    }

    /// Selects a page after the previous page's continuation.
    ///
    /// # Errors
    ///
    /// Returns an error if the attachment belongs to another Replica or metadata is unavailable.
    pub async fn content_work_after(
        &self,
        changes: &mut ContentChanges,
        verify: bool,
        after: Option<&str>,
    ) -> Result<ContentWork<PeerId>, SyncError> {
        Ok(self
            .sync_replica()?
            .content_work_after(changes, verify, after)
            .await?)
    }

    /// Publishes verified local bytes from a Full path. This does not change local metadata
    /// or Residency. A failed provider response can leave the remote outcome unknown.
    ///
    /// # Errors
    ///
    /// Returns an error for a stale revision, missing or corrupt content, insufficient
    /// Residency, exceeded size limit, denied operation, or adapter failure.
    pub async fn publish_content(
        &self,
        path: &str,
        revision: Uuid,
        adapter: &dyn ContentAdapter,
        max_bytes: usize,
        control: &OperationControl<PeerId>,
        peer: PeerId,
    ) -> Result<(), SyncError> {
        Ok(self
            .sync_replica()?
            .publish_content(
                path,
                revision,
                adapter,
                max_bytes,
                &self.sync_control(control.clone()),
                peer,
            )
            .await?)
    }

    /// Fetches and verifies the exact current revision before retaining its bytes locally.
    /// Like a peer fetch, this can cache bytes in Passthrough Residency. It does not
    /// change the Residency rule or publish metadata.
    ///
    /// # Errors
    ///
    /// Returns an error for a stale revision, exceeded size limit, digest mismatch,
    /// denied operation, or adapter or local storage failure.
    pub async fn fetch_content(
        &self,
        path: &str,
        revision: Uuid,
        adapter: &dyn ContentAdapter,
        max_bytes: usize,
        control: &OperationControl<PeerId>,
        peer: PeerId,
    ) -> Result<(), SyncError> {
        Ok(self
            .sync_replica()?
            .fetch_content(
                path,
                revision,
                adapter,
                max_bytes,
                &self.sync_control(control.clone()),
                peer,
            )
            .await?)
    }
}
