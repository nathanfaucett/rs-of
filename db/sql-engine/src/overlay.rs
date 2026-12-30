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

use core::{ops::Bound, pin::Pin};

use futures::{Stream, StreamExt, pin_mut};
use platform::{BoxFuture, MaybeSend, MaybeSync};

use crate::{EngineResult, Kernel, ReadTransaction};

pub(crate) type Range = (Bound<Vec<u8>>, Bound<Vec<u8>>);
type Entries = BTreeMap<Vec<u8>, Vec<u8>>;
type Entry = EngineResult<(Vec<u8>, Vec<u8>)>;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
type Scan<'a> = Pin<Box<dyn Stream<Item = Entry> + Send + 'a>>;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
type Scan<'a> = Pin<Box<dyn Stream<Item = Entry> + 'a>>;

/// Committed reads of the kernel under an overlay. Each call reads in a new transaction.
trait Base: MaybeSend + MaybeSync {
    fn get<'a>(
        &'a self,
        table: &'a str,
        key: &'a [u8],
    ) -> BoxFuture<'a, EngineResult<Option<Vec<u8>>>>;
    fn range<'a>(&'a self, table: &'a str, range: Range) -> Scan<'a>;
}

impl<K: Kernel> Base for K {
    fn get<'a>(
        &'a self,
        table: &'a str,
        key: &'a [u8],
    ) -> BoxFuture<'a, EngineResult<Option<Vec<u8>>>> {
        Box::pin(async move { self.read_transaction().await?.get_bytes(table, key).await })
    }

    fn range<'a>(&'a self, table: &'a str, range: Range) -> Scan<'a> {
        Box::pin(async_stream::stream! {
            match self.read_transaction().await {
                Ok(transaction) => {
                    let rows = transaction.scan_bytes_range(table, range);
                    pin_mut!(rows);
                    while let Some(row) = rows.next().await {
                        yield row;
                    }
                }
                Err(error) => yield Err(error),
            }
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

    /// Streams the visible base entries of `range`, replaced or extended by `written`.
    pub(crate) fn range<'a>(
        &'a self,
        table: &'a str,
        range: Range,
        written: Option<&'a Entries>,
    ) -> impl Stream<Item = Entry> + MaybeSend + 'a {
        async_stream::stream! {
            let mut written = written
                .map(|entries| entries.range(range.clone()))
                .into_iter()
                .flatten()
                .peekable();
            let base = (!self.dropped.contains(table)).then(|| self.base.range(table, range));
            if let Some(mut base) = base {
                while let Some(entry) = base.next().await {
                    let (key, value) = match entry {
                        Ok(entry) => entry,
                        Err(error) => {
                            yield Err(error);
                            return;
                        }
                    };
                    while let Some((own, value)) = written.next_if(|(own, _)| **own < key) {
                        yield Ok((own.clone(), value.clone()));
                    }
                    if written.peek().is_some_and(|(own, _)| **own == key)
                        || (!self.removed.is_empty()
                            && self.removed.contains(&(table.to_string(), key.clone())))
                    {
                        continue;
                    }
                    yield Ok((key, value));
                }
            }
            for (key, value) in written {
                yield Ok((key.clone(), value.clone()));
            }
        }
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
