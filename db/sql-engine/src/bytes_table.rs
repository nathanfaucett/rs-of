#[cfg(not(feature = "std"))]
use alloc::string::String;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;
use core::{
    fmt,
    future::ready,
    ops::{Bound, RangeBounds},
};

use platform::{MaybeSend, MaybeSync};

use async_stream::stream;
use btree::{BTreeError, BTreeRead, BTreeResult, BTreeTransaction};
use futures::{Stream, StreamExt, pin_mut};

use crate::{ReadTransaction, WriteTransaction};

pub struct BytesTable<'a, T> {
    transaction: &'a T,
    table: String,
}

impl<T> fmt::Debug for BytesTable<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BytesTable")
            .field("table", &self.table)
            .finish_non_exhaustive()
    }
}

pub struct BytesTableTransaction<'a, T> {
    transaction: &'a mut T,
    table: String,
    suppress_invalidations: bool,
}

impl<T> fmt::Debug for BytesTableTransaction<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BytesTableTransaction")
            .field("table", &self.table)
            .finish_non_exhaustive()
    }
}

impl<'a, T> BytesTable<'a, T> {
    pub fn new(transaction: &'a T, table: &str) -> Self {
        Self {
            transaction,
            table: table.into(),
        }
    }
}

impl<'a, T> BytesTableTransaction<'a, T> {
    pub fn new(transaction: &'a mut T, table: &str) -> Self {
        Self {
            transaction,
            table: table.into(),
            suppress_invalidations: false,
        }
    }

    pub fn non_logical(transaction: &'a mut T, table: &str) -> Self {
        Self {
            transaction,
            table: table.into(),
            suppress_invalidations: true,
        }
    }
}

fn owned_bounds<R>(range: R) -> (Bound<Vec<u8>>, Bound<Vec<u8>>)
where
    R: RangeBounds<Vec<u8>>,
{
    let own = |bound: Bound<&Vec<u8>>| match bound {
        Bound::Included(key) => Bound::Included(key.clone()),
        Bound::Excluded(key) => Bound::Excluded(key.clone()),
        Bound::Unbounded => Bound::Unbounded,
    };
    (own(range.start_bound()), own(range.end_bound()))
}

macro_rules! read {
    ($type:ty, $bound:path) => {
        impl<T: $bound + MaybeSend + MaybeSync> BTreeRead<Vec<u8>, Vec<u8>> for $type {
            fn get(
                &self,
                key: &Vec<u8>,
            ) -> impl Future<Output = BTreeResult<Option<Vec<u8>>>> + MaybeSend {
                async move {
                    self.transaction
                        .get_bytes(&self.table, key)
                        .await
                        .map_err(BTreeError::custom)
                }
            }

            fn range<R>(
                &self,
                range: R,
            ) -> impl Stream<Item = BTreeResult<(Vec<u8>, Vec<u8>)>> + MaybeSend
            where
                R: RangeBounds<Vec<u8>> + MaybeSend,
            {
                let entries = self
                    .transaction
                    .scan_bytes_range(&self.table, owned_bounds(range));
                stream! {
                    pin_mut!(entries);
                    while let Some(entry) = entries.next().await {
                        yield entry.map_err(BTreeError::custom);
                    }
                }
            }
        }
    };
}

read!(BytesTable<'_, T>, ReadTransaction);
read!(BytesTableTransaction<'_, T>, WriteTransaction);

impl<T: WriteTransaction + MaybeSend + MaybeSync> BTreeTransaction<Vec<u8>, Vec<u8>>
    for BytesTableTransaction<'_, T>
{
    async fn insert(&mut self, key: Vec<u8>, value: Vec<u8>) -> BTreeResult<()> {
        if self.suppress_invalidations {
            self.transaction
                .set_key_invalidation(&self.table, &key, None);
        }
        self.transaction
            .put_bytes(&self.table, key, value)
            .await
            .map_err(BTreeError::custom)
    }

    async fn update<F>(&mut self, key: Vec<u8>, update_fn: F) -> BTreeResult<Option<()>>
    where
        F: FnOnce(&mut Vec<u8>) -> BTreeResult<()> + MaybeSend,
    {
        let Some(mut value) = self.get(&key).await? else {
            return Ok(None);
        };
        update_fn(&mut value)?;
        self.insert(key, value).await?;
        Ok(Some(()))
    }

    async fn remove(&mut self, key: &Vec<u8>) -> BTreeResult<Option<Vec<u8>>> {
        if self.suppress_invalidations {
            self.transaction
                .set_key_invalidation(&self.table, key, None);
        }
        self.transaction
            .remove_bytes(&self.table, key)
            .await
            .map_err(BTreeError::custom)
    }

    fn remove_range<R>(
        &mut self,
        _: R,
    ) -> impl Stream<Item = BTreeResult<(Vec<u8>, Vec<u8>)>> + MaybeSend
    where
        R: RangeBounds<Vec<u8>> + MaybeSend,
    {
        stream! { yield Err(BTreeError::UnsupportedOperation); }
    }

    fn commit(self) -> impl Future<Output = BTreeResult<()>> + MaybeSend {
        ready(Ok(()))
    }

    fn rollback(self) -> impl Future<Output = BTreeResult<()>> + MaybeSend {
        ready(Ok(()))
    }
}
