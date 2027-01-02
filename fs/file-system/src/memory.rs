use std::{
    collections::BTreeMap,
    mem::take,
    ops::Bound,
    sync::{Arc, Mutex, MutexGuard},
};

use bytes::Bytes;
use ofdb_kv::Database;
use ofdb_platform::BoxFuture;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    Error,
    content::{ContentStore, Staged, StagedObject},
    managed_copy::{ManagedCopy, Storage},
    root::Root,
};

/// Opens a managed copy that no other open shares. Its data ends with it.
pub fn open() -> Arc<ManagedCopy> {
    let metadata = Database::in_memory();
    let client = metadata.client();
    Arc::new(ManagedCopy::new(
        Box::new(MemoryRoot),
        Some(Storage {
            metadata,
            client,
            content: Arc::new(MemoryContent::default()),
        }),
    ))
}

struct MemoryRoot;

impl Root for MemoryRoot {
    fn retired(&self) -> BoxFuture<'_, Result<bool, Error>> {
        Box::pin(async { Ok(false) })
    }

    fn retire(&self) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async { Ok(()) })
    }

    fn prepare(&mut self) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async { Ok(()) })
    }

    fn remove(&mut self) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async { Ok(()) })
    }
}

type Revisions = BTreeMap<(Uuid, Uuid), Bytes>;

#[derive(Clone, Default)]
struct MemoryContent(Arc<Mutex<Revisions>>);

impl MemoryContent {
    fn revisions(&self) -> MutexGuard<'_, Revisions> {
        self.0.lock().expect("memory content lock")
    }

    fn get(&self, file_id: Uuid, revision: Uuid) -> Result<Bytes, Error> {
        self.revisions()
            .get(&(file_id, revision))
            .cloned()
            .ok_or(Error::ContentUnavailable)
    }
}

impl ContentStore for MemoryContent {
    fn has(&self, file_id: Uuid, revision: Uuid) -> BoxFuture<'_, Result<bool, Error>> {
        Box::pin(async move { Ok(self.revisions().contains_key(&(file_id, revision))) })
    }

    fn content_len(&self, file_id: Uuid, revision: Uuid) -> BoxFuture<'_, Result<u64, Error>> {
        Box::pin(async move { Ok(self.get(file_id, revision)?.len() as u64) })
    }

    fn read(&self, file_id: Uuid, revision: Uuid) -> BoxFuture<'_, Result<Vec<u8>, Error>> {
        Box::pin(async move { Ok(self.get(file_id, revision)?.to_vec()) })
    }

    fn read_range(
        &self,
        file_id: Uuid,
        revision: Uuid,
        offset: u64,
        length: u32,
    ) -> BoxFuture<'_, Result<Bytes, Error>> {
        Box::pin(async move {
            let bytes = self.get(file_id, revision)?;
            let start = usize::try_from(offset).map_or(bytes.len(), |start| start.min(bytes.len()));
            let end = start.saturating_add(length as usize).min(bytes.len());
            Ok(bytes.slice(start..end))
        })
    }

    fn stage(
        &self,
        file_id: Uuid,
        revision: Uuid,
    ) -> BoxFuture<'_, Result<Box<dyn StagedObject>, Error>> {
        Box::pin(async move {
            Ok(Box::new(MemoryStaged {
                content: self.clone(),
                address: (file_id, revision),
                bytes: Vec::new(),
                committed: false,
            }) as Box<dyn StagedObject>)
        })
    }

    fn remove(&self, file_id: Uuid) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async move {
            let mut revisions = self.revisions();
            let stored: Vec<_> = revisions
                .range((Bound::Included((file_id, Uuid::nil())), Bound::Unbounded))
                .map(|(address, _)| *address)
                .take_while(|(id, _)| *id == file_id)
                .collect();
            for address in stored {
                revisions.remove(&address);
            }
            drop(revisions);
            Ok(())
        })
    }
}

struct MemoryStaged {
    content: MemoryContent,
    address: (Uuid, Uuid),
    bytes: Vec<u8>,
    committed: bool,
}

impl MemoryStaged {
    fn resize(&mut self, length: usize) -> Result<(), Error> {
        self.bytes
            .try_reserve(length.saturating_sub(self.bytes.len()))
            .map_err(|_error| Error::ContentTooLarge)?;
        self.bytes.resize(length, 0);
        Ok(())
    }
}

impl Staged for MemoryStaged {
    fn write<'a>(&'a mut self, bytes: &'a [u8]) -> BoxFuture<'a, Result<(), Error>> {
        self.write_end(bytes)
    }

    fn copy_from(&mut self, file_id: Uuid, revision: Uuid) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async move {
            self.bytes = self.content.get(file_id, revision)?.to_vec();
            Ok(())
        })
    }

    fn write_at<'a>(
        &'a mut self,
        offset: u64,
        bytes: &'a [u8],
    ) -> BoxFuture<'a, Result<(), Error>> {
        Box::pin(async move {
            let start = usize::try_from(offset).map_err(|_error| Error::ContentTooLarge)?;
            let end = start
                .checked_add(bytes.len())
                .ok_or(Error::ContentTooLarge)?;
            self.resize(end.max(self.bytes.len()))?;
            self.bytes[start..end].copy_from_slice(bytes);
            Ok(())
        })
    }

    fn write_end<'a>(&'a mut self, bytes: &'a [u8]) -> BoxFuture<'a, Result<(), Error>> {
        Box::pin(async move {
            self.bytes.extend_from_slice(bytes);
            Ok(())
        })
    }

    fn truncate(&mut self, length: u64) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async move {
            self.resize(usize::try_from(length).map_err(|_error| Error::ContentTooLarge)?)
        })
    }

    fn digest(&mut self) -> BoxFuture<'_, Result<[u8; 32], Error>> {
        Box::pin(async { Ok(Sha256::digest(&self.bytes).into()) })
    }

    fn sync(&mut self) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async { Ok(()) })
    }

    fn publish(&mut self) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async move {
            self.content
                .revisions()
                .insert(self.address, Bytes::from(take(&mut self.bytes)));
            Ok(())
        })
    }

    fn commit(&mut self) {
        self.committed = true;
    }
}

impl Drop for MemoryStaged {
    fn drop(&mut self) {
        if !self.committed {
            self.content.revisions().remove(&self.address);
        }
    }
}
