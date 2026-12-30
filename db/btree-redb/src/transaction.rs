use core::fmt;
use std::{
    future::ready,
    marker::PhantomData,
    ops::{Bound, RangeBounds},
    pin::Pin,
    sync::Arc,
};

use async_lock::{Mutex, MutexGuardArc};
use async_stream::stream;
use futures::{Stream, StreamExt, pin_mut, stream};
use redb::{Database, ReadTransaction, ReadableTable, Table, TableDefinition, WriteTransaction};

use btree::{
    BTreeError, BTreeRead, BTreeResult, BTreeTransaction, ChangeSignal, CommitOrigin,
    StorageInvalidation,
};

use crate::{
    changes::Mutations,
    key::Key,
    read_budget::{Borrowed, ReadBudget},
    redb::{RedbKey, RedbValue, table_definition},
    shared_transaction::SharedWriteTransaction,
    value::Value,
};

type BorrowedTableDefinition<'a, K, V> = TableDefinition<'a, Borrowed<Key<K>>, Borrowed<Value<V>>>;
type RangeStream<'a, K, V> = Pin<Box<dyn Stream<Item = BTreeResult<(K, V)>> + Send + 'a>>;

#[derive(Debug)]
pub struct NativeReadTransaction {
    snapshot: ReadTransaction,
    pub read_budget: ReadBudget,
}

fn encode_bounds<K: RedbKey, R: RangeBounds<K>>(range: R) -> (Bound<Vec<u8>>, Bound<Vec<u8>>) {
    let encode = |bound: Bound<&K>| match bound {
        Bound::Included(key) => Bound::Included(K::as_bytes(key).as_ref().to_vec()),
        Bound::Excluded(key) => Bound::Excluded(K::as_bytes(key).as_ref().to_vec()),
        Bound::Unbounded => Bound::Unbounded,
    };
    (encode(range.start_bound()), encode(range.end_bound()))
}

impl NativeReadTransaction {
    pub const fn new(snapshot: ReadTransaction) -> Self {
        Self {
            snapshot,
            read_budget: ReadBudget::new(),
        }
    }

    #[inline(never)]
    fn read_value<K: RedbKey, V: RedbValue>(&self, name: &str, key: &K) -> BTreeResult<Option<V>> {
        read_snapshot_value::<K, V>(&self.snapshot, name, key, &self.read_budget)
    }

    fn read_range<'a, K: RedbKey, V: RedbValue>(
        &'a self,
        name: &'a str,
        bounds: (Bound<Vec<u8>>, Bound<Vec<u8>>),
    ) -> RangeStream<'a, K, V> {
        Box::pin(read_snapshot_range::<K, V>(
            &self.snapshot,
            name,
            bounds,
            &self.read_budget,
        ))
    }
}

fn read_snapshot_value<K: RedbKey, V: RedbValue>(
    snapshot: &ReadTransaction,
    name: &str,
    key: &K,
    budget: &ReadBudget,
) -> BTreeResult<Option<V>> {
    let table = match snapshot.open_table(BorrowedTableDefinition::<K, V>::new(name)) {
        Ok(table) => table,
        Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
        Err(error) => return Err(BTreeError::custom(error)),
    };
    let key_bytes = K::as_bytes(key);
    table
        .get(key_bytes.as_ref())
        .map_err(BTreeError::custom)?
        .map(|value| {
            let bytes = value.value();
            budget.charge(key_bytes.as_ref().len().saturating_add(bytes.len()))?;
            Ok(V::from_bytes(bytes))
        })
        .transpose()
}

fn read_snapshot_range<'a, K: RedbKey, V: RedbValue>(
    snapshot: &'a ReadTransaction,
    name: &'a str,
    bounds: (Bound<Vec<u8>>, Bound<Vec<u8>>),
    budget: &'a ReadBudget,
) -> impl Stream<Item = BTreeResult<(K, V)>> + Send + use<'a, K, V> {
    let (start, end) = bounds;
    stream! {
        let table = match snapshot.open_table(BorrowedTableDefinition::<K, V>::new(name)) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return,
            Err(error) => {
                yield Err(BTreeError::custom(error));
                return;
            }
        };
        let rows = match table.range::<&[u8]>((
            start.as_ref().map(Vec::as_slice),
            end.as_ref().map(Vec::as_slice),
        )) {
            Ok(rows) => rows,
            Err(error) => {
                yield Err(BTreeError::custom(error));
                return;
            }
        };
        drop(table);
        for result in rows {
            let (key, value) = match result {
                Ok(entry) => entry,
                Err(error) => {
                    yield Err(BTreeError::custom(error));
                    return;
                }
            };
            let key_bytes = key.value();
            let value_bytes = value.value();
            if let Err(error) = budget.charge(key_bytes.len().saturating_add(value_bytes.len())) {
                yield Err(error);
                return;
            }
            yield Ok((K::from_bytes(key_bytes), V::from_bytes(value_bytes)));
        }
    }
}

fn read_dirty_range<'a, K: RedbKey, V: RedbValue>(
    inner: &'a WriteTransaction,
    name: &'a str,
    bounds: (Bound<Vec<u8>>, Bound<Vec<u8>>),
    budget: &'a ReadBudget,
) -> impl Stream<Item = BTreeResult<(K, V)>> + Send + use<'a, K, V> {
    let (mut cursor_start, end) = bounds;
    stream! {
        let mut chunk_limit = 1usize;
        loop {
            let mut chunk = Vec::with_capacity(chunk_limit);
            let mut last_key = None;
            {
                let table = match inner.open_table(BorrowedTableDefinition::<K, V>::new(name)) {
                    Ok(table) => table,
                    Err(error) => {
                        yield Err(BTreeError::custom(error));
                        return;
                    }
                };
                let mut rows = match table.range::<&[u8]>((
                    cursor_start.as_ref().map(Vec::as_slice),
                    end.as_ref().map(Vec::as_slice),
                )) {
                    Ok(rows) => rows,
                    Err(error) => {
                        yield Err(BTreeError::custom(error));
                        return;
                    }
                };
                while chunk.len() < chunk_limit {
                    let Some(result) = rows.next() else {
                        break;
                    };
                    let (key, value) = match result {
                        Ok(entry) => entry,
                        Err(error) => {
                            yield Err(BTreeError::custom(error));
                            return;
                        }
                    };
                    let key_bytes = key.value();
                    let value_bytes = value.value();
                    if let Err(error) = budget.charge(key_bytes.len().saturating_add(value_bytes.len())) {
                        yield Err(error);
                        return;
                    }
                    last_key = Some(key_bytes.to_vec());
                    chunk.push((K::from_bytes(key_bytes), V::from_bytes(value_bytes)));
                }
            }
            let full = chunk.len() == chunk_limit;
            for entry in chunk {
                yield Ok(entry);
            }
            if !full {
                break;
            }
            cursor_start = Bound::Excluded(last_key.expect("full chunk recorded last key"));
            if !budget.is_configured() {
                chunk_limit = match chunk_limit {
                    1 => 16,
                    _ => 64,
                };
            }
        }
    }
}

trait WriteTransactionHandle {
    fn native(&self) -> &NativeWriteTransaction;
    fn commit(self) -> impl Future<Output = BTreeResult<()>> + Send;
    fn rollback(self) -> BTreeResult<()>;
}

#[derive(Debug)]
pub struct NativeWriteTransaction {
    backend: WriteBackend,
    mutations: Mutations,
    pub read_budget: ReadBudget,
    changes: ChangeSignal,
    invalidation_filter: Option<fn(&[u8]) -> bool>,
}

enum WriteBackend {
    Native {
        inner: Box<WriteTransaction>,
        snapshot: ReadTransaction,
        _admission: MutexGuardArc<()>,
    },
    Shared(SharedWriteTransaction),
}

impl fmt::Debug for WriteBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Native { .. } => f
                .debug_struct("WriteBackend::Native")
                .finish_non_exhaustive(),
            Self::Shared(_) => f.debug_tuple("WriteBackend::Shared").finish(),
        }
    }
}

impl NativeWriteTransaction {
    pub fn new_shared(
        database: Arc<Database>,
        admission: Arc<Mutex<()>>,
        changes: ChangeSignal,
    ) -> BTreeResult<Self> {
        Ok(Self {
            backend: WriteBackend::Shared(SharedWriteTransaction::new(database, admission)?),
            mutations: Mutations::default(),
            read_budget: ReadBudget::default(),
            changes,
            invalidation_filter: None,
        })
    }

    pub fn with_invalidation_filter(mut self, filter: Option<fn(&[u8]) -> bool>) -> Self {
        self.invalidation_filter = filter;
        self
    }

    pub fn ensure_table<K: RedbKey, V: RedbValue>(&self, name: &str) -> BTreeResult<()> {
        match &self.backend {
            WriteBackend::Shared(transaction) => transaction.ensure_table::<K, V>(name),
            WriteBackend::Native { .. } => self.open_table::<K, V>(name).map(|_| ()),
        }
    }

    pub fn drop_table<K: RedbKey, V: RedbValue>(&self, name: &str) -> BTreeResult<bool> {
        let (existed_before, existed) = match &self.backend {
            WriteBackend::Shared(transaction) => transaction.drop_table::<K, V>(name)?,
            WriteBackend::Native {
                inner, snapshot, ..
            } => {
                let existed_before = match self.mutations.table_exists(name) {
                    Some(exists) => exists,
                    None => Self::snapshot_has_table::<K, V>(snapshot, name)?,
                };
                let existed = inner
                    .delete_table(table_definition::<K, V>(name))
                    .map_err(BTreeError::custom)?;
                (existed_before, existed)
            }
        };
        self.record_table(name, existed_before, false);
        Ok(existed)
    }

    fn snapshot_has_table<K: RedbKey, V: RedbValue>(
        snapshot: &ReadTransaction,
        name: &str,
    ) -> BTreeResult<bool> {
        match snapshot.open_table(BorrowedTableDefinition::<K, V>::new(name)) {
            Ok(_) => Ok(true),
            Err(redb::TableError::TableDoesNotExist(_)) => Ok(false),
            Err(error) => Err(BTreeError::custom(error)),
        }
    }

    fn native_inner(&self) -> &WriteTransaction {
        match &self.backend {
            WriteBackend::Native { inner, .. } => inner,
            WriteBackend::Shared(_) => {
                unreachable!("shared writes use their transaction overlay")
            }
        }
    }

    fn write_value<K: RedbKey, V: RedbValue>(
        &self,
        name: &str,
        key: &K,
        value: Option<V>,
    ) -> BTreeResult<()> {
        let old = self
            .read_value::<K, V>(name, key)?
            .map(|value| V::as_bytes(&value).as_ref().to_vec());
        self.write_known::<K, V>(name, key, old, value)
    }

    fn write_known<K: RedbKey, V: RedbValue>(
        &self,
        name: &str,
        key: &K,
        old: Option<Vec<u8>>,
        value: Option<V>,
    ) -> BTreeResult<()> {
        let new = value
            .as_ref()
            .map(|value| V::as_bytes(value).as_ref().to_vec());
        if old == new {
            return Ok(());
        }
        match &self.backend {
            WriteBackend::Shared(transaction) => {
                transaction.put::<K, V>(name, key, value.as_ref())?;
            }
            WriteBackend::Native { .. } => {
                let mut table = self.open_table::<K, V>(name)?;
                if let Some(value) = value {
                    table
                        .insert(Key::new(key.clone()), Value::new(value))
                        .map_err(BTreeError::custom)?;
                } else {
                    table
                        .remove(Key::new(key.clone()))
                        .map_err(BTreeError::custom)?;
                }
            }
        }
        self.record(name, K::as_bytes(key).as_ref().to_vec(), old, new);
        Ok(())
    }

    pub fn new(
        inner: WriteTransaction,
        snapshot: ReadTransaction,
        admission: MutexGuardArc<()>,
        changes: ChangeSignal,
    ) -> Self {
        Self {
            backend: WriteBackend::Native {
                inner: Box::new(inner),
                snapshot,
                _admission: admission,
            },
            mutations: Mutations::default(),
            read_budget: ReadBudget::default(),
            changes,
            invalidation_filter: None,
        }
    }

    pub fn open_table<K: RedbKey, V: RedbValue>(
        &self,
        name: &str,
    ) -> BTreeResult<Table<'_, Key<K>, Value<V>>> {
        let exists = match self.mutations.table_exists(name) {
            Some(exists) => exists,
            None => match &self.backend {
                WriteBackend::Native { snapshot, .. } => {
                    Self::snapshot_has_table::<K, V>(snapshot, name)?
                }
                WriteBackend::Shared(_) => {
                    unreachable!("shared writes use their transaction overlay")
                }
            },
        };
        let table = self
            .native_inner()
            .open_table(table_definition::<K, V>(name))
            .map_err(BTreeError::custom)?;
        self.record_table(name, exists, true);
        Ok(table)
    }

    #[inline(never)]
    fn read_value<K: RedbKey, V: RedbValue>(&self, name: &str, key: &K) -> BTreeResult<Option<V>> {
        match &self.backend {
            WriteBackend::Shared(transaction) => {
                transaction.get::<K, V>(name, key, &self.read_budget)
            }
            WriteBackend::Native {
                inner, snapshot, ..
            } => match self.mutations.table_exists(name) {
                Some(false) => Ok(None),
                None => read_snapshot_value::<K, V>(snapshot, name, key, &self.read_budget),
                Some(true) => {
                    let table = inner
                        .open_table(BorrowedTableDefinition::<K, V>::new(name))
                        .map_err(BTreeError::custom)?;
                    let key_bytes = K::as_bytes(key);
                    table
                        .get(key_bytes.as_ref())
                        .map_err(BTreeError::custom)?
                        .map(|value| {
                            let bytes = value.value();
                            self.read_budget
                                .charge(key_bytes.as_ref().len().saturating_add(bytes.len()))?;
                            Ok(V::from_bytes(bytes))
                        })
                        .transpose()
                }
            },
        }
    }

    fn read_range<'a, K: RedbKey, V: RedbValue>(
        &'a self,
        name: &'a str,
        bounds: (Bound<Vec<u8>>, Bound<Vec<u8>>),
    ) -> RangeStream<'a, K, V> {
        match &self.backend {
            WriteBackend::Shared(transaction) => {
                Box::pin(transaction.range::<K, V>(name, bounds, &self.read_budget))
            }
            WriteBackend::Native {
                inner, snapshot, ..
            } => match self.mutations.table_exists(name) {
                Some(false) => Box::pin(stream::empty()),
                None => Box::pin(read_snapshot_range::<K, V>(
                    snapshot,
                    name,
                    bounds,
                    &self.read_budget,
                )),
                Some(true) => Box::pin(read_dirty_range::<K, V>(
                    inner,
                    name,
                    bounds,
                    &self.read_budget,
                )),
            },
        }
    }

    pub fn record(&self, table: &str, key: Vec<u8>, old: Option<Vec<u8>>, new: Option<Vec<u8>>) {
        self.mutations.record(table, key, old, new);
    }

    pub fn record_table(&self, name: &str, old: bool, new: bool) {
        self.mutations.table(name, old, new);
    }

    pub async fn commit(self) -> BTreeResult<()> {
        self.commit_checked(|| ready(Ok::<(), BTreeError>(())))
            .await?
    }

    pub async fn commit_checked<Q, U, E>(self, check: Q) -> BTreeResult<Result<(), E>>
    where
        Q: FnOnce() -> U,
        U: Future<Output = Result<(), E>>,
    {
        self.commit_checked_with_origin(CommitOrigin::LocalClient, |raw| raw, check)
            .await
    }

    pub async fn commit_checked_with_origin<F, Q, U, E>(
        self,
        origin: CommitOrigin,
        map_invalidations: F,
        check: Q,
    ) -> BTreeResult<Result<(), E>>
    where
        F: FnOnce(Vec<StorageInvalidation>) -> Vec<StorageInvalidation>,
        Q: FnOnce() -> U,
        U: Future<Output = Result<(), E>>,
    {
        let shared_admission = match &self.backend {
            WriteBackend::Shared(transaction) => transaction.writer_admission().await,
            WriteBackend::Native { .. } => None,
        };
        let admission = match self.backend {
            WriteBackend::Native {
                inner,
                snapshot,
                _admission: admission,
            } => {
                drop(snapshot);
                if let Err(error) = check().await {
                    inner.abort().map_err(BTreeError::custom)?;
                    return Ok(Err(error));
                }
                inner.commit().map_err(BTreeError::custom)?;
                Some(admission)
            }
            WriteBackend::Shared(inner) => {
                if shared_admission.is_some()
                    && let Err(error) = inner.commit_checked(check).await?
                {
                    return Ok(Err(error));
                }
                shared_admission
            }
        };
        let invalidations =
            map_invalidations(self.mutations.invalidations(self.invalidation_filter));
        self.changes.committed_with_origin(origin, invalidations);
        drop(admission);
        Ok(Ok(()))
    }

    pub fn rollback(self) -> BTreeResult<()> {
        match self.backend {
            WriteBackend::Native { inner, .. } => (*inner).abort().map_err(BTreeError::custom),
            WriteBackend::Shared(_) => Ok(()),
        }
    }
}

impl WriteTransactionHandle for NativeWriteTransaction {
    fn native(&self) -> &NativeWriteTransaction {
        self
    }
    fn commit(self) -> impl Future<Output = BTreeResult<()>> + Send {
        self.commit()
    }
    fn rollback(self) -> BTreeResult<()> {
        self.rollback()
    }
}

impl WriteTransactionHandle for &NativeWriteTransaction {
    fn native(&self) -> &NativeWriteTransaction {
        self
    }
    fn commit(self) -> impl Future<Output = BTreeResult<()>> + Send {
        ready(Ok(()))
    }
    fn rollback(self) -> BTreeResult<()> {
        Ok(())
    }
}

#[derive(Debug)]
pub struct RedbBTreeScopedReadTransaction<'a, K, V> {
    tx: &'a NativeReadTransaction,
    name: String,
    _phantom_marker: PhantomData<fn(K, V)>,
}

impl<'a, K, V> RedbBTreeScopedReadTransaction<'a, K, V> {
    pub fn new(tx: &'a NativeReadTransaction, name: impl Into<String>) -> Self {
        Self {
            tx,
            name: name.into(),
            _phantom_marker: PhantomData,
        }
    }
}

impl<K, V> BTreeRead<K, V> for RedbBTreeScopedReadTransaction<'_, K, V>
where
    K: RedbKey,
    V: RedbValue,
{
    fn get(&self, key: &K) -> impl Future<Output = BTreeResult<Option<V>>> {
        ready(self.tx.read_value::<K, V>(&self.name, key))
    }

    fn range<R>(&self, range: R) -> impl Stream<Item = BTreeResult<(K, V)>> + Send
    where
        R: RangeBounds<K> + Send,
    {
        self.tx
            .read_range::<K, V>(&self.name, encode_bounds::<K, R>(range))
    }
}

#[derive(Debug)]
pub struct RedbBTreeTransactionCore<T, K, V>
where
    T: fmt::Debug,
{
    tx: T,
    name: String,
    _phantom_marker: PhantomData<fn(K, V)>,
}

pub type RedbBTreeTransaction<K, V> = RedbBTreeTransactionCore<NativeWriteTransaction, K, V>;
pub type RedbBTreeScopedTransaction<'a, K, V> =
    RedbBTreeTransactionCore<&'a NativeWriteTransaction, K, V>;

impl<T, K, V> RedbBTreeTransactionCore<T, K, V>
where
    T: fmt::Debug,
{
    pub fn new(tx: T, name: impl Into<String>) -> Self {
        Self {
            tx,
            name: name.into(),
            _phantom_marker: PhantomData,
        }
    }
}

impl<K, V> RedbBTreeTransaction<K, V> {
    /// Sets the cumulative native read budget.
    ///
    /// # Errors
    ///
    /// Returns an error when the budget has already been set.
    pub const fn set_read_limits(&mut self, entries: usize, bytes: usize) -> BTreeResult<()> {
        self.tx.read_budget.set(entries, bytes)
    }
}

impl<T, K, V> BTreeRead<K, V> for RedbBTreeTransactionCore<T, K, V>
where
    T: WriteTransactionHandle + Send + Sync + fmt::Debug,
    K: RedbKey,
    V: RedbValue,
{
    fn get(&self, key: &K) -> impl Future<Output = BTreeResult<Option<V>>> {
        ready(self.tx.native().read_value::<K, V>(&self.name, key))
    }

    fn range<R>(&self, range: R) -> impl Stream<Item = BTreeResult<(K, V)>> + Send
    where
        R: RangeBounds<K> + Send,
    {
        self.tx
            .native()
            .read_range::<K, V>(&self.name, encode_bounds::<K, R>(range))
    }
}

impl<T, K, V> BTreeTransaction<K, V> for RedbBTreeTransactionCore<T, K, V>
where
    T: WriteTransactionHandle + Send + Sync + fmt::Debug,
    K: RedbKey,
    V: RedbValue,
{
    fn insert(&mut self, key: K, value: V) -> impl Future<Output = BTreeResult<()>> {
        ready(
            self.tx
                .native()
                .write_value::<K, V>(&self.name, &key, Some(value)),
        )
    }

    async fn update<F>(&mut self, key: K, update_fn: F) -> BTreeResult<Option<()>>
    where
        F: FnOnce(&mut V) -> BTreeResult<()> + Send,
    {
        let Some(mut value) = self.get(&key).await? else {
            return Ok(None);
        };
        update_fn(&mut value)?;
        self.insert(key, value).await?;
        Ok(Some(()))
    }

    fn remove(&mut self, key: &K) -> impl Future<Output = BTreeResult<Option<V>>> {
        ready((|| {
            let value = self.tx.native().read_value::<K, V>(&self.name, key)?;
            self.tx.native().write_known::<K, V>(
                &self.name,
                key,
                value
                    .as_ref()
                    .map(|value| V::as_bytes(value).as_ref().to_vec()),
                None,
            )?;
            Ok(value)
        })())
    }

    fn remove_range<R>(&mut self, range: R) -> impl Stream<Item = BTreeResult<(K, V)>> + Send
    where
        R: RangeBounds<K> + Send,
    {
        let bounds = encode_bounds::<K, R>(range);
        stream! {
            let mut keys = Vec::new();
            let entries = self.tx.native().read_range::<K, V>(&self.name, bounds);
            pin_mut!(entries);
            while let Some(entry) = entries.next().await {
                let (key, value) = entry?;
                keys.push((key.clone(), V::as_bytes(&value).as_ref().to_vec()));
                yield Ok((key, value));
            }
            for (key, old) in keys {
                self.tx.native().write_known::<K, V>(&self.name, &key, Some(old), None)?;
            }
        }
    }

    fn commit(self) -> impl Future<Output = BTreeResult<()>> {
        self.tx.commit()
    }
    fn rollback(self) -> impl Future<Output = BTreeResult<()>> {
        ready(self.tx.rollback())
    }
}
