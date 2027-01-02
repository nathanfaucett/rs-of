//! A remote adapter whose far side is another open File System.

use std::{
    future::pending,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use bytes::Bytes;
use file_system::{
    Entry, Error, FileClient, FileFuture, FileOperations, FileTransaction,
    FileTransactionOperations, ScanPage,
};
use uuid::Uuid;

/// Loses every response while it is set. The far side still runs the operation.
pub type Partition = Arc<AtomicBool>;

pub struct Remote {
    pub client: FileClient<String>,
    pub partition: Partition,
}

struct RemoteTransaction {
    transaction: FileTransaction<String>,
    partition: Partition,
}

async fn respond<T>(partition: Partition, result: Result<T, Error>) -> Result<T, Error> {
    if partition.load(Ordering::SeqCst) {
        pending::<()>().await;
    }
    result
}

macro_rules! forward {
    ($operation:expr, $partition:expr) => {
        Box::pin(async move { respond(Arc::clone(&$partition), $operation.await).await })
    };
}

impl FileOperations<String> for Remote {
    fn entry<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<Entry<String>, Error>> {
        forward!(self.client.entry(path), self.partition)
    }

    fn has_content<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<bool, Error>> {
        forward!(self.client.has_content(path), self.partition)
    }

    fn local_content_len<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<u64, Error>> {
        forward!(self.client.local_content_len(path), self.partition)
    }

    fn read<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<Vec<u8>, Error>> {
        forward!(self.client.read(path), self.partition)
    }

    fn create_file<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<Entry<String>, Error>> {
        forward!(self.client.create_file(path), self.partition)
    }

    fn write<'a>(
        &'a self,
        path: &'a str,
        content: &'a [u8],
    ) -> FileFuture<'a, Result<Entry<String>, Error>> {
        forward!(self.client.write(path, content), self.partition)
    }

    fn write_at<'a>(
        &'a self,
        path: &'a str,
        expected_revision: Uuid,
        offset: u64,
        data: Bytes,
    ) -> FileFuture<'a, Result<Uuid, Error>> {
        forward!(
            self.client.write_at(path, expected_revision, offset, data),
            self.partition
        )
    }

    fn truncate<'a>(
        &'a self,
        path: &'a str,
        expected_revision: Uuid,
        length: u64,
    ) -> FileFuture<'a, Result<Uuid, Error>> {
        forward!(
            self.client.truncate(path, expected_revision, length),
            self.partition
        )
    }

    fn append<'a>(&'a self, path: &'a str, content: &'a [u8]) -> FileFuture<'a, Result<(), Error>> {
        forward!(self.client.append(path, content), self.partition)
    }

    fn create_dir<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<Entry<String>, Error>> {
        forward!(self.client.create_dir(path), self.partition)
    }

    fn list<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<Vec<Entry<String>>, Error>> {
        forward!(self.client.list(path), self.partition)
    }

    fn scan<'a>(
        &'a self,
        path: &'a str,
        cursor: Option<&'a str>,
        limit: u32,
    ) -> FileFuture<'a, Result<ScanPage<String>, Error>> {
        forward!(self.client.scan(path, cursor, limit), self.partition)
    }

    fn delete<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<(), Error>> {
        forward!(self.client.delete(path), self.partition)
    }

    fn retire_file<'a>(&'a self, path: &'a str) -> FileFuture<'a, Result<(), Error>> {
        forward!(self.client.retire_file(path), self.partition)
    }

    fn rename<'a>(&'a self, from: &'a str, to: &'a str) -> FileFuture<'a, Result<(), Error>> {
        forward!(self.client.rename(from, to), self.partition)
    }

    fn read_range<'a>(
        &'a self,
        path: &'a str,
        revision: Uuid,
        offset: u64,
        length: u32,
    ) -> FileFuture<'a, Result<Bytes, Error>> {
        Box::pin(async move {
            let current = self.client.revision(path).await?;
            if current != revision {
                return Err(Error::StaleRevision);
            }
            let content = Bytes::from(self.client.read(path).await?);
            let start = content.len().min(offset.try_into().expect("test offset"));
            let end = content.len().min(start + length as usize);
            respond(Arc::clone(&self.partition), Ok(content.slice(start..end))).await
        })
    }

    fn begin(&self) -> FileFuture<'_, Result<Box<dyn FileTransactionOperations<String>>, Error>> {
        Box::pin(async move {
            let transaction = self.client.transaction().await?;
            Ok(Box::new(RemoteTransaction {
                transaction,
                partition: Arc::clone(&self.partition),
            }) as Box<dyn FileTransactionOperations<String>>)
        })
    }
}

impl FileTransactionOperations<String> for RemoteTransaction {
    fn entry<'a>(&'a mut self, path: &'a str) -> FileFuture<'a, Result<Entry<String>, Error>> {
        forward!(self.transaction.entry(path), self.partition)
    }

    fn has_content<'a>(&'a mut self, path: &'a str) -> FileFuture<'a, Result<bool, Error>> {
        forward!(self.transaction.has_content(path), self.partition)
    }

    fn read<'a>(&'a mut self, path: &'a str) -> FileFuture<'a, Result<Vec<u8>, Error>> {
        forward!(self.transaction.read(path), self.partition)
    }

    fn create_file<'a>(
        &'a mut self,
        path: &'a str,
    ) -> FileFuture<'a, Result<Entry<String>, Error>> {
        forward!(self.transaction.create_file(path), self.partition)
    }

    fn write<'a>(
        &'a mut self,
        path: &'a str,
        content: &'a [u8],
    ) -> FileFuture<'a, Result<Entry<String>, Error>> {
        forward!(self.transaction.write(path, content), self.partition)
    }

    fn write_at<'a>(
        &'a mut self,
        path: &'a str,
        expected_revision: Uuid,
        offset: u64,
        data: Bytes,
    ) -> FileFuture<'a, Result<Uuid, Error>> {
        forward!(
            self.transaction
                .write_at(path, expected_revision, offset, data),
            self.partition
        )
    }

    fn truncate<'a>(
        &'a mut self,
        path: &'a str,
        expected_revision: Uuid,
        length: u64,
    ) -> FileFuture<'a, Result<Uuid, Error>> {
        forward!(
            self.transaction.truncate(path, expected_revision, length),
            self.partition
        )
    }

    fn append<'a>(
        &'a mut self,
        path: &'a str,
        content: &'a [u8],
    ) -> FileFuture<'a, Result<(), Error>> {
        forward!(self.transaction.append(path, content), self.partition)
    }

    fn create_dir<'a>(&'a mut self, path: &'a str) -> FileFuture<'a, Result<Entry<String>, Error>> {
        forward!(self.transaction.create_dir(path), self.partition)
    }

    fn list<'a>(&'a mut self, path: &'a str) -> FileFuture<'a, Result<Vec<Entry<String>>, Error>> {
        forward!(self.transaction.list(path), self.partition)
    }

    fn scan<'a>(
        &'a mut self,
        path: &'a str,
        cursor: Option<&'a str>,
        limit: u32,
    ) -> FileFuture<'a, Result<ScanPage<String>, Error>> {
        forward!(self.transaction.scan(path, cursor, limit), self.partition)
    }

    fn delete<'a>(&'a mut self, path: &'a str) -> FileFuture<'a, Result<(), Error>> {
        forward!(self.transaction.delete(path), self.partition)
    }

    fn retire_file<'a>(&'a mut self, path: &'a str) -> FileFuture<'a, Result<(), Error>> {
        forward!(self.transaction.retire_file(path), self.partition)
    }

    fn rename<'a>(&'a mut self, from: &'a str, to: &'a str) -> FileFuture<'a, Result<(), Error>> {
        forward!(self.transaction.rename(from, to), self.partition)
    }

    fn commit(self: Box<Self>) -> FileFuture<'static, Result<(), Error>> {
        forward!(self.transaction.commit(), self.partition)
    }

    fn rollback(self: Box<Self>) -> FileFuture<'static, Result<(), Error>> {
        forward!(self.transaction.rollback(), self.partition)
    }
}
