use core::{future::ready, ops::Bound};

#[cfg(not(feature = "std"))]
use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::{String, ToString},
    sync::Arc,
    vec::Vec,
};
#[cfg(feature = "std")]
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use platform::MaybeSend;

use async_lock::RwLock;

use futures::Stream;

#[cfg(feature = "std")]
use btree::CommitOrigin;

use crate::{
    EngineError, EngineResult,
    kernel::{Kernel, ReadTransaction, WriteTransaction},
    overlay::{Overlay, Range},
};

type Tables = BTreeMap<String, BTreeMap<Vec<u8>, Vec<u8>>>;

#[derive(Debug)]
struct State {
    revision: u64,
    tables: Arc<Tables>,
    overlay: Option<Overlay>,
}

#[derive(Clone, Debug)]
pub struct InMemoryKernel {
    state: Arc<RwLock<State>>,
    #[cfg(feature = "std")]
    changes: btree::ChangeSignal,
}

impl InMemoryKernel {
    /// A kernel that reads through to `base` and keeps its own writes in memory.
    /// `base` is never written.
    #[must_use]
    pub fn over(base: impl Kernel + 'static) -> Self {
        Self {
            state: Arc::new(RwLock::new(State {
                revision: 0,
                tables: Arc::new(Tables::new()),
                overlay: Some(Overlay::new(base)),
            })),
            #[cfg(feature = "std")]
            changes: btree::ChangeSignal::default(),
        }
    }

    #[cfg(feature = "std")]
    #[must_use]
    pub fn subscribe_changes(&self) -> btree::ChangeSubscription {
        self.changes.subscribe()
    }

    #[cfg(feature = "std")]
    #[must_use]
    pub fn subscribe_local_commits(&self) -> btree::ChangeSubscription {
        self.changes.subscribe_local_commits()
    }

    #[cfg(feature = "std")]
    #[must_use]
    pub fn change_signal(&self) -> btree::ChangeSignal {
        self.changes.clone()
    }

    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Arc::new(RwLock::new(State {
                revision: 0,
                tables: Arc::new(Tables::new()),
                overlay: None,
            })),
            #[cfg(feature = "std")]
            changes: btree::ChangeSignal::default(),
        }
    }
}

impl Default for InMemoryKernel {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug)]
pub struct InMemoryKernelReadTransaction {
    tables: Arc<Tables>,
    overlay: Option<Overlay>,
}

#[derive(Debug)]
pub struct InMemoryKernelTransaction {
    state: Arc<RwLock<State>>,
    revision: u64,
    tables: Tables,
    overlay: Option<Overlay>,
    touched_tables: BTreeSet<String>,
    touched_keys: BTreeSet<(String, Vec<u8>)>,
    #[cfg(feature = "std")]
    origin: CommitOrigin,
    #[cfg(feature = "std")]
    derived_tables: BTreeSet<String>,
    #[cfg(feature = "std")]
    key_invalidations: BTreeMap<(String, Vec<u8>), Option<Vec<u8>>>,
    #[cfg(feature = "std")]
    changes: btree::ChangeSignal,
}

impl Kernel for InMemoryKernel {
    type ReadTransaction = InMemoryKernelReadTransaction;
    type WriteTransaction = InMemoryKernelTransaction;

    #[cfg(feature = "std")]
    fn subscribe_changes(&self) -> Option<btree::ChangeSubscription> {
        Some(Self::subscribe_changes(self))
    }

    #[cfg(feature = "std")]
    fn subscribe_local_commits(&self) -> Option<btree::ChangeSubscription> {
        Some(Self::subscribe_local_commits(self))
    }

    #[cfg(feature = "std")]
    fn change_signal(&self) -> Option<btree::ChangeSignal> {
        Some(Self::change_signal(self))
    }

    async fn read_transaction(&self) -> EngineResult<Self::ReadTransaction> {
        let state = self.state.read().await;
        Ok(InMemoryKernelReadTransaction {
            tables: Arc::clone(&state.tables),
            overlay: state.overlay.clone(),
        })
    }

    async fn write_transaction(&self) -> EngineResult<Self::WriteTransaction> {
        let state = self.state.read().await;
        Ok(InMemoryKernelTransaction {
            state: Arc::clone(&self.state),
            revision: state.revision,
            tables: (*state.tables).clone(),
            overlay: state.overlay.clone(),
            touched_tables: BTreeSet::new(),
            touched_keys: BTreeSet::new(),
            #[cfg(feature = "std")]
            origin: CommitOrigin::LocalClient,
            #[cfg(feature = "std")]
            derived_tables: BTreeSet::new(),
            #[cfg(feature = "std")]
            key_invalidations: BTreeMap::new(),
            #[cfg(feature = "std")]
            changes: self.changes.clone(),
        })
    }
}

async fn get(
    tables: &Tables,
    overlay: Option<&Overlay>,
    table: &str,
    key: &[u8],
) -> EngineResult<Option<Vec<u8>>> {
    match (tables.get(table).and_then(|rows| rows.get(key)), overlay) {
        (Some(value), _) => Ok(Some(value.clone())),
        (None, Some(overlay)) => overlay.get(table, key).await,
        (None, None) => Ok(None),
    }
}

fn scan<'a>(
    tables: &'a Tables,
    overlay: Option<&'a Overlay>,
    table: &'a str,
    range: Range,
) -> impl Stream<Item = EngineResult<(Vec<u8>, Vec<u8>)>> + MaybeSend + 'a {
    async_stream::stream! {
        let written = tables.get(table);
        if let Some(overlay) = overlay {
            let entries = overlay.range(table, range, written);
            futures::pin_mut!(entries);
            while let Some(entry) = futures::StreamExt::next(&mut entries).await {
                yield entry;
            }
        } else if let Some(rows) = written {
            for (key, value) in rows.range(range) {
                yield Ok((key.clone(), value.clone()));
            }
        }
    }
}

const EVERY_KEY: Range = (Bound::Unbounded, Bound::Unbounded);

impl InMemoryKernelTransaction {
    fn table_mut(&mut self, table: &str) -> EngineResult<&mut BTreeMap<Vec<u8>, Vec<u8>>> {
        if self.overlay.is_some() {
            return Ok(self.tables.entry(table.to_string()).or_default());
        }
        self.tables
            .get_mut(table)
            .ok_or_else(|| EngineError::custom("Table not found"))
    }
}

impl ReadTransaction for InMemoryKernelReadTransaction {
    fn get_bytes(
        &self,
        table: &str,
        key: &[u8],
    ) -> impl Future<Output = EngineResult<Option<Vec<u8>>>> + MaybeSend {
        get(&self.tables, self.overlay.as_ref(), table, key)
    }

    fn scan_bytes<'a>(
        &'a self,
        table: &'a str,
    ) -> impl Stream<Item = EngineResult<(Vec<u8>, Vec<u8>)>> + MaybeSend + 'a {
        scan(&self.tables, self.overlay.as_ref(), table, EVERY_KEY)
    }

    fn scan_bytes_range<'a>(
        &'a self,
        table: &'a str,
        range: Range,
    ) -> impl Stream<Item = EngineResult<(Vec<u8>, Vec<u8>)>> + MaybeSend + 'a {
        scan(&self.tables, self.overlay.as_ref(), table, range)
    }
}

impl ReadTransaction for InMemoryKernelTransaction {
    fn get_bytes(
        &self,
        table: &str,
        key: &[u8],
    ) -> impl Future<Output = EngineResult<Option<Vec<u8>>>> + MaybeSend {
        get(&self.tables, self.overlay.as_ref(), table, key)
    }

    fn scan_bytes<'a>(
        &'a self,
        table: &'a str,
    ) -> impl Stream<Item = EngineResult<(Vec<u8>, Vec<u8>)>> + MaybeSend + 'a {
        scan(&self.tables, self.overlay.as_ref(), table, EVERY_KEY)
    }

    fn scan_bytes_range<'a>(
        &'a self,
        table: &'a str,
        range: Range,
    ) -> impl Stream<Item = EngineResult<(Vec<u8>, Vec<u8>)>> + MaybeSend + 'a {
        scan(&self.tables, self.overlay.as_ref(), table, range)
    }
}

impl WriteTransaction for InMemoryKernelTransaction {
    fn ensure_table(&mut self, table: &str) -> impl Future<Output = EngineResult<()>> + MaybeSend {
        if !self.tables.contains_key(table) {
            self.touched_tables.insert(table.to_string());
        }
        self.tables.entry(table.to_string()).or_default();
        ready(Ok(()))
    }

    fn drop_table(&mut self, table: &str) -> impl Future<Output = EngineResult<()>> + MaybeSend {
        self.touched_tables.insert(table.to_string());
        let removed = self.tables.remove(table);
        ready(self.overlay.as_mut().map_or_else(
            || {
                removed
                    .map(|_| ())
                    .ok_or_else(|| EngineError::custom("Table not found"))
            },
            |overlay| {
                overlay.dropped(table);
                Ok(())
            },
        ))
    }

    fn put_bytes(
        &mut self,
        table: &str,
        key: Vec<u8>,
        value: Vec<u8>,
    ) -> impl Future<Output = EngineResult<()>> + MaybeSend {
        self.touched_keys.insert((table.to_string(), key.clone()));
        if let Some(overlay) = &mut self.overlay {
            overlay.wrote(table, &key);
        }
        ready(self.table_mut(table).map(|table| {
            table.insert(key, value);
        }))
    }

    async fn remove_bytes(&mut self, table: &str, key: &[u8]) -> EngineResult<Option<Vec<u8>>> {
        self.touched_keys.insert((table.to_string(), key.to_vec()));
        let previous = get(&self.tables, self.overlay.as_ref(), table, key).await?;
        if let Some(overlay) = &mut self.overlay {
            overlay.removed(table, key);
        }
        self.table_mut(table)?.remove(key);
        Ok(previous)
    }

    fn set_commit_origin(&mut self, origin: btree::CommitOrigin) {
        #[cfg(feature = "std")]
        {
            self.origin = origin;
        }
        #[cfg(not(feature = "std"))]
        let _ = origin;
    }

    fn mark_derived_table(&mut self, table: &str) {
        #[cfg(feature = "std")]
        {
            self.derived_tables.insert(table.to_string());
        }
        #[cfg(not(feature = "std"))]
        let _ = table;
    }

    fn set_key_invalidation(
        &mut self,
        table: &str,
        physical_key: &[u8],
        logical_key: Option<Vec<u8>>,
    ) {
        #[cfg(feature = "std")]
        {
            self.key_invalidations
                .insert((table.to_string(), physical_key.to_vec()), logical_key);
        }
        #[cfg(not(feature = "std"))]
        let _ = (table, physical_key, logical_key);
    }

    async fn commit(self) -> EngineResult<()> {
        self.commit_checked(|| ready(Ok(()))).await
    }

    async fn commit_checked<Q, U, E>(self, check: Q) -> Result<(), E>
    where
        Q: FnOnce() -> U + MaybeSend,
        U: Future<Output = Result<(), E>> + MaybeSend,
        E: From<EngineError> + MaybeSend,
    {
        let Self {
            state,
            revision,
            tables,
            overlay,
            touched_tables,
            touched_keys,
            #[cfg(feature = "std")]
            origin,
            #[cfg(feature = "std")]
            derived_tables,
            #[cfg(feature = "std")]
            key_invalidations,
            #[cfg(feature = "std")]
            changes,
        } = self;
        if touched_tables.is_empty() && touched_keys.is_empty() {
            return check().await;
        }
        let mut state = state.write().await;
        if state.revision != revision {
            return Err(EngineError::custom("Transaction conflict").into());
        }
        #[cfg(feature = "std")]
        let invalidations = {
            let raw = touched_tables
                .iter()
                .filter(|table| state.tables.contains_key(*table) && !tables.contains_key(*table))
                .map(|table| btree::StorageInvalidation::Table(table.clone()))
                .chain(
                    touched_keys
                        .iter()
                        .filter(|(table, key)| {
                            state.tables.get(table).and_then(|rows| rows.get(key))
                                != tables.get(table).and_then(|rows| rows.get(key))
                        })
                        .map(|(table, key)| btree::StorageInvalidation::Key {
                            table: table.clone(),
                            key: key.clone(),
                        }),
                )
                .collect::<Vec<_>>();
            crate::filter_sql_invalidations(origin, raw, &derived_tables, &key_invalidations, None)
        };
        #[cfg(not(feature = "std"))]
        let _ = (touched_tables, touched_keys);
        check().await?;
        state.tables = Arc::new(tables);
        state.overlay = overlay;
        state.revision += 1;
        #[cfg(feature = "std")]
        changes.committed_with_origin(origin, invalidations);
        drop(state);
        Ok(())
    }

    fn rollback(self) -> impl Future<Output = EngineResult<()>> + MaybeSend {
        ready(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use core::ops::Bound;

    use futures::{StreamExt, executor::block_on};

    use super::InMemoryKernel;
    use crate::{Kernel, ReadTransaction, WriteTransaction};

    #[test]
    fn read_transaction_is_isolated_and_does_not_block_concurrent_writer() {
        block_on(async {
            let kernel = InMemoryKernel::new();
            let mut seed = kernel.write_transaction().await.expect("seed");
            seed.ensure_table("items").await.expect("ensure");
            seed.put_bytes("items", b"k1".to_vec(), b"v1".to_vec())
                .await
                .expect("put");
            seed.commit().await.expect("commit");

            let reader = kernel.read_transaction().await.expect("read snapshot");
            let mut writer = kernel.write_transaction().await.expect("writer");
            writer
                .put_bytes("items", b"k1".to_vec(), b"v2".to_vec())
                .await
                .expect("overwrite");
            writer.commit().await.expect("commit while reader open");

            assert_eq!(
                reader.get_bytes("items", b"k1").await.expect("read v1"),
                Some(b"v1".to_vec())
            );
            assert_eq!(
                reader.get_bytes("missing", b"k1").await.expect("missing"),
                None
            );
            let fresh = kernel.read_transaction().await.expect("fresh");
            assert_eq!(
                fresh.get_bytes("items", b"k1").await.expect("read v2"),
                Some(b"v2".to_vec())
            );
        });
    }

    #[test]
    fn missing_table_reads_are_empty_and_do_not_stage_creation() {
        block_on(async {
            let kernel = InMemoryKernel::new();
            let reader = kernel.read_transaction().await.expect("read snapshot");
            assert_eq!(
                reader
                    .get_bytes("missing", b"key")
                    .await
                    .expect("missing key"),
                None
            );
            assert!(
                reader
                    .scan_bytes("missing")
                    .collect::<Vec<_>>()
                    .await
                    .is_empty()
            );
            assert!(
                reader
                    .scan_bytes_range(
                        "missing",
                        (
                            Bound::Included(b"a".to_vec()),
                            Bound::Excluded(b"z".to_vec())
                        )
                    )
                    .collect::<Vec<_>>()
                    .await
                    .is_empty()
            );
            let mut writer = kernel
                .write_transaction()
                .await
                .expect("independent writer");
            writer
                .ensure_table("empty")
                .await
                .expect("intentional empty table");
            writer.commit().await.expect("commit DDL");
        });
    }

    #[test]
    fn overlay_reads_through_and_never_writes_its_base() {
        block_on(async {
            let base = InMemoryKernel::new();
            let mut seed = base.write_transaction().await.expect("seed");
            seed.ensure_table("items").await.expect("ensure");
            for key in [b"a", b"b", b"c"] {
                seed.put_bytes("items", key.to_vec(), b"base".to_vec())
                    .await
                    .expect("put");
            }
            seed.commit().await.expect("commit");

            let overlay = InMemoryKernel::over(base.clone());
            let mut writer = overlay.write_transaction().await.expect("writer");
            writer
                .put_bytes("items", b"b".to_vec(), b"new".to_vec())
                .await
                .expect("replace");
            assert_eq!(
                writer.remove_bytes("items", b"c").await.expect("remove"),
                Some(b"base".to_vec())
            );
            writer
                .put_bytes("items", b"d".to_vec(), b"added".to_vec())
                .await
                .expect("append");
            writer.commit().await.expect("commit overlay");

            let entries = |kernel: InMemoryKernel| async move {
                let reader = kernel.read_transaction().await.expect("read");
                reader
                    .scan_bytes("items")
                    .map(|row| row.expect("entry"))
                    .collect::<Vec<_>>()
                    .await
            };
            assert_eq!(
                entries(overlay).await,
                [
                    (b"a".to_vec(), b"base".to_vec()),
                    (b"b".to_vec(), b"new".to_vec()),
                    (b"d".to_vec(), b"added".to_vec())
                ]
            );
            assert_eq!(entries(base).await.len(), 3);
        });
    }

    #[test]
    fn logical_names_are_isolated() {
        block_on(async {
            let kernel = InMemoryKernel::new();
            let first = "first";
            let second = "second";
            let key = b"key";

            let mut transaction = kernel.write_transaction().await.expect("write transaction");
            transaction.ensure_table(first).await.expect("ensure first");
            transaction
                .ensure_table(second)
                .await
                .expect("ensure second");
            transaction
                .put_bytes(first, key.to_vec(), b"first".to_vec())
                .await
                .expect("put first");
            transaction.commit().await.expect("commit first");

            let transaction = kernel.read_transaction().await.expect("read transaction");
            assert_eq!(
                transaction.get_bytes(first, key).await.expect("get first"),
                Some(b"first".to_vec())
            );
            assert_eq!(
                transaction
                    .get_bytes(second, key)
                    .await
                    .expect("get second"),
                None
            );
        });
    }

    #[test]
    fn byte_range_scan_returns_only_ordered_matching_keys() {
        block_on(async {
            let kernel = InMemoryKernel::new();
            let mut transaction = kernel.write_transaction().await.expect("write transaction");
            transaction
                .ensure_table("range")
                .await
                .expect("ensure range");
            for key in [b"a".as_slice(), b"b", b"c", b"d"] {
                transaction
                    .put_bytes("range", key.to_vec(), key.to_vec())
                    .await
                    .expect("put range entry");
            }
            let rows = transaction
                .scan_bytes_range(
                    "range",
                    (
                        Bound::Included(b"b".to_vec()),
                        Bound::Excluded(b"d".to_vec()),
                    ),
                )
                .map(|row| row.expect("range entry").0)
                .collect::<Vec<_>>()
                .await;
            assert_eq!(rows, [b"b".to_vec(), b"c".to_vec()]);
        });
    }
}
