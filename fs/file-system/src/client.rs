use std::{
    fmt::{self, Debug},
    sync::{Arc, Mutex},
    time::Duration,
};

use bytes::Bytes;
use ofdb_platform::{MaybeSend, MaybeSync, timeout};
use serde::{Serialize, de::DeserializeOwned};
use tokio::sync::watch;
use uuid::Uuid;

use crate::{
    Entry, Error, FileOperations, FileTransaction, OpenFile, OpenRequest, ReadStream, ScanPage,
    replica::Replica,
};

/// Where the operations of one File System run.
pub enum Backend<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    Embedded(Arc<Replica<PeerId>>),
    Remote(Arc<dyn FileOperations<PeerId>>),
}

impl<PeerId> Clone for Backend<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    fn clone(&self) -> Self {
        match self {
            Self::Embedded(replica) => Self::Embedded(Arc::clone(replica)),
            Self::Remote(operations) => Self::Remote(Arc::clone(operations)),
        }
    }
}

impl<PeerId> Backend<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + MaybeSend + MaybeSync + 'static,
{
    pub(crate) fn operations(&self) -> &dyn FileOperations<PeerId> {
        match self {
            Self::Embedded(replica) => replica,
            Self::Remote(operations) => &**operations,
        }
    }

    /// Limits how long the caller waits for a remote File System.
    pub(crate) async fn wait<T>(
        &self,
        deadline: Option<Duration>,
        operation: impl Future<Output = Result<T, Error>>,
    ) -> Result<T, Error> {
        match (self, deadline) {
            (Self::Remote(_), Some(deadline)) => timeout(deadline, operation)
                .await
                .unwrap_or(Err(Error::Timeout)),
            _ => operation.await,
        }
    }
}

/// The open root that a [`FileSystem`](crate::FileSystem), its clients, and its open files
/// share. Closing empties it. An admitted call keeps the root until the call settles.
pub struct Connection<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    backend: Mutex<Option<Backend<PeerId>>>,
    closed: watch::Sender<bool>,
}

impl<PeerId> Connection<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    pub(crate) fn new(backend: Backend<PeerId>) -> Self {
        Self {
            backend: Mutex::new(Some(backend)),
            closed: watch::channel(false).0,
        }
    }

    pub(crate) fn backend(&self) -> Result<Backend<PeerId>, Error> {
        self.backend
            .lock()
            .expect("File System connection lock")
            .clone()
            .ok_or(Error::Closed)
    }

    pub(crate) fn close(&self) {
        let backend = self
            .backend
            .lock()
            .expect("File System connection lock")
            .take();
        self.closed.send_replace(true);
        drop(backend);
    }

    pub(crate) fn subscribe_closed(&self) -> watch::Receiver<bool> {
        self.closed.subscribe()
    }
}

/// Path operations on one open [`FileSystem`](crate::FileSystem).
///
/// Every client of a File System reads and writes the same committed state. A client is
/// independent: dropping it does not affect other clients. Its operations fail with
/// [`Error::Closed`] after the File System closes. The operations and their errors are the
/// same for an embedded and a remote File System.
///
/// A client does not expose synchronization or Residency:
/// ```compile_fail
/// fn no_sync(client: &file_system::FileClient<u8>) {
///     let _ = client.set_residency("", file_system::Residency::Full);
/// }
/// ```
pub struct FileClient<PeerId = Uuid>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    connection: Arc<Connection<PeerId>>,
    deadline: Option<Duration>,
}

impl<PeerId> Debug for FileClient<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileClient")
            .field("deadline", &self.deadline)
            .finish_non_exhaustive()
    }
}

impl<PeerId> Clone for FileClient<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    fn clone(&self) -> Self {
        Self {
            connection: Arc::clone(&self.connection),
            deadline: self.deadline,
        }
    }
}

/// Runs one operation on the open backend. The backend stays open until it settles.
macro_rules! run {
    ($client:expr, $method:ident($($argument:expr),*)) => {{
        let backend = $client.connection.backend()?;
        backend
            .wait($client.deadline, backend.operations().$method($($argument),*))
            .await
    }};
}

impl<PeerId> FileClient<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + MaybeSend + MaybeSync + 'static,
{
    pub(crate) const fn new(connection: Arc<Connection<PeerId>>) -> Self {
        Self {
            connection,
            deadline: None,
        }
    }

    /// Limits how long each call waits for a remote File System. An expired deadline gives
    /// [`Error::Timeout`]. It does not prove that a mutation was rolled back: read the path
    /// again to learn the outcome. An embedded File System ignores the deadline.
    #[must_use]
    pub const fn with_deadline(mut self, deadline: Duration) -> Self {
        self.deadline = Some(deadline);
        self
    }

    /// Starts a transaction at the current root revision.
    ///
    /// # Errors
    ///
    /// Returns an error if the File System is closed or unavailable.
    pub async fn transaction(&self) -> Result<FileTransaction<PeerId>, Error> {
        let operations = run!(self, begin())?;
        Ok(FileTransaction::new(
            Arc::clone(&self.connection),
            self.deadline,
            operations,
        ))
    }

    /// Opens a file or directory at its current revision, or at an expected revision.
    ///
    /// # Errors
    ///
    /// Returns an error for a missing path, stale revision, or storage failure.
    pub async fn open_handle(&self, request: OpenRequest) -> Result<OpenFile<PeerId>, Error> {
        let entry = self.entry(&request.path).await?;
        if request
            .revision
            .is_some_and(|expected| expected != entry.meta.revision)
        {
            return Err(Error::StaleRevision);
        }
        Ok(OpenFile::new(self.clone(), entry))
    }

    /// Opens chunked reads of the current revision.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid chunk size, wrong file type, or storage failure.
    pub async fn stream(&self, path: &str, chunk_size: usize) -> Result<ReadStream, Error> {
        let entry = self.entry(path).await?;
        ReadStream::new(self.clone(), entry, chunk_size)
    }

    /// Reads from a revision that was current when the reader opened it.
    pub(crate) async fn read_opened(
        &self,
        entry: &Entry<PeerId>,
        offset: u64,
        length: u32,
    ) -> Result<Bytes, Error> {
        match self.connection.backend()? {
            Backend::Embedded(replica) => {
                replica
                    .access()
                    .await?
                    .read_opened(entry, offset, length)
                    .await
            }
            Backend::Remote(_) => {
                self.read_range(&entry.path, entry.meta.revision, offset, length)
                    .await
            }
        }
    }

    pub(crate) async fn read_range(
        &self,
        path: &str,
        revision: Uuid,
        offset: u64,
        length: u32,
    ) -> Result<Bytes, Error> {
        run!(self, read_range(path, revision, offset, length))
    }

    /// Reads one path entry.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid or missing path or a storage failure.
    pub async fn entry(&self, path: &str) -> Result<Entry<PeerId>, Error> {
        run!(self, entry(path))
    }

    /// Checks whether the path is a visible directory. Unlike [`FileClient::entry`], it
    /// does not wait for other operations of an embedded File System, so an admission
    /// decision can call it.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid or missing path or a storage failure.
    pub async fn is_directory(&self, path: &str) -> Result<bool, Error> {
        run!(self, is_directory(path))
    }

    /// Returns the current Content Revision of a path.
    ///
    /// # Errors
    ///
    /// Returns an error for a missing path or storage failure.
    pub async fn revision(&self, path: &str) -> Result<Uuid, Error> {
        run!(self, revision(path))
    }

    /// Checks whether the current revision's content can be read, without reading it.
    /// Returns false for an absent entry.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid path, a directory, or a storage failure.
    pub async fn has_content(&self, path: &str) -> Result<bool, Error> {
        run!(self, has_content(path))
    }

    /// Returns the retained content length. This does not start synchronization.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid path, wrong file type, unavailable content, or storage
    /// failure.
    pub async fn local_content_len(&self, path: &str) -> Result<u64, Error> {
        run!(self, local_content_len(path))
    }

    /// Reads a complete file. Missing content fails with [`Error::ContentUnavailable`]; the
    /// read does not start synchronization.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid path, wrong file type, or content/storage failure.
    pub async fn read(&self, path: &str) -> Result<Vec<u8>, Error> {
        run!(self, read(path))
    }

    /// Atomically creates an empty regular file if the path does not exist.
    ///
    /// # Errors
    ///
    /// Returns an error for existing entries, invalid paths, Residency restrictions, or
    /// content/storage failures.
    pub async fn create_file(&self, path: &str) -> Result<Entry<PeerId>, Error> {
        run!(self, create_file(path))
    }

    /// Replaces a file with new content. Creates the file and its parent directories if
    /// they do not exist.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid paths, Residency restrictions, or content/storage failures.
    pub async fn write(&self, path: &str, content: &[u8]) -> Result<Entry<PeerId>, Error> {
        run!(self, write(path, content))
    }

    /// Writes bytes at an offset if the expected revision is current. Returns the new
    /// Content Revision.
    ///
    /// # Errors
    ///
    /// Returns an error for stale revisions, Residency restrictions, or content/storage
    /// failures.
    pub async fn write_at(
        &self,
        path: &str,
        expected_revision: Uuid,
        offset: u64,
        data: Bytes,
    ) -> Result<Uuid, Error> {
        run!(self, write_at(path, expected_revision, offset, data))
    }

    /// Changes a file length if the expected revision is current.
    ///
    /// Extension fills new bytes with zeroes. Returns the new Content Revision.
    ///
    /// # Errors
    ///
    /// Returns an error for stale revisions, wrong file types, Residency restrictions, or
    /// content/storage failures.
    pub async fn truncate(
        &self,
        path: &str,
        expected_revision: Uuid,
        length: u64,
    ) -> Result<Uuid, Error> {
        run!(self, truncate(path, expected_revision, length))
    }

    /// Appends content to a file.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid paths, Residency restrictions, or content/storage failures.
    pub async fn append(&self, path: &str, content: &[u8]) -> Result<(), Error> {
        run!(self, append(path, content))
    }

    /// Creates a directory and missing parent directories.
    ///
    /// # Errors
    ///
    /// Returns an error for path conflicts, Residency restrictions, or storage failures.
    pub async fn create_dir(&self, path: &str) -> Result<Entry<PeerId>, Error> {
        run!(self, create_dir(path))
    }

    /// Lists immediate directory children.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid path, wrong file type, or storage failure.
    pub async fn list(&self, path: &str) -> Result<Vec<Entry<PeerId>>, Error> {
        run!(self, list(path))
    }

    /// Scans one page of directory entries.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid cursor/limit, wrong file type, or storage failure.
    pub async fn scan(
        &self,
        path: &str,
        cursor: Option<&str>,
        limit: u32,
    ) -> Result<ScanPage<PeerId>, Error> {
        run!(self, scan(path, cursor, limit))
    }

    /// Deletes a file or an empty directory.
    ///
    /// # Errors
    ///
    /// Returns an error if access, Residency, or metadata checks fail, or if the directory is
    /// not empty.
    pub async fn delete(&self, path: &str) -> Result<(), Error> {
        run!(self, delete(path))
    }

    /// Permanently retires an immutable file path, even if it has not arrived yet.
    /// The marker is durable and synchronizes with peers. This is not secure erasure.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid paths, directories, non-Full Residency, or storage failure.
    pub async fn retire_file(&self, path: &str) -> Result<(), Error> {
        run!(self, retire_file(path))
    }

    /// Renames a file or directory tree.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid paths, conflicts, Residency restrictions, or storage
    /// failures.
    pub async fn rename(&self, from: &str, to: &str) -> Result<(), Error> {
        run!(self, rename(from, to))
    }
}
