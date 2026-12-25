use crate::{
    Key, RedbKey, RedbValue, Value,
    read_budget::{Borrowed, ReadBudget},
    resource::retired_error,
    table_definition,
};
use async_lock::{Mutex as AsyncMutex, MutexGuardArc};
use btree::{BTreeError, BTreeResult};
use redb::{ReadableDatabase, ReadableTable, TableDefinition, TableHandle};
use std::{
    any::TypeId,
    collections::BTreeMap,
    ops::{Bound, RangeBounds},
    sync::{Arc, Mutex},
};
const VERSIONS: TableDefinition<&str, u64> = TableDefinition::new("ofdb.shared.versions");
const RETIRED: TableDefinition<&str, bool> = TableDefinition::new("ofdb.shared.retired");
type Apply = fn(&redb::WriteTransaction, &str, &TableState) -> BTreeResult<()>;
struct TableState {
    types: (TypeId, TypeId),
    version: u64,
    dropped: bool,
    created: bool,
    writes: BTreeMap<Vec<u8>, Option<Vec<u8>>>,
    apply: Apply,
}
pub struct SharedWriteTransaction {
    database: Arc<redb::Database>,
    admission: Arc<AsyncMutex<()>>,
    snapshot: redb::ReadTransaction,
    tables: Mutex<BTreeMap<String, TableState>>,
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
        match self.snapshot.open_table(table_definition::<K, V>(name)) {
            Ok(_) | Err(redb::TableError::TableDoesNotExist(_)) => {}
            Err(error) => return Err(BTreeError::custom(error)),
        }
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
        if state.dropped
            || !self
                .snapshot
                .list_tables()
                .map_err(BTreeError::custom)?
                .any(|table| table.name() == name)
        {
            state.created = true;
        }
        drop(tables);
        Ok(())
    }
    pub fn drop_table<K: RedbKey, V: RedbValue>(&self, name: &str) -> BTreeResult<bool> {
        self.observe::<K, V>(name)?;
        let mut tables = self.tables.lock().expect("shared transaction tables lock");
        let table = tables.get_mut(name).expect("observed table");
        let existed = table.created
            || (!table.dropped
                && self
                    .snapshot
                    .list_tables()
                    .map_err(BTreeError::custom)?
                    .any(|table| table.name() == name));
        table.dropped = true;
        table.created = false;
        table.writes.clear();
        drop(tables);
        Ok(existed)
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
        let decode = |bytes: &[u8]| {
            budget.charge(key_bytes.as_ref().len().saturating_add(bytes.len()))?;
            Ok(V::from_bytes(bytes))
        };
        if let Some(value) = table.writes.get(key_bytes.as_ref()) {
            return value.as_deref().map(decode).transpose();
        }
        if table.dropped {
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
    pub fn range<K: RedbKey, V: RedbValue, R: RangeBounds<K>>(
        &self,
        name: &str,
        range: R,
        budget: &ReadBudget,
    ) -> BTreeResult<Vec<(K, V)>> {
        self.observe::<K, V>(name)?;
        let tables = self.tables.lock().expect("shared transaction tables lock");
        let state = tables.get(name).expect("observed table");
        let mut entries = BTreeMap::new();
        if !state.dropped {
            match self
                .snapshot
                .open_table(TableDefinition::<Borrowed<Key<K>>, Borrowed<Value<V>>>::new(name))
            {
                Ok(table) => {
                    let encode = |bound| match bound {
                        Bound::Included(key) => Bound::Included(K::as_bytes(key).as_ref().to_vec()),
                        Bound::Excluded(key) => Bound::Excluded(K::as_bytes(key).as_ref().to_vec()),
                        Bound::Unbounded => Bound::Unbounded,
                    };
                    let start = encode(range.start_bound());
                    let end = encode(range.end_bound());
                    let rows = table
                        .range::<&[u8]>((
                            start.as_ref().map(Vec::as_slice),
                            end.as_ref().map(Vec::as_slice),
                        ))
                        .map_err(BTreeError::custom)?;
                    for entry in rows {
                        let (key, value) = entry.map_err(BTreeError::custom)?;
                        budget.charge(key.value().len().saturating_add(value.value().len()))?;
                        entries.insert(K::from_bytes(key.value()), V::from_bytes(value.value()));
                    }
                }
                Err(redb::TableError::TableDoesNotExist(_)) => {}
                Err(error) => return Err(BTreeError::custom(error)),
            }
        }
        for (key, value) in &state.writes {
            let decoded = K::from_bytes(key);
            if range.contains(&decoded) {
                if let Some(value) = value {
                    budget.charge(key.len().saturating_add(value.len()))?;
                    entries.insert(decoded, V::from_bytes(value));
                } else {
                    entries.remove(&decoded);
                }
            }
        }
        drop(tables);
        Ok(entries.into_iter().collect())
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
            K::as_bytes(key).as_ref().to_vec(),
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
            let key = Key::new(K::from_bytes(key));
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
