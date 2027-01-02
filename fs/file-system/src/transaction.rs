use std::{
    fmt::{self, Debug},
    sync::Arc,
    time::Duration,
};

use bytes::Bytes;
use ofdb_platform::{MaybeSend, MaybeSync};
use serde::{Serialize, de::DeserializeOwned};
use uuid::Uuid;

use crate::{Entry, Error, FileTransactionOperations, ScanPage, client::Connection};

/// Mutations that commit or roll back together.
///
/// A transaction pins the root revision at which it started. Its reads include its own
/// writes. Other clients do not see the writes before the commit, and they can continue to
/// write. If another commit changes the root, every later call of this transaction fails
/// with [`Error::StaleRevision`]; start again from a new transaction.
///
/// A failed operation leaves the writes of earlier operations in the transaction. Dropping
/// the transaction rolls it back.
pub struct FileTransaction<PeerId = Uuid>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    connection: Arc<Connection<PeerId>>,
    deadline: Option<Duration>,
    operations: Box<dyn FileTransactionOperations<PeerId>>,
}

impl<PeerId> Debug for FileTransaction<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileTransaction").finish_non_exhaustive()
    }
}

macro_rules! run {
    ($transaction:expr, $method:ident($($argument:expr),*)) => {{
        let backend = $transaction.connection.backend()?;
        backend
            .wait(
                $transaction.deadline,
                $transaction.operations.$method($($argument),*),
            )
            .await
    }};
}

impl<PeerId> FileTransaction<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + MaybeSend + MaybeSync + 'static,
{
    pub(crate) fn new(
        connection: Arc<Connection<PeerId>>,
        deadline: Option<Duration>,
        operations: Box<dyn FileTransactionOperations<PeerId>>,
    ) -> Self {
        Self {
            connection,
            deadline,
            operations,
        }
    }

    /// Reads one path entry. See [`FileClient::entry`](crate::FileClient::entry).
    ///
    /// # Errors
    ///
    /// Returns an error for a changed root or if the same client operation fails.
    pub async fn entry(&mut self, path: &str) -> Result<Entry<PeerId>, Error> {
        run!(self, entry(path))
    }

    /// Checks whether a file can be read. See [`FileClient::has_content`](crate::FileClient::has_content).
    ///
    /// # Errors
    ///
    /// Returns an error for a changed root or if the same client operation fails.
    pub async fn has_content(&mut self, path: &str) -> Result<bool, Error> {
        run!(self, has_content(path))
    }

    /// Reads a complete file. See [`FileClient::read`](crate::FileClient::read).
    ///
    /// # Errors
    ///
    /// Returns an error for a changed root or if the same client operation fails.
    pub async fn read(&mut self, path: &str) -> Result<Vec<u8>, Error> {
        run!(self, read(path))
    }

    /// Lists directory children. See [`FileClient::list`](crate::FileClient::list).
    ///
    /// # Errors
    ///
    /// Returns an error for a changed root or if the same client operation fails.
    pub async fn list(&mut self, path: &str) -> Result<Vec<Entry<PeerId>>, Error> {
        run!(self, list(path))
    }

    /// Scans one page of a directory. See [`FileClient::scan`](crate::FileClient::scan).
    ///
    /// # Errors
    ///
    /// Returns an error for a changed root or if the same client operation fails.
    pub async fn scan(
        &mut self,
        path: &str,
        cursor: Option<&str>,
        limit: u32,
    ) -> Result<ScanPage<PeerId>, Error> {
        run!(self, scan(path, cursor, limit))
    }

    /// Stages a new empty file. See [`FileClient::create_file`](crate::FileClient::create_file).
    ///
    /// # Errors
    ///
    /// Returns an error for a changed root or if the same client operation fails.
    pub async fn create_file(&mut self, path: &str) -> Result<Entry<PeerId>, Error> {
        run!(self, create_file(path))
    }

    /// Stages new file content. See [`FileClient::write`](crate::FileClient::write).
    ///
    /// # Errors
    ///
    /// Returns an error for a changed root or if the same client operation fails.
    pub async fn write(&mut self, path: &str, content: &[u8]) -> Result<Entry<PeerId>, Error> {
        run!(self, write(path, content))
    }

    /// Stages a write at an offset. See [`FileClient::write_at`](crate::FileClient::write_at).
    ///
    /// # Errors
    ///
    /// Returns an error for a changed root or if the same client operation fails.
    pub async fn write_at(
        &mut self,
        path: &str,
        expected_revision: Uuid,
        offset: u64,
        data: Bytes,
    ) -> Result<Uuid, Error> {
        run!(self, write_at(path, expected_revision, offset, data))
    }

    /// Stages a new file length. See [`FileClient::truncate`](crate::FileClient::truncate).
    ///
    /// # Errors
    ///
    /// Returns an error for a changed root or if the same client operation fails.
    pub async fn truncate(
        &mut self,
        path: &str,
        expected_revision: Uuid,
        length: u64,
    ) -> Result<Uuid, Error> {
        run!(self, truncate(path, expected_revision, length))
    }

    /// Stages appended content. See [`FileClient::append`](crate::FileClient::append).
    ///
    /// # Errors
    ///
    /// Returns an error for a changed root or if the same client operation fails.
    pub async fn append(&mut self, path: &str, content: &[u8]) -> Result<(), Error> {
        run!(self, append(path, content))
    }

    /// Stages a directory. See [`FileClient::create_dir`](crate::FileClient::create_dir).
    ///
    /// # Errors
    ///
    /// Returns an error for a changed root or if the same client operation fails.
    pub async fn create_dir(&mut self, path: &str) -> Result<Entry<PeerId>, Error> {
        run!(self, create_dir(path))
    }

    /// Stages a deletion. See [`FileClient::delete`](crate::FileClient::delete).
    ///
    /// # Errors
    ///
    /// Returns an error for a changed root or if the same client operation fails.
    pub async fn delete(&mut self, path: &str) -> Result<(), Error> {
        run!(self, delete(path))
    }

    /// Stages a permanent marker. See [`FileClient::retire_file`](crate::FileClient::retire_file).
    ///
    /// # Errors
    ///
    /// Returns an error for a changed root or if the same client operation fails.
    pub async fn retire_file(&mut self, path: &str) -> Result<(), Error> {
        run!(self, retire_file(path))
    }

    /// Stages a rename. See [`FileClient::rename`](crate::FileClient::rename).
    ///
    /// # Errors
    ///
    /// Returns an error for a changed root or if the same client operation fails.
    pub async fn rename(&mut self, from: &str, to: &str) -> Result<(), Error> {
        run!(self, rename(from, to))
    }

    /// Commits every staged mutation in one step.
    ///
    /// # Errors
    ///
    /// Returns [`Error::StaleRevision`] if the root changed, or an error if Residency,
    /// content, or storage no longer permits the commit. Nothing is committed then. Only
    /// [`Error::Timeout`] from a remote File System leaves the outcome unknown.
    pub async fn commit(self) -> Result<(), Error> {
        let backend = self.connection.backend()?;
        backend.wait(self.deadline, self.operations.commit()).await
    }

    /// Discards every staged mutation.
    ///
    /// # Errors
    ///
    /// Returns an error if a remote File System does not confirm the rollback.
    pub async fn rollback(self) -> Result<(), Error> {
        let backend = self.connection.backend()?;
        backend
            .wait(self.deadline, self.operations.rollback())
            .await
    }
}
