use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    ops::Bound,
    rc::Rc,
    sync::{Arc, Weak},
};

use btree::{BTreeError, BTreeResult, ChangeSignal, ChangeSubscription, StorageInvalidation};
use futures::channel::oneshot;
use js_sys::{Array, Uint8Array};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::{JsFuture, spawn_local};

use crate::platform;

pub type Table = BTreeMap<Vec<u8>, Vec<u8>>;

#[derive(Clone, Debug)]
pub struct Database {
    handle: Arc<Connection>,
    changes: Arc<ChangeSignal>,
}

thread_local! {
    static CHANGES: RefCell<BTreeMap<String, Weak<ChangeSignal>>> = const { RefCell::new(BTreeMap::new()) };
}

struct Connection(JsValue);

impl core::fmt::Debug for Connection {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Connection").finish_non_exhaustive()
    }
}

// On WASM, Arc is essentially the same as Rc (single-threaded).
// Using Arc makes the type Send + Sync for use in async contexts that require it.
unsafe impl Send for Connection {}
unsafe impl Sync for Connection {}

impl Drop for Connection {
    fn drop(&mut self) {
        platform::close(&self.0);
    }
}

impl Database {
    /// Store kinds have disjoint physical namespaces. No fallback or implicit migration.
    pub async fn open(name: &str, kind: &str) -> BTreeResult<Self> {
        let physical = format!("ofdb:{kind}:{name}");
        let handle = JsFuture::from(platform::open(&physical, kind).map_err(error)?)
            .await
            .map_err(error)?;
        // Independent handles in this WASM runtime observe the same physical store.
        let changes = CHANGES.with(|signals| {
            let mut signals = signals.borrow_mut();
            signals.retain(|_, signal| signal.strong_count() != 0);
            if let Some(signal) = signals.get(&physical).and_then(Weak::upgrade) {
                return signal;
            }
            let signal = Arc::new(ChangeSignal::default());
            signals.insert(physical, Arc::downgrade(&signal));
            signal
        });
        Ok(Self {
            handle: Arc::new(Connection(handle)),
            changes,
        })
    }

    pub fn subscribe_changes(&self) -> ChangeSubscription {
        self.changes.subscribe()
    }

    /// Shares this runtime's signal for durable commits to this database.
    pub fn change_signal(&self) -> ChangeSignal {
        self.changes.as_ref().clone()
    }

    /// Calls `inspect` before writers can change the observed commit revision.
    /// No write or asynchronous work can run inside this callback.
    /// # Errors
    /// Returns an error if the connection or the revision read fails.
    pub async fn inspect_revision<T: 'static>(
        &self,
        inspect: impl FnOnce(u64) -> T + 'static,
    ) -> BTreeResult<T> {
        let result = Rc::new(Cell::new(None));
        let output = Rc::clone(&result);
        let callback = Closure::once_assert_unwind_safe(move |revision: String| {
            output.set(Some(revision.parse().map(inspect)));
        });
        JsFuture::from(
            platform::inspect_revision(&self.handle.0, callback.as_ref().unchecked_ref())
                .map_err(error)?,
        )
        .await
        .map_err(error)?;
        result
            .take()
            .and_then(Result::ok)
            .ok_or_else(|| BTreeError::custom("Invalid IndexedDB revision"))
    }

    pub(crate) async fn range_page(
        &self,
        table: &str,
        lower: Bound<&Vec<u8>>,
        upper: Bound<&Vec<u8>>,
        revision: Option<u64>,
    ) -> BTreeResult<(u64, Table)> {
        let bound = |bound: Bound<&Vec<u8>>| match bound {
            Bound::Included(key) | Bound::Excluded(key) => Uint8Array::from(key.as_slice()).into(),
            Bound::Unbounded => JsValue::UNDEFINED,
        };
        let result = JsFuture::from(
            platform::range_page(
                &self.handle.0,
                table,
                &bound(lower),
                &bound(upper),
                matches!(lower, Bound::Excluded(_)),
                matches!(upper, Bound::Excluded(_)),
                revision.map(|revision| revision.to_string()),
            )
            .map_err(error)?,
        )
        .await
        .map_err(error)?;
        let result = Array::from(&result);
        let revision = result
            .get(0)
            .as_string()
            .and_then(|revision| revision.parse().ok())
            .ok_or_else(|| BTreeError::custom("Invalid IndexedDB revision"))?;
        let keys = Array::from(&result.get(1));
        let values = Array::from(&result.get(2));
        let records = keys
            .iter()
            .zip(values.iter())
            .map(|(key, value)| Ok((bytes(Array::from(&key).get(1))?, bytes(value)?)))
            .collect::<BTreeResult<Table>>()?;
        Ok((revision, records))
    }

    pub(crate) fn check_open(&self) -> BTreeResult<()> {
        platform::ensure_open(&self.handle.0).map_err(error)
    }

    pub(crate) async fn apply(
        &self,
        revision: u64,
        tables: Array,
        records: Array,
        invalidations: Vec<StorageInvalidation>,
    ) -> BTreeResult<()> {
        let promise = platform::commit(&self.handle.0, &revision.to_string(), &tables, &records)
            .map_err(error)?;
        let (sender, receiver) = oneshot::channel();
        let database = self.clone();
        // An issued commit must publish its invalidations even if the caller drops it.
        spawn_local(async move {
            let result = JsFuture::from(promise).await.map_err(error);
            if result.is_ok() {
                database.changes.committed_with(invalidations);
            }
            let _ = sender.send(result.map(|_| ()));
        });
        receiver.await.map_err(|_| BTreeError::CommitFailed)?
    }

    /// Reads and copies the whole database, using O(database size) memory.
    /// BTree reconstruction additionally costs O(record count * log(record count)).
    /// The revision, logical table names and records share one native read transaction.
    pub async fn snapshot(&self) -> BTreeResult<Snapshot> {
        let value = JsFuture::from(platform::snapshot(&self.handle.0).map_err(error)?)
            .await
            .map_err(error)?;
        let result = Array::from(&value);
        let revision = result
            .get(0)
            .as_string()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| BTreeError::custom("Invalid IndexedDB revision"))?;
        let mut tables = BTreeMap::new();
        for name in Array::from(&result.get(1)) {
            let name = name
                .as_string()
                .ok_or_else(|| BTreeError::custom("Invalid table name"))?;
            tables.insert(name, Table::new());
        }
        let keys = Array::from(&result.get(2));
        let values = Array::from(&result.get(3));
        for (i, key) in keys.iter().enumerate() {
            let key = Array::from(&key);
            let name = key
                .get(0)
                .as_string()
                .ok_or_else(|| BTreeError::custom("Invalid record table"))?;
            let table = tables
                .get_mut(&name)
                .ok_or_else(|| BTreeError::custom("Record without logical table"))?;
            table.insert(bytes(key.get(1))?, bytes(values.get(i as u32))?);
        }
        Ok(Snapshot {
            database: self.clone(),
            revision,
            original: tables.clone(),
            tables,
            dropped: BTreeSet::new(),
        })
    }
}

/// Rust-owned staging: no native transaction lives across caller awaits.
/// A single snapshot enlists every logical table and commits them atomically.
#[derive(Debug)]
pub struct Snapshot {
    database: Database,
    revision: u64,
    original: BTreeMap<String, Table>,
    tables: BTreeMap<String, Table>,
    dropped: BTreeSet<String>,
}

impl Snapshot {
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn table_names(&self) -> impl Iterator<Item = &str> {
        self.tables.keys().map(String::as_str)
    }
    pub fn table(&self, name: &str) -> Option<&Table> {
        self.tables.get(name)
    }
    pub fn table_mut(&mut self, name: &str) -> Option<&mut Table> {
        self.tables.get_mut(name)
    }
    pub fn create_table(&mut self, name: &str) -> bool {
        if self.tables.contains_key(name) {
            return false;
        }
        self.tables.insert(name.to_owned(), Table::new());
        true
    }
    pub fn drop_table(&mut self, name: &str) -> bool {
        if self.tables.remove(name).is_none() {
            return false;
        }
        self.dropped.insert(name.to_owned());
        true
    }
    pub fn rollback(self) {}

    pub async fn commit(self) -> BTreeResult<()> {
        self.commit_with_events(ChangeSignal::default()).await
    }

    /// Publishes legacy events after confirmed persistence, even if the caller drops its future.
    ///
    /// # Errors
    ///
    /// Returns an error when the connection is closed, the revision conflicts, or persistence fails.
    pub async fn commit_with_events(self, _signal: ChangeSignal) -> BTreeResult<()> {
        self.database.check_open()?;
        if self.original == self.tables {
            return Ok(());
        }
        let tables = Array::new();
        let records = Array::new();
        let mut invalidations = self
            .dropped
            .iter()
            .cloned()
            .map(StorageInvalidation::Table)
            .collect::<Vec<_>>();
        for name in self
            .original
            .keys()
            .chain(self.tables.keys())
            .collect::<BTreeSet<_>>()
        {
            let old = self.original.get(name);
            let new = self.tables.get(name);
            if old.is_some() != new.is_some() {
                let entry = Array::new();
                entry.push(&name.into());
                entry.push(&JsValue::from_bool(new.is_some()));
                tables.push(&entry);
                invalidations.push(StorageInvalidation::Table(name.clone()));
            }
            let empty = Table::new();
            let old = old.unwrap_or(&empty);
            let new = new.unwrap_or(&empty);
            for key in old.keys().chain(new.keys()).collect::<BTreeSet<_>>() {
                if old.get(key) == new.get(key) {
                    continue;
                }
                let entry = Array::new();
                entry.push(&name.into());
                entry.push(&Uint8Array::from(key.as_slice()));
                entry.push(
                    &new.get(key)
                        .map_or(JsValue::NULL, |v| Uint8Array::from(v.as_slice()).into()),
                );
                records.push(&entry);
                invalidations.push(StorageInvalidation::Key {
                    table: name.clone(),
                    key: key.clone(),
                });
            }
        }
        let Self {
            database, revision, ..
        } = self;
        database
            .apply(revision, tables, records, invalidations)
            .await
    }
}

fn bytes(value: JsValue) -> BTreeResult<Vec<u8>> {
    if value.is_instance_of::<Uint8Array>() {
        return Ok(Uint8Array::new(&value).to_vec());
    }
    if value.is_instance_of::<js_sys::ArrayBuffer>() {
        return Ok(Uint8Array::new(&value).to_vec());
    }
    Err(BTreeError::custom("Invalid IndexedDB binary record"))
}

fn error(value: JsValue) -> BTreeError {
    if value.as_string().as_deref() == Some("ofdb-revision-conflict") {
        return BTreeError::Conflict;
    }
    let message = value
        .dyn_ref::<js_sys::Error>()
        .map(|error| String::from(error.message()))
        .unwrap_or_else(|| "Browser storage unavailable; check origin storage settings".to_owned());
    BTreeError::custom(format!("IndexedDB: {message}"))
}
