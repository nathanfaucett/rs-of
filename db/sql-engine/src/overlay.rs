#[cfg(not(feature = "std"))]
use alloc::{
    boxed::Box,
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

use core::ops::Bound;

use futures::{StreamExt, pin_mut};
use platform::{BoxFuture, MaybeSend, MaybeSync};

use crate::{EngineResult, Kernel, ReadTransaction};

pub(crate) type Range = (Bound<Vec<u8>>, Bound<Vec<u8>>);
type Entries = BTreeMap<Vec<u8>, Vec<u8>>;

/// Committed reads of the kernel under an overlay. Each call reads in a new transaction.
trait Base: MaybeSend + MaybeSync {
    fn get<'a>(
        &'a self,
        table: &'a str,
        key: &'a [u8],
    ) -> BoxFuture<'a, EngineResult<Option<Vec<u8>>>>;
    fn range<'a>(&'a self, table: &'a str, range: Range) -> BoxFuture<'a, EngineResult<Entries>>;
}

impl<K: Kernel> Base for K {
    fn get<'a>(
        &'a self,
        table: &'a str,
        key: &'a [u8],
    ) -> BoxFuture<'a, EngineResult<Option<Vec<u8>>>> {
        Box::pin(async move { self.read_transaction().await?.get_bytes(table, key).await })
    }

    fn range<'a>(&'a self, table: &'a str, range: Range) -> BoxFuture<'a, EngineResult<Entries>> {
        Box::pin(async move {
            let transaction = self.read_transaction().await?;
            let rows = transaction.scan_bytes_range(table, range);
            pin_mut!(rows);
            let mut entries = Entries::new();
            while let Some(row) = rows.next().await {
                let (key, value) = row?;
                entries.insert(key, value);
            }
            Ok(entries)
        })
    }
}

/// What an overlay hides from its base. Its own writes live in the owning kernel.
#[derive(Clone)]
pub(crate) struct Overlay {
    base: Arc<dyn Base>,
    removed: BTreeSet<(String, Vec<u8>)>,
    dropped: BTreeSet<String>,
}

impl core::fmt::Debug for Overlay {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Overlay").finish_non_exhaustive()
    }
}

impl Overlay {
    pub(crate) fn new(base: impl Kernel + 'static) -> Self {
        Self {
            base: Arc::new(base),
            removed: BTreeSet::new(),
            dropped: BTreeSet::new(),
        }
    }

    pub(crate) async fn get(&self, table: &str, key: &[u8]) -> EngineResult<Option<Vec<u8>>> {
        if self.dropped.contains(table) || self.removed.contains(&(table.to_string(), key.to_vec()))
        {
            return Ok(None);
        }
        self.base.get(table, key).await
    }

    /// The visible base entries of `range`, replaced or extended by `written`.
    pub(crate) async fn range(
        &self,
        table: &str,
        range: Range,
        written: Option<&Entries>,
    ) -> EngineResult<Entries> {
        let mut entries = if self.dropped.contains(table) {
            Entries::new()
        } else {
            self.base.range(table, range.clone()).await?
        };
        if !self.removed.is_empty() {
            entries.retain(|key, _| !self.removed.contains(&(table.to_string(), key.clone())));
        }
        if let Some(written) = written {
            entries.extend(
                written
                    .range(range)
                    .map(|(key, value)| (key.clone(), value.clone())),
            );
        }
        Ok(entries)
    }

    pub(crate) fn wrote(&mut self, table: &str, key: &[u8]) {
        if !self.removed.is_empty() {
            self.removed.remove(&(table.to_string(), key.to_vec()));
        }
    }

    pub(crate) fn removed(&mut self, table: &str, key: &[u8]) {
        self.removed.insert((table.to_string(), key.to_vec()));
    }

    pub(crate) fn dropped(&mut self, table: &str) {
        self.dropped.insert(table.to_string());
    }
}
