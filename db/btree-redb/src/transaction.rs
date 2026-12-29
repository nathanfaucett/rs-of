use core::fmt;
use std::{
    future::ready,
    marker::PhantomData,
    ops::{Bound, RangeBounds},
    sync::Arc,
};

use async_lock::{Mutex, MutexGuardArc};
use async_stream::stream;
use futures::Stream;
use redb::{Database, ReadableTable, Table, TableDefinition, TableHandle, WriteTransaction};

use btree::{BTreeError, BTreeRead, BTreeResult, BTreeTransaction, ChangeSignal};

use crate::{
    changes::Mutations,
    key::Key,
    read_budget::{Borrowed, ReadBudget},
    redb::{RedbKey, RedbValue, table_definition},
    shared_transaction::SharedWriteTransaction,
    value::Value,
};

type BorrowedTable<'a, K, V> = Table<'a, Borrowed<Key<K>>, Borrowed<Value<V>>>;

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
        let existed = match &self.backend {
            WriteBackend::Shared(transaction) => transaction.drop_table::<K, V>(name)?,
            WriteBackend::Native { inner, .. } => inner
                .delete_table(table_definition::<K, V>(name))
                .map_err(BTreeError::custom)?,
        };
        self.record_table(name, existed, false);
        Ok(existed)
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
        admission: MutexGuardArc<()>,
        changes: ChangeSignal,
    ) -> Self {
        Self {
            backend: WriteBackend::Native {
                inner: Box::new(inner),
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
            None => self
                .native_inner()
                .list_tables()
                .map_err(BTreeError::custom)?
                .any(|table| table.name() == name),
        };
        let table = self
            .native_inner()
            .open_table(table_definition::<K, V>(name))
            .map_err(BTreeError::custom)?;
        self.record_table(name, exists, true);
        Ok(table)
    }

    fn open_existing_table<K: RedbKey, V: RedbValue>(
        &self,
        name: &str,
    ) -> BTreeResult<Option<BorrowedTable<'_, K, V>>> {
        if !self
            .native_inner()
            .list_tables()
            .map_err(BTreeError::custom)?
            .any(|table| table.name() == name)
        {
            return Ok(None);
        }
        self.native_inner()
            .open_table(TableDefinition::<Borrowed<Key<K>>, Borrowed<Value<V>>>::new(name))
            .map(Some)
            .map_err(BTreeError::custom)
    }

    #[inline(never)]
    fn read_value<K: RedbKey, V: RedbValue>(&self, name: &str, key: &K) -> BTreeResult<Option<V>> {
        if let WriteBackend::Shared(transaction) = &self.backend {
            return transaction.get::<K, V>(name, key, &self.read_budget);
        }
        let Some(table) = self.open_existing_table::<K, V>(name)? else {
            return Ok(None);
        };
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

    #[inline(never)]
    fn read_range<K: RedbKey, V: RedbValue, R: RangeBounds<K>>(
        &self,
        name: &str,
        range: R,
    ) -> BTreeResult<Vec<(K, V)>> {
        if let WriteBackend::Shared(transaction) = &self.backend {
            return transaction.range::<K, V, R>(name, range, &self.read_budget);
        }
        let Some(table) = self.open_existing_table::<K, V>(name)? else {
            return Ok(Vec::new());
        };
        let bound = |bound| match bound {
            Bound::Included(key) => Bound::Included(K::as_bytes(key).as_ref().to_vec()),
            Bound::Excluded(key) => Bound::Excluded(K::as_bytes(key).as_ref().to_vec()),
            Bound::Unbounded => Bound::Unbounded,
        };
        let bounds = (bound(range.start_bound()), bound(range.end_bound()));
        let results = table
            .range::<&[u8]>((
                bounds.0.as_ref().map(Vec::as_slice),
                bounds.1.as_ref().map(Vec::as_slice),
            ))
            .map_err(BTreeError::custom)?;
        let mut entries = Vec::new();
        for result in results {
            let (key, value) = result.map_err(BTreeError::custom)?;
            let key = key.value();
            let value = value.value();
            self.read_budget
                .charge(key.len().saturating_add(value.len()))?;
            entries.push((K::from_bytes(key), V::from_bytes(value)));
        }
        Ok(entries)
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
        let invalidations = self.mutations.invalidations(self.invalidation_filter);
        let shared_admission = match &self.backend {
            WriteBackend::Shared(transaction) => transaction.writer_admission().await,
            WriteBackend::Native { .. } => None,
        };
        let admission = match self.backend {
            WriteBackend::Native {
                inner,
                _admission: admission,
            } => {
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
        self.changes.committed_with(invalidations);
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
        stream! {
            let entries = self.tx.native().read_range::<K, V, R>(&self.name, range)?;
            for entry in entries { yield Ok(entry); }
        }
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
        stream! {
            let mut keys = Vec::new();
            for (key, value) in self.tx.native().read_range::<K,V,R>(&self.name, range)? {
                keys.push((key.clone(), V::as_bytes(&value).as_ref().to_vec()));
                yield Ok((key, value));
            }
            for (key, old) in keys {
                self.tx.native().write_known::<K,V>(&self.name, &key, Some(old), None)?;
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
