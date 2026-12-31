use core::cmp::Ordering;
use std::{
    any::TypeId,
    collections::BTreeMap,
    ops::Bound,
    sync::{Arc, Mutex},
};

use async_lock::{Mutex as AsyncMutex, MutexGuardArc};
use async_stream::stream;
use futures::Stream;
use redb::{ReadableDatabase, ReadableTable, TableDefinition};

use btree::{BTreeError, BTreeResult};

use crate::{
    Key, RedbKey, RedbValue, Value,
    read_budget::{Borrowed, ReadBudget},
    resource::retired_error,
    table_definition,
};

const VERSIONS: TableDefinition<&str, u64> = TableDefinition::new("ofdb.shared.versions");
const RETIRED: TableDefinition<&str, bool> = TableDefinition::new("ofdb.shared.retired");
type Apply = fn(&redb::WriteTransaction, &str, &TableState) -> BTreeResult<()>;

#[derive(Clone, Debug)]
struct RawKey {
    bytes: Vec<u8>,
    compare: fn(&[u8], &[u8]) -> Ordering,
}

impl RawKey {
    fn from_key<K: RedbKey>(key: &K) -> Self {
        Self {
            bytes: K::as_bytes(key).as_ref().to_vec(),
            compare: K::compare,
        }
    }

    fn from_bytes<K: RedbKey>(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            compare: K::compare,
        }
    }
}

impl PartialEq for RawKey {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for RawKey {}

impl PartialOrd for RawKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for RawKey {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.compare)(&self.bytes, &other.bytes)
    }
}

struct TableState {
    types: (TypeId, TypeId),
    version: u64,
    existed_in_snapshot: bool,
    dropped: bool,
    created: bool,
    writes: BTreeMap<RawKey, Option<Vec<u8>>>,
    apply: Apply,
}
pub struct SharedWriteTransaction {
    database: Arc<redb::Database>,
    admission: Arc<AsyncMutex<()>>,
    snapshot: redb::ReadTransaction,
    tables: Mutex<BTreeMap<String, TableState>>,
}
type SnapshotRange<K, V> = redb::Range<'static, Borrowed<Key<K>>, Borrowed<Value<V>>>;
type SnapshotEntry<K, V> = (
    redb::AccessGuard<'static, Borrowed<Key<K>>>,
    redb::AccessGuard<'static, Borrowed<Value<V>>>,
);
type StagedWrite = (Vec<u8>, Option<Vec<u8>>);

const fn slice_bound(bound: &Bound<RawKey>) -> Bound<&[u8]> {
    match bound {
        Bound::Included(key) => Bound::Included(key.bytes.as_slice()),
        Bound::Excluded(key) => Bound::Excluded(key.bytes.as_slice()),
        Bound::Unbounded => Bound::Unbounded,
    }
}

fn bounds_are_empty(start: Bound<&RawKey>, end: Bound<&RawKey>) -> bool {
    match (start, end) {
        (Bound::Included(lower), Bound::Included(upper)) => lower > upper,
        (Bound::Included(lower) | Bound::Excluded(lower), Bound::Excluded(upper))
        | (Bound::Excluded(lower), Bound::Included(upper)) => lower >= upper,
        (Bound::Unbounded, _) | (_, Bound::Unbounded) => false,
    }
}

fn decode_budgeted<K: RedbKey, V: RedbValue>(
    key_bytes: &[u8],
    value_bytes: &[u8],
    budget: &ReadBudget,
) -> BTreeResult<(K, V)> {
    budget.charge(key_bytes.len().saturating_add(value_bytes.len()))?;
    Ok((K::from_bytes(key_bytes), V::from_bytes(value_bytes)))
}

fn next_snapshot_entry<K: RedbKey, V: RedbValue>(
    snapshot_iter: &mut Option<SnapshotRange<K, V>>,
) -> BTreeResult<Option<SnapshotEntry<K, V>>> {
    snapshot_iter
        .as_mut()
        .and_then(Iterator::next)
        .transpose()
        .map_err(BTreeError::custom)
}

impl SharedWriteTransaction {
    pub fn new(database: Arc<redb::Database>, admission: Arc<AsyncMutex<()>>) -> BTreeResult<Self> {
        let snapshot = database.begin_read().map_err(BTreeError::custom)?;
        Ok(Self {
            database,
            admission,
            snapshot,
            tables: Mutex::new(BTreeMap::new()),
        })
    }
    fn observe<K: RedbKey, V: RedbValue>(&self, name: &str) -> BTreeResult<()> {
        let mut tables = self.tables.lock().expect("shared transaction tables lock");
        if let Some(table) = tables.get(name) {
            return if table.types == (TypeId::of::<K>(), TypeId::of::<V>()) {
                Ok(())
            } else {
                Err(BTreeError::TypeMismatch)
            };
        }
        let existed_in_snapshot = match self.snapshot.open_table(table_definition::<K, V>(name)) {
            Ok(_) => true,
            Err(redb::TableError::TableDoesNotExist(_)) => false,
            Err(error) => return Err(BTreeError::custom(error)),
        };
        let version = match self.snapshot.open_table(VERSIONS) {
            Ok(table) => table
                .get(name)
                .map_err(BTreeError::custom)?
                .map_or(0, |value| value.value()),
            Err(redb::TableError::TableDoesNotExist(_)) => 0,
            Err(error) => return Err(BTreeError::custom(error)),
        };
        tables.insert(
            name.to_owned(),
            TableState {
                types: (TypeId::of::<K>(), TypeId::of::<V>()),
                version,
                existed_in_snapshot,
                dropped: false,
                created: false,
                writes: BTreeMap::new(),
                apply: apply::<K, V>,
            },
        );
        drop(tables);
        Ok(())
    }
    pub fn ensure_table<K: RedbKey, V: RedbValue>(&self, name: &str) -> BTreeResult<()> {
        self.observe::<K, V>(name)?;
        let mut tables = self.tables.lock().expect("shared transaction tables lock");
        let state = tables.get_mut(name).expect("observed table");
        if state.dropped || !state.existed_in_snapshot {
            state.created = true;
        }
        drop(tables);
        Ok(())
    }
    pub fn drop_table<K: RedbKey, V: RedbValue>(&self, name: &str) -> BTreeResult<(bool, bool)> {
        self.observe::<K, V>(name)?;
        let mut tables = self.tables.lock().expect("shared transaction tables lock");
        let table = tables.get_mut(name).expect("observed table");
        let existed_before = table.existed_in_snapshot;
        let existed = table.created || (!table.dropped && table.existed_in_snapshot);
        table.dropped = true;
        table.created = false;
        table.writes.clear();
        drop(tables);
        Ok((existed_before, existed))
    }
    pub fn get<K: RedbKey, V: RedbValue>(
        &self,
        name: &str,
        key: &K,
        budget: &ReadBudget,
    ) -> BTreeResult<Option<V>> {
        self.observe::<K, V>(name)?;
        let tables = self.tables.lock().expect("shared transaction tables lock");
        let table = tables.get(name).expect("observed table");
        let key_bytes = K::as_bytes(key);
        let lookup_key = RawKey::from_bytes::<K>(key_bytes.as_ref().to_vec());
        let decode = |bytes: &[u8]| {
            budget.charge(key_bytes.as_ref().len().saturating_add(bytes.len()))?;
            Ok(V::from_bytes(bytes))
        };
        if let Some(value) = table.writes.get(&lookup_key) {
            return value.as_deref().map(decode).transpose();
        }
        if table.dropped || !table.existed_in_snapshot {
            return Ok(None);
        }
        drop(tables);
        match self
            .snapshot
            .open_table(TableDefinition::<Borrowed<Key<K>>, Borrowed<Value<V>>>::new(name))
        {
            Ok(table) => table
                .get(key_bytes.as_ref())
                .map_err(BTreeError::custom)?
                .map(|value| decode(value.value()))
                .transpose(),
            Err(redb::TableError::TableDoesNotExist(_)) => Ok(None),
            Err(error) => Err(BTreeError::custom(error)),
        }
    }
    fn staged_writes(
        &self,
        name: &str,
        start: Bound<&RawKey>,
        end: Bound<&RawKey>,
    ) -> (bool, Vec<StagedWrite>) {
        let tables = self.tables.lock().expect("shared transaction tables lock");
        let state = tables.get(name).expect("observed table");
        let read_snapshot = !state.dropped && state.existed_in_snapshot;
        let staged = if bounds_are_empty(start, end) {
            Vec::new()
        } else {
            state
                .writes
                .range((start, end))
                .map(|(key, value)| (key.bytes.clone(), value.clone()))
                .collect()
        };
        drop(tables);
        (read_snapshot, staged)
    }

    fn open_snapshot_range<K: RedbKey, V: RedbValue>(
        &self,
        name: &str,
        start: &Bound<RawKey>,
        end: &Bound<RawKey>,
    ) -> BTreeResult<Option<SnapshotRange<K, V>>> {
        let table = match self
            .snapshot
            .open_table(TableDefinition::<Borrowed<Key<K>>, Borrowed<Value<V>>>::new(name))
        {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(error) => return Err(BTreeError::custom(error)),
        };
        table
            .range::<&[u8]>((slice_bound(start), slice_bound(end)))
            .map(Some)
            .map_err(BTreeError::custom)
    }

    pub fn range<'a, K: RedbKey, V: RedbValue>(
        &'a self,
        name: &'a str,
        bounds: (Bound<Vec<u8>>, Bound<Vec<u8>>),
        budget: &'a ReadBudget,
    ) -> impl Stream<Item = BTreeResult<(K, V)>> + Send + use<'a, K, V> {
        let start = bounds.0.map(RawKey::from_bytes::<K>);
        let end = bounds.1.map(RawKey::from_bytes::<K>);
        stream! {
            if let Err(error) = self.observe::<K, V>(name) {
                yield Err(error);
                return;
            }
            let (read_snapshot, staged) = self.staged_writes(name, start.as_ref(), end.as_ref());
            let mut snapshot_iter = if read_snapshot {
                match self.open_snapshot_range::<K, V>(name, &start, &end) {
                    Ok(iter) => iter,
                    Err(error) => {
                        yield Err(error);
                        return;
                    }
                }
            } else {
                None
            };
            let mut next_snapshot = match next_snapshot_entry(&mut snapshot_iter) {
                Ok(entry) => entry,
                Err(error) => {
                    yield Err(error);
                    return;
                }
            };
            let mut staged_iter = staged.into_iter().peekable();
            loop {
                let order = match (next_snapshot.as_ref(), staged_iter.peek()) {
                    (Some((snap_key, _)), Some((staged_key, _))) => {
                        Some(K::compare(snap_key.value(), staged_key.as_slice()))
                    }
                    (Some(_), None) => Some(Ordering::Less),
                    (None, Some(_)) => Some(Ordering::Greater),
                    (None, None) => None,
                };
                match order {
                    Some(Ordering::Equal | Ordering::Greater) => {
                        if order == Some(Ordering::Equal) {
                            next_snapshot = match next_snapshot_entry(&mut snapshot_iter) {
                                Ok(entry) => entry,
                                Err(error) => {
                                    yield Err(error);
                                    return;
                                }
                            };
                        }
                        let (key_bytes, value_bytes) =
                            staged_iter.next().expect("peeked staged entry");
                        if let Some(value_bytes) = value_bytes {
                            yield decode_budgeted::<K, V>(&key_bytes, &value_bytes, budget);
                            if budget.exhausted() {
                                return;
                            }
                        }
                    }
                    Some(Ordering::Less) => {
                        let (snap_key, snap_value) =
                            next_snapshot.take().expect("snapshot entry present");
                        let entry = decode_budgeted::<K, V>(snap_key.value(), snap_value.value(), budget);
                        let stop = entry.is_err();
                        drop((snap_key, snap_value));
                        yield entry;
                        if stop {
                            return;
                        }
                        next_snapshot = match next_snapshot_entry(&mut snapshot_iter) {
                            Ok(entry) => entry,
                            Err(error) => {
                                yield Err(error);
                                return;
                            }
                        };
                    }
                    None => break,
                }
            }
        }
    }
    pub fn put<K: RedbKey, V: RedbValue>(
        &self,
        name: &str,
        key: &K,
        value: Option<&V>,
    ) -> BTreeResult<()> {
        self.observe::<K, V>(name)?;
        let mut tables = self.tables.lock().expect("shared transaction tables lock");
        let state = tables.get_mut(name).expect("observed table");
        state.created = true;
        state.writes.insert(
            RawKey::from_key(key),
            value.map(|value| V::as_bytes(value).as_ref().to_vec()),
        );
        drop(tables);
        Ok(())
    }
    pub async fn writer_admission(&self) -> Option<MutexGuardArc<()>> {
        // A read-only commit must not wait for a checked writer that is reading this host.
        let has_writes = self
            .tables
            .lock()
            .expect("shared transaction tables lock")
            .values()
            .any(|table| table.created || table.dropped || !table.writes.is_empty());
        if has_writes {
            Some(self.admission.lock_arc().await)
        } else {
            None
        }
    }

    pub async fn commit_checked<Q, U, E>(self, check: Q) -> BTreeResult<Result<(), E>>
    where
        Q: FnOnce() -> U,
        U: Future<Output = Result<(), E>>,
    {
        let tables = self
            .tables
            .into_inner()
            .expect("shared transaction tables lock");
        let transaction = self.database.begin_write().map_err(BTreeError::custom)?;
        {
            let mut versions = transaction
                .open_table(VERSIONS)
                .map_err(BTreeError::custom)?;
            let retired = transaction
                .open_table(RETIRED)
                .map_err(BTreeError::custom)?;
            for (name, state) in &tables {
                let version = versions
                    .get(name.as_str())
                    .map_err(BTreeError::custom)?
                    .map_or(0, |value| value.value());
                if version != state.version {
                    return Err(BTreeError::Conflict);
                }
                if let Some(namespace) = namespace_prefix(name)
                    && retired
                        .get(namespace)
                        .map_err(BTreeError::custom)?
                        .is_some()
                {
                    return Err(BTreeError::custom(retired_error()));
                }
            }
            for (name, state) in &tables {
                if state.created || state.dropped || !state.writes.is_empty() {
                    (state.apply)(&transaction, name, state)?;
                    versions
                        .insert(
                            name.as_str(),
                            state.version.checked_add(1).ok_or(BTreeError::Conflict)?,
                        )
                        .map_err(BTreeError::custom)?;
                }
            }
        }
        if let Err(error) = check().await {
            transaction.abort().map_err(BTreeError::custom)?;
            return Ok(Err(error));
        }
        transaction.commit().map_err(BTreeError::custom)?;
        Ok(Ok(()))
    }
}
fn namespace_prefix(name: &str) -> Option<&str> {
    let suffix = name.strip_prefix("ofdb.ns.")?;
    let (length, _) = suffix.split_once(':')?;
    let length: usize = length.parse().ok()?;
    let end = "ofdb.ns."
        .len()
        .checked_add(suffix.find(':')?)?
        .checked_add(1)?
        .checked_add(length)?
        .checked_add(1)?;
    name.get(..end)
}
fn apply<K: RedbKey, V: RedbValue>(
    transaction: &redb::WriteTransaction,
    name: &str,
    state: &TableState,
) -> BTreeResult<()> {
    let definition = table_definition::<K, V>(name);
    if state.dropped {
        transaction
            .delete_table(definition)
            .map_err(BTreeError::custom)?;
    }
    if state.created {
        let mut table = transaction
            .open_table(definition)
            .map_err(BTreeError::custom)?;
        for (key, value) in &state.writes {
            let key = Key::new(K::from_bytes(&key.bytes));
            if let Some(value) = value {
                table
                    .insert(key, Value::new(V::from_bytes(value)))
                    .map_err(BTreeError::custom)?;
            } else {
                table.remove(key).map_err(BTreeError::custom)?;
            }
        }
    }
    Ok(())
}
