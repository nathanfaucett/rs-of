use std::{
    fmt::Debug,
    sync::{Arc, Weak},
};

use bytes::Bytes;
use ofdb_platform::{MaybeSend, MaybeSync};
use serde::{Serialize, de::DeserializeOwned};
use uuid::Uuid;

use crate::{
    Entry, Error, FileFuture, FileKind, ScanPage,
    operations::{FileOperations, FileTransactionOperations},
};

use super::{Replica, ReplicaAccess, SharedBatch};

impl<PeerId> FileOperations<PeerId> for Arc<Replica<PeerId>>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + MaybeSend + MaybeSync + 'static,
{
    fn entry<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<Entry<PeerId>, Error>> {
        Box::pin(self.visible_entry(path))
    }

    // An admission decision calls this while another operation holds the execution lock.
    fn is_directory<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<bool, Error>> {
        Box::pin(async move {
            let entry = self.access().await?.entry(path).await?;
            Ok(entry.meta.kind == FileKind::Directory)
        })
    }

    fn revision<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<Uuid, Error>> {
        Box::pin(async move { self.access().await?.revision(path).await })
    }

    fn has_content<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<bool, Error>> {
        Box::pin(async move { has_content(&self.access().await?, path).await })
    }

    fn local_content_len<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<u64, Error>> {
        Box::pin(async move { self.access().await?.local_content_len(path).await })
    }

    fn read<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<Vec<u8>, Error>> {
        Box::pin(async move { self.access().await?.read(path).await })
    }

    fn read_range<'a>(
        &'a self,
        path: &'a str,
        revision: Uuid,
        offset: u64,
        length: u32,
    ) -> FileFuture<'a, Result<Bytes, Error>> {
        Box::pin(async move {
            self.access()
                .await?
                .read_range(path, revision, offset, length)
                .await
        })
    }

    fn create_file<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<Entry<PeerId>, Error>> {
        Box::pin(async move { self.access().await?.create_file(path).await })
    }

    fn write<'a>(
        &'a self,
        path: &'a str,
        content: &'a [u8],
    ) -> FileFuture<'a, Result<Entry<PeerId>, Error>> {
        Box::pin(async move { self.access().await?.write(path, content).await })
    }

    fn write_at<'a>(
        &'a self,
        path: &'a str,
        expected_revision: Uuid,
        offset: u64,
        data: Bytes,
    ) -> FileFuture<'a, Result<Uuid, Error>> {
        Box::pin(async move {
            self.access()
                .await?
                .write_at(path, expected_revision, offset, data)
                .await
        })
    }

    fn truncate<'a>(
        &'a self,
        path: &'a str,
        expected_revision: Uuid,
        length: u64,
    ) -> FileFuture<'a, Result<Uuid, Error>> {
        Box::pin(async move {
            self.access()
                .await?
                .truncate(path, expected_revision, length)
                .await
        })
    }

    fn append<'a>(&'a self, path: &'a str, content: &'a [u8]) -> FileFuture<'a, Result<(), Error>> {
        Box::pin(async move { self.access().await?.append(path, content).await })
    }

    fn create_dir<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<Entry<PeerId>, Error>> {
        Box::pin(async move { self.access().await?.create_dir(path).await })
    }

    fn list<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<Vec<Entry<PeerId>>, Error>> {
        Box::pin(async move {
            let access = self.access().await?;
            let _execution = access.execute().await?;
            access.list(path).await
        })
    }

    fn scan<'a>(
        &'a self,
        path: &'a str,
        cursor: Option<&'a str>,
        limit: u32,
    ) -> FileFuture<'a, Result<ScanPage<PeerId>, Error>> {
        Box::pin(async move {
            let access = self.access().await?;
            let _execution = access.execute().await?;
            access.scan(path, cursor, limit).await
        })
    }

    fn delete<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<(), Error>> {
        Box::pin(async move { self.access().await?.delete(path).await })
    }

    fn retire_file<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<(), Error>> {
        Box::pin(async move { self.access().await?.retire_file(path).await })
    }

    fn rename<'a>(&'a self, from: &'a str, to: &'a str) -> FileFuture<'a, Result<(), Error>> {
        Box::pin(async move { self.access().await?.rename(from, to).await })
    }

    fn begin(&self) -> FileFuture<'_, Result<Box<dyn FileTransactionOperations<PeerId>>, Error>> {
        Box::pin(async move {
            let access = self.access().await?;
            let execution = access.execute().await?;
            let pinned = access.root_revision().await?;
            drop(execution);
            drop(access);
            Ok(Box::new(ReplicaTransaction {
                replica: Self::downgrade(self),
                batch: SharedBatch::default(),
                pinned,
            }) as Box<dyn FileTransactionOperations<PeerId>>)
        })
    }
}

/// Nonexistent and replaced entries have no current content.
async fn has_content<PeerId>(access: &ReplicaAccess<'_, PeerId>, path: &str) -> Result<bool, Error>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + MaybeSend + MaybeSync + 'static,
{
    match access.content_entry(path).await {
        Ok((_, stored)) => Ok(stored),
        Err(Error::NotFound) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Stages writes over one pinned root revision. It holds no lock or storage transaction
/// between operations, so other writers continue and make this transaction stale.
struct ReplicaTransaction<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    /// An abandoned transaction must not keep a closed root open.
    replica: Weak<Replica<PeerId>>,
    batch: SharedBatch<PeerId>,
    pinned: u64,
}

/// Runs one operation as a unit: if it fails, the transaction keeps only earlier operations.
macro_rules! staged {
    ($transaction:expr, |$access:ident| $operation:expr) => {
        Box::pin(async move {
            let replica = $transaction.replica.upgrade().ok_or(Error::Closed)?;
            let batch = &$transaction.batch;
            let $access = replica
                .access_with(Arc::clone(batch), Some($transaction.pinned))
                .await?;
            batch.lock().expect("metadata batch lock").begin();
            let result = $operation.await;
            drop($access);
            batch
                .lock()
                .expect("metadata batch lock")
                .settle(result.is_ok());
            result
        })
    };
}

impl<PeerId> FileTransactionOperations<PeerId> for ReplicaTransaction<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + MaybeSend + MaybeSync + 'static,
{
    fn entry<'a>(&'a mut self, path: &'a str) -> FileFuture<'a, Result<Entry<PeerId>, Error>> {
        staged!(self, |access| async {
            let _execution = access.execute().await?;
            access.entry(path).await
        })
    }

    fn has_content<'a>(&'a mut self, path: &'a str) -> FileFuture<'a, Result<bool, Error>> {
        staged!(self, |access| has_content(&access, path))
    }

    fn read<'a>(&'a mut self, path: &'a str) -> FileFuture<'a, Result<Vec<u8>, Error>> {
        staged!(self, |access| access.read(path))
    }

    fn create_file<'a>(
        &'a mut self,
        path: &'a str,
    ) -> FileFuture<'a, Result<Entry<PeerId>, Error>> {
        staged!(self, |access| access.create_file(path))
    }

    fn write<'a>(
        &'a mut self,
        path: &'a str,
        content: &'a [u8],
    ) -> FileFuture<'a, Result<Entry<PeerId>, Error>> {
        staged!(self, |access| access.write(path, content))
    }

    fn write_at<'a>(
        &'a mut self,
        path: &'a str,
        expected_revision: Uuid,
        offset: u64,
        data: Bytes,
    ) -> FileFuture<'a, Result<Uuid, Error>> {
        staged!(self, |access| access.write_at(
            path,
            expected_revision,
            offset,
            data
        ))
    }

    fn truncate<'a>(
        &'a mut self,
        path: &'a str,
        expected_revision: Uuid,
        length: u64,
    ) -> FileFuture<'a, Result<Uuid, Error>> {
        staged!(self, |access| access.truncate(
            path,
            expected_revision,
            length
        ))
    }

    fn append<'a>(
        &'a mut self,
        path: &'a str,
        content: &'a [u8],
    ) -> FileFuture<'a, Result<(), Error>> {
        staged!(self, |access| access.append(path, content))
    }

    fn create_dir<'a>(&'a mut self, path: &'a str) -> FileFuture<'a, Result<Entry<PeerId>, Error>> {
        staged!(self, |access| access.create_dir(path))
    }

    fn list<'a>(&'a mut self, path: &'a str) -> FileFuture<'a, Result<Vec<Entry<PeerId>>, Error>> {
        staged!(self, |access| async {
            let _execution = access.execute().await?;
            access.list(path).await
        })
    }

    fn scan<'a>(
        &'a mut self,
        path: &'a str,
        cursor: Option<&'a str>,
        limit: u32,
    ) -> FileFuture<'a, Result<ScanPage<PeerId>, Error>> {
        staged!(self, |access| async {
            let _execution = access.execute().await?;
            access.scan(path, cursor, limit).await
        })
    }

    fn delete<'a>(&'a mut self, path: &'a str) -> FileFuture<'a, Result<(), Error>> {
        staged!(self, |access| access.delete(path))
    }

    fn retire_file<'a>(&'a mut self, path: &'a str) -> FileFuture<'a, Result<(), Error>> {
        staged!(self, |access| access.retire_file(path))
    }

    fn rename<'a>(&'a mut self, from: &'a str, to: &'a str) -> FileFuture<'a, Result<(), Error>> {
        staged!(self, |access| access.rename(from, to))
    }

    fn commit(self: Box<Self>) -> FileFuture<'static, Result<(), Error>> {
        Box::pin(async move {
            let replica = self.replica.upgrade().ok_or(Error::Closed)?;
            replica
                .access_with(self.batch, Some(self.pinned))
                .await?
                .commit_transaction()
                .await
        })
    }

    fn rollback(self: Box<Self>) -> FileFuture<'static, Result<(), Error>> {
        Box::pin(async { Ok(()) })
    }
}
