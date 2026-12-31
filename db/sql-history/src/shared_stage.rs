use alloc::{
    collections::VecDeque,
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::ops::Bound;
use std::{
    io, mem,
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
        mpsc::{SyncSender, sync_channel},
    },
    thread,
};

use btree::{BTree, BTreeRead, BTreeTransaction};
use btree_redb::internal::SharedNamespace;
use futures::{StreamExt, executor::block_on, pin_mut};

use crate::{FileSyncStage, FileSyncStageFactory, SyncStage, SyncStageFactory};

const MAX_SHARED_STAGES: usize = 128;
const SHARED_STAGE_FLUSH_RECORDS: usize = 64;
const SHARED_STAGE_FLUSH_BYTES: usize = 256 * 1024;
static ACTIVE_SHARED_STAGES: AtomicUsize = AtomicUsize::new(0);
static CLEANUP: OnceLock<io::Result<SyncSender<Cleanup>>> = OnceLock::new();

#[derive(Debug)]
struct StageSlot;

impl StageSlot {
    fn reserve() -> io::Result<Self> {
        cleanup_sender()?;
        let mut active = ACTIVE_SHARED_STAGES.load(Ordering::Relaxed);
        loop {
            if active >= MAX_SHARED_STAGES {
                return Err(io::Error::other("shared SQL stage limit reached"));
            }
            match ACTIVE_SHARED_STAGES.compare_exchange_weak(
                active,
                active + 1,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(current) => active = current,
            }
        }
        Ok(Self)
    }
}

impl Drop for StageSlot {
    fn drop(&mut self) {
        ACTIVE_SHARED_STAGES.fetch_sub(1, Ordering::Relaxed);
    }
}

struct Cleanup {
    namespace: SharedNamespace,
    table: String,
    _slot: StageSlot,
}

fn cleanup_sender() -> io::Result<&'static SyncSender<Cleanup>> {
    CLEANUP
        .get_or_init(|| {
            let (send, receive) = sync_channel::<Cleanup>(MAX_SHARED_STAGES);
            thread::Builder::new()
                .name("ofdb-sql-stage-cleanup".into())
                .spawn(move || {
                    for job in receive {
                        let _ = block_on(job.namespace.remove_table(&job.table));
                    }
                })?;
            Ok(send)
        })
        .as_ref()
        .map_err(|error| io::Error::new(error.kind(), error.to_string()))
}

#[derive(Debug)]
pub enum NativeSyncStageFactory {
    File(FileSyncStageFactory),
    Shared(SharedNamespace),
}

impl From<FileSyncStageFactory> for NativeSyncStageFactory {
    fn from(factory: FileSyncStageFactory) -> Self {
        Self::File(factory)
    }
}

impl NativeSyncStageFactory {
    #[must_use]
    pub const fn shared(namespace: SharedNamespace) -> Self {
        Self::Shared(namespace)
    }
}

#[derive(Debug)]
pub enum NativeSyncStage {
    File(FileSyncStage),
    Shared(SharedSyncStage),
}

impl SyncStageFactory for NativeSyncStageFactory {
    type Stage = NativeSyncStage;
    type Error = io::Error;

    async fn create(&self) -> io::Result<Self::Stage> {
        match self {
            Self::File(factory) => factory.create().await.map(NativeSyncStage::File),
            Self::Shared(namespace) => {
                namespace.check()?;
                Ok(NativeSyncStage::Shared(SharedSyncStage {
                    namespace: namespace.clone(),
                    table: format!("stage:{}", uuid::Uuid::now_v7()),
                    pending: Vec::new(),
                    pending_bytes: 0,
                    flushed_count: 0,
                    next: 0,
                    read_buffer: VecDeque::new(),
                    finished: false,
                    slot: Some(StageSlot::reserve()?),
                }))
            }
        }
    }
}

#[derive(Debug)]
pub struct SharedSyncStage {
    namespace: SharedNamespace,
    table: String,
    pending: Vec<(u64, Vec<u8>)>,
    pending_bytes: usize,
    flushed_count: u64,
    next: u64,
    read_buffer: VecDeque<Vec<u8>>,
    finished: bool,
    slot: Option<StageSlot>,
}

impl SharedSyncStage {
    #[allow(
        clippy::significant_drop_tightening,
        reason = "commit consumes the transaction before returning"
    )]
    async fn flush_pending(&mut self) -> io::Result<()> {
        if self.pending.is_empty() {
            return Ok(());
        }
        self.namespace.check()?;
        let tree = self.namespace.tree(&self.table);
        let mut transaction = tree.transaction().await.map_err(io::Error::other)?;
        for (index, record) in self.pending.drain(..) {
            transaction
                .insert(index.to_be_bytes().to_vec(), record)
                .await
                .map_err(io::Error::other)?;
        }
        transaction.commit().await.map_err(io::Error::other)?;
        self.pending_bytes = 0;
        Ok(())
    }

    async fn refill_read_buffer(&mut self) -> io::Result<()> {
        if self.next >= self.flushed_count {
            return Ok(());
        }
        self.namespace.check()?;
        let start = Bound::Included(self.next.to_be_bytes().to_vec());
        let end = Bound::Excluded(self.flushed_count.to_be_bytes().to_vec());
        let tree = self.namespace.tree(&self.table);
        let stream = tree.range((start, end));
        pin_mut!(stream);
        let mut buffered_bytes = 0usize;
        while let Some(entry) = stream.next().await {
            let (_, record) = entry.map_err(io::Error::other)?;
            buffered_bytes = buffered_bytes.saturating_add(record.len());
            self.read_buffer.push_back(record);
            if self.read_buffer.len() >= SHARED_STAGE_FLUSH_RECORDS
                || buffered_bytes >= SHARED_STAGE_FLUSH_BYTES
            {
                break;
            }
        }
        Ok(())
    }
}

impl SyncStage for NativeSyncStage {
    type Error = io::Error;

    async fn append(&mut self, record: Vec<u8>) -> io::Result<()> {
        match self {
            Self::File(stage) => stage.append(record).await,
            Self::Shared(stage) => {
                if stage.finished {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "sync stage is finished",
                    ));
                }
                let index = stage
                    .flushed_count
                    .checked_add(
                        u64::try_from(stage.pending.len())
                            .map_err(|_error| io::Error::other("stage record count overflow"))?,
                    )
                    .ok_or_else(|| io::Error::other("stage record count overflow"))?;
                stage.pending_bytes = stage.pending_bytes.saturating_add(record.len());
                stage.pending.push((index, record));
                if stage.pending.len() >= SHARED_STAGE_FLUSH_RECORDS
                    || stage.pending_bytes >= SHARED_STAGE_FLUSH_BYTES
                {
                    let flushed = stage.pending.len() as u64;
                    stage.flush_pending().await?;
                    stage.flushed_count = stage
                        .flushed_count
                        .checked_add(flushed)
                        .ok_or_else(|| io::Error::other("stage record count overflow"))?;
                }
                Ok(())
            }
        }
    }

    async fn finish(&mut self) -> io::Result<()> {
        match self {
            Self::File(stage) => stage.finish().await,
            Self::Shared(stage) => {
                if !stage.pending.is_empty() {
                    let flushed = stage.pending.len() as u64;
                    stage.flush_pending().await?;
                    stage.flushed_count = stage
                        .flushed_count
                        .checked_add(flushed)
                        .ok_or_else(|| io::Error::other("stage record count overflow"))?;
                }
                stage.finished = true;
                Ok(())
            }
        }
    }

    async fn next_record(&mut self) -> io::Result<Option<Vec<u8>>> {
        match self {
            Self::File(stage) => stage.next_record().await,
            Self::Shared(stage) => {
                if !stage.finished {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "sync stage is not finished",
                    ));
                }
                if stage.next == stage.flushed_count {
                    return Ok(None);
                }
                if stage.read_buffer.is_empty() {
                    stage.refill_read_buffer().await?;
                }
                let record = stage.read_buffer.pop_front().ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "missing sync stage record")
                })?;
                stage.next += 1;
                Ok(Some(record))
            }
        }
    }
}

impl Drop for SharedSyncStage {
    fn drop(&mut self) {
        if self.flushed_count != 0
            && matches!(self.namespace.try_remove_table(&self.table), Ok(false))
        {
            // Each live stage or queued cleanup owns a slot, so cleanup cannot fill the queue.
            let sender = cleanup_sender().expect("stage creation initialized the cleanup worker");
            let job = Cleanup {
                namespace: self.namespace.clone(),
                table: mem::take(&mut self.table),
                _slot: self.slot.take().expect("stage owns one cleanup slot"),
            };
            let _ = sender.try_send(job);
        }
    }
}
