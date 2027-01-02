use bytes::Bytes;
use uuid::Uuid;

use ofdb_platform::{MaybeSend, MaybeSync};

use crate::{Entry, Error, FileFuture, FileKind, ScanPage};

/// The operations behind a [`FileClient`](crate::FileClient).
///
/// The embedded File System implements this contract. Implement it to adapt a remote File
/// System, then pass the adapter to [`FileSystem::connect`](crate::FileSystem::connect).
/// An adapter maps each remote failure to the [`Error`] that the embedded File System
/// returns for the same cause, so that [`Error::kind`] stays stable.
pub trait FileOperations<PeerId>: MaybeSend + MaybeSync {
    fn entry<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<Entry<PeerId>, Error>>;

    /// Checks whether the path is a visible directory.
    fn is_directory<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<bool, Error>> {
        Box::pin(async move { Ok(self.entry(path).await?.meta.kind == FileKind::Directory) })
    }

    fn revision<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<Uuid, Error>> {
        Box::pin(async move { Ok(self.entry(path).await?.meta.revision) })
    }

    /// Checks whether the current revision can be read. An absent entry gives `false`.
    fn has_content<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<bool, Error>>;

    /// Returns the byte length of the current revision.
    fn local_content_len<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<u64, Error>>;

    fn read<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<Vec<u8>, Error>>;

    /// Reads up to `length` bytes if `revision` is current. An empty result ends the content.
    fn read_range<'a>(
        &'a self,
        path: &'a str,
        revision: Uuid,
        offset: u64,
        length: u32,
    ) -> FileFuture<'a, Result<Bytes, Error>>;

    fn create_file<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<Entry<PeerId>, Error>>;

    fn write<'a>(
        &'a self,
        path: &'a str,
        content: &'a [u8],
    ) -> FileFuture<'a, Result<Entry<PeerId>, Error>>;

    /// Writes at an offset if the expected revision is current. Returns the new revision.
    fn write_at<'a>(
        &'a self,
        path: &'a str,
        expected_revision: Uuid,
        offset: u64,
        data: Bytes,
    ) -> FileFuture<'a, Result<Uuid, Error>>;

    /// Changes the length if the expected revision is current. Returns the new revision.
    fn truncate<'a>(
        &'a self,
        path: &'a str,
        expected_revision: Uuid,
        length: u64,
    ) -> FileFuture<'a, Result<Uuid, Error>>;

    fn append<'a>(&'a self, path: &'a str, content: &'a [u8]) -> FileFuture<'a, Result<(), Error>>;

    fn create_dir<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<Entry<PeerId>, Error>>;

    fn list<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<Vec<Entry<PeerId>>, Error>>;

    fn scan<'a>(
        &'a self,
        path: &'a str,
        cursor: Option<&'a str>,
        limit: u32,
    ) -> FileFuture<'a, Result<ScanPage<PeerId>, Error>>;

    fn delete<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<(), Error>>;

    fn retire_file<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<(), Error>>;

    fn rename<'a>(&'a self, from: &'a str, to: &'a str) -> FileFuture<'a, Result<(), Error>>;

    /// Starts a transaction at the current root revision.
    fn begin(&self) -> FileFuture<'_, Result<Box<dyn FileTransactionOperations<PeerId>>, Error>>;
}

/// The operations behind a [`FileTransaction`](crate::FileTransaction).
///
/// Reads include the writes that the transaction staged. An operation fails with
/// [`Error::StaleRevision`] if the root changed after the transaction started. Dropping the
/// transaction rolls it back.
pub trait FileTransactionOperations<PeerId>: MaybeSend {
    fn entry<'a>(&'a mut self, path: &'a str) -> FileFuture<'a, Result<Entry<PeerId>, Error>>;

    fn has_content<'a>(&'a mut self, path: &'a str) -> FileFuture<'a, Result<bool, Error>>;

    fn read<'a>(&'a mut self, path: &'a str) -> FileFuture<'a, Result<Vec<u8>, Error>>;

    fn create_file<'a>(&'a mut self, path: &'a str)
    -> FileFuture<'a, Result<Entry<PeerId>, Error>>;

    fn write<'a>(
        &'a mut self,
        path: &'a str,
        content: &'a [u8],
    ) -> FileFuture<'a, Result<Entry<PeerId>, Error>>;

    fn write_at<'a>(
        &'a mut self,
        path: &'a str,
        expected_revision: Uuid,
        offset: u64,
        data: Bytes,
    ) -> FileFuture<'a, Result<Uuid, Error>>;

    fn truncate<'a>(
        &'a mut self,
        path: &'a str,
        expected_revision: Uuid,
        length: u64,
    ) -> FileFuture<'a, Result<Uuid, Error>>;

    fn append<'a>(
        &'a mut self,
        path: &'a str,
        content: &'a [u8],
    ) -> FileFuture<'a, Result<(), Error>>;

    fn create_dir<'a>(&'a mut self, path: &'a str) -> FileFuture<'a, Result<Entry<PeerId>, Error>>;

    fn list<'a>(&'a mut self, path: &'a str) -> FileFuture<'a, Result<Vec<Entry<PeerId>>, Error>>;

    fn scan<'a>(
        &'a mut self,
        path: &'a str,
        cursor: Option<&'a str>,
        limit: u32,
    ) -> FileFuture<'a, Result<ScanPage<PeerId>, Error>>;

    fn delete<'a>(&'a mut self, path: &'a str) -> FileFuture<'a, Result<(), Error>>;

    fn retire_file<'a>(&'a mut self, path: &'a str) -> FileFuture<'a, Result<(), Error>>;

    fn rename<'a>(&'a mut self, from: &'a str, to: &'a str) -> FileFuture<'a, Result<(), Error>>;

    fn commit(self: Box<Self>) -> FileFuture<'static, Result<(), Error>>;

    fn rollback(self: Box<Self>) -> FileFuture<'static, Result<(), Error>>;
}
