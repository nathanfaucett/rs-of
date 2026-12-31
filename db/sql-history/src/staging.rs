use alloc::{
    format,
    string::{String, ToString},
    sync::Arc,
    vec::Vec,
};
use core::{
    fmt::{self, Display},
    future::ready,
    mem::take,
    sync::atomic::{AtomicUsize, Ordering},
};

use platform::{MaybeSend, MaybeSync};

/// A sequential record sink and single-pass source for one sync phase.
///
/// Implementations must reject writes after `finish` and return records in append order.
pub trait SyncStage: MaybeSend {
    type Error: Display + MaybeSend;

    fn append(
        &mut self,
        record: Vec<u8>,
    ) -> impl Future<Output = Result<(), Self::Error>> + MaybeSend;

    fn finish(&mut self) -> impl Future<Output = Result<(), Self::Error>> + MaybeSend;

    fn next_record(
        &mut self,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, Self::Error>> + MaybeSend;
}

/// Creates independent stages for catalog, data, and recovery records.
pub trait SyncStageFactory: MaybeSend + MaybeSync {
    type Stage: SyncStage;
    type Error: Display + MaybeSend;

    fn is_in_memory(&self) -> bool {
        false
    }

    fn create(&self) -> impl Future<Output = Result<Self::Stage, Self::Error>> + MaybeSend;
}

/// Defers stage creation until the first record arrives.
pub struct LazySyncStage<'a, F: SyncStageFactory> {
    factory: &'a F,
    stage: Option<F::Stage>,
    count: usize,
    finished: bool,
}

impl<F: SyncStageFactory> fmt::Debug for LazySyncStage<'_, F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LazySyncStage")
            .field("created", &self.stage.is_some())
            .field("count", &self.count)
            .field("finished", &self.finished)
            .finish()
    }
}

impl<'a, F: SyncStageFactory> LazySyncStage<'a, F> {
    #[must_use]
    pub const fn new(factory: &'a F) -> Self {
        Self {
            factory,
            stage: None,
            count: 0,
            finished: false,
        }
    }

    #[must_use]
    pub const fn was_created(&self) -> bool {
        self.stage.is_some()
    }

    #[must_use]
    pub const fn record_count(&self) -> usize {
        self.count
    }

    #[must_use]
    pub fn is_in_memory(&self) -> bool {
        self.factory.is_in_memory()
    }
}

impl<F: SyncStageFactory> SyncStage for LazySyncStage<'_, F> {
    type Error = String;

    async fn append(&mut self, record: Vec<u8>) -> Result<(), Self::Error> {
        if self.stage.is_none() {
            self.stage = Some(
                self.factory
                    .create()
                    .await
                    .map_err(|error| ToString::to_string(&error))?,
            );
        }
        let stage = self.stage.as_mut().expect("stage created before append");
        stage
            .append(record)
            .await
            .map_err(|error| ToString::to_string(&error))?;
        self.count = self.count.saturating_add(1);
        Ok(())
    }

    async fn finish(&mut self) -> Result<(), Self::Error> {
        self.finished = true;
        if let Some(stage) = self.stage.as_mut() {
            stage
                .finish()
                .await
                .map_err(|error| ToString::to_string(&error))?;
        }
        Ok(())
    }

    async fn next_record(&mut self) -> Result<Option<Vec<u8>>, Self::Error> {
        let Some(stage) = self.stage.as_mut() else {
            return Ok(None);
        };
        stage
            .next_record()
            .await
            .map_err(|error| ToString::to_string(&error))
    }
}

#[derive(Clone, Debug)]
pub struct MemorySyncStageFactory {
    max_bytes: usize,
    created: Arc<AtomicUsize>,
}

impl MemorySyncStageFactory {
    #[must_use]
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            created: Arc::new(AtomicUsize::new(0)),
        }
    }

    #[must_use]
    pub fn created_count(&self) -> usize {
        self.created.load(Ordering::Relaxed)
    }
}

impl SyncStageFactory for MemorySyncStageFactory {
    type Stage = MemorySyncStage;
    type Error = String;

    fn is_in_memory(&self) -> bool {
        true
    }

    fn create(&self) -> impl Future<Output = Result<Self::Stage, Self::Error>> + MaybeSend {
        self.created.fetch_add(1, Ordering::Relaxed);
        ready(Ok(MemorySyncStage {
            records: Vec::new(),
            next: 0,
            used_bytes: 0,
            max_bytes: self.max_bytes,
            finished: false,
        }))
    }
}

#[derive(Debug)]
pub struct MemorySyncStage {
    records: Vec<Vec<u8>>,
    next: usize,
    used_bytes: usize,
    max_bytes: usize,
    finished: bool,
}

impl SyncStage for MemorySyncStage {
    type Error = String;

    fn append(
        &mut self,
        record: Vec<u8>,
    ) -> impl Future<Output = Result<(), Self::Error>> + MaybeSend {
        ready((|| {
            if self.finished {
                return Err(String::from("sync stage is finished"));
            }
            let next_bytes = self.used_bytes.saturating_add(record.len());
            if next_bytes > self.max_bytes {
                return Err(format!("sync stage exceeds {} bytes", self.max_bytes));
            }
            self.used_bytes = next_bytes;
            self.records.push(record);
            Ok(())
        })())
    }

    fn finish(&mut self) -> impl Future<Output = Result<(), Self::Error>> + MaybeSend {
        self.finished = true;
        ready(Ok(()))
    }

    fn next_record(
        &mut self,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, Self::Error>> + MaybeSend {
        ready((|| {
            if !self.finished {
                return Err(String::from("sync stage is not finished"));
            }
            let Some(record) = self.records.get_mut(self.next) else {
                return Ok(None);
            };
            self.next += 1;
            Ok(Some(take(record)))
        })())
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use futures::executor::block_on;

    use super::{LazySyncStage, MemorySyncStageFactory, SyncStage};

    #[test]
    fn lazy_stage_skips_creation_when_empty_and_creates_once_on_append() {
        block_on(async {
            let factory = MemorySyncStageFactory::new(1024);
            let mut empty = LazySyncStage::new(&factory);
            empty.finish().await.expect("finish empty");
            assert_eq!(empty.next_record().await.expect("empty next"), None);
            assert!(!empty.was_created());
            assert_eq!(factory.created_count(), 0);

            let mut used = LazySyncStage::new(&factory);
            used.append(vec![1, 2]).await.expect("append first");
            used.append(vec![3, 4]).await.expect("append second");
            assert!(used.was_created());
            assert_eq!(used.record_count(), 2);
            assert_eq!(factory.created_count(), 1);
            used.finish().await.expect("finish used");
            assert_eq!(used.next_record().await.expect("first"), Some(vec![1, 2]));
            assert_eq!(used.next_record().await.expect("second"), Some(vec![3, 4]));
            assert_eq!(used.next_record().await.expect("done"), None);
        });
    }
}
