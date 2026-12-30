use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    ops::Bound,
    rc::Rc,
    sync::{Arc, Weak},
};

use btree::{
    BTreeError, BTreeResult, ChangeSignal, ChangeSubscription, CommitOrigin, StorageInvalidation,
};
use futures::channel::oneshot;
use js_sys::{Array, Uint8Array};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::{JsFuture, spawn_local};

use crate::{ReadTransaction, platform};

pub(crate) type Table = BTreeMap<Vec<u8>, Vec<u8>>;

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

    pub fn subscribe_local_commits(&self) -> ChangeSubscription {
        self.changes.subscribe_local_commits()
    }

    pub fn read_transaction(&self) -> ReadTransaction {
        ReadTransaction::new(self.clone())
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

    /// Calls `inspect` before writers can change the observed logical commit revision.
    /// With `local_only`, the revision counts only local client commits. No write or asynchronous work can run inside this callback.
    /// # Errors
    /// Returns an error if the connection or the logical revision read fails.
    pub async fn inspect_logical_revision<T: 'static>(
        &self,
        local_only: bool,
        inspect: impl FnOnce(u64) -> T + 'static,
    ) -> BTreeResult<T> {
        let result = Rc::new(Cell::new(None));
        let output = Rc::clone(&result);
        let callback = Closure::once_assert_unwind_safe(move |revision: String| {
            output.set(Some(revision.parse().map(inspect)));
        });
        JsFuture::from(
            platform::inspect_logical_revision(
                &self.handle.0,
                callback.as_ref().unchecked_ref(),
                local_only,
            )
            .map_err(error)?,
        )
        .await
        .map_err(error)?;
        result
            .take()
            .and_then(Result::ok)
            .ok_or_else(|| BTreeError::custom("Invalid IndexedDB logical revision"))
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
        emit_table_invalidations: bool,
    ) -> BTreeResult<()> {
        self.apply_with_origin(
            revision,
            tables,
            records,
            emit_table_invalidations,
            CommitOrigin::LocalClient,
            |raw| raw,
        )
        .await
    }

    pub(crate) async fn apply_with_origin<F>(
        &self,
        revision: u64,
        tables: Array,
        records: Array,
        emit_table_invalidations: bool,
        origin: CommitOrigin,
        map_invalidations: F,
    ) -> BTreeResult<()>
    where
        F: FnOnce(Vec<StorageInvalidation>) -> Vec<StorageInvalidation> + 'static,
    {
        let emit_logical = origin != CommitOrigin::LocalMetadata;
        let promise = platform::commit(
            &self.handle.0,
            &revision.to_string(),
            &tables,
            &records,
            emit_table_invalidations,
            emit_logical,
            origin == CommitOrigin::LocalClient,
        )
        .map_err(error)?;
        let (sender, receiver) = oneshot::channel();
        let database = self.clone();
        // An issued commit must publish its invalidations even if the caller drops it.
        spawn_local(async move {
            let result = JsFuture::from(promise)
                .await
                .map_err(error)
                .and_then(|value| decode_invalidations(&value));
            if let Ok(invalidations) = &result
                && emit_logical
            {
                let filtered = map_invalidations(invalidations.clone());
                if !filtered.is_empty() {
                    database.changes.committed_with_origin(origin, filtered);
                }
            }
            let _ = sender.send(result.map(|_| ()));
        });
        receiver.await.map_err(|_| BTreeError::CommitFailed)?
    }
}

fn decode_invalidations(value: &JsValue) -> BTreeResult<Vec<StorageInvalidation>> {
    let pair = Array::from(value);
    let changed_tables = Array::from(&pair.get(0));
    let changed_records = Array::from(&pair.get(1));
    let mut invalidations =
        Vec::with_capacity((changed_tables.length() + changed_records.length()) as usize);
    for table in changed_tables.iter() {
        let name = table
            .as_string()
            .ok_or_else(|| BTreeError::custom("Invalid IndexedDB table invalidation"))?;
        invalidations.push(StorageInvalidation::Table(name));
    }
    for record in changed_records.iter() {
        let entry = Array::from(&record);
        let table = entry
            .get(0)
            .as_string()
            .ok_or_else(|| BTreeError::custom("Invalid IndexedDB record table invalidation"))?;
        let key = bytes(entry.get(1))?;
        invalidations.push(StorageInvalidation::Key { table, key });
    }
    Ok(invalidations)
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
