#[cfg(not(feature = "std"))]
use alloc::vec::Vec;
use core::ops::Bound;
use futures::Stream;
use platform::MaybeSend;
use uuid::Uuid;
use value::Row;

use crate::{EngineResult, ReadTransaction, WriteTransaction, schema::CatalogSnapshot};

pub struct SqlTransaction<T> {
    pub inner: T,
    pub catalog: Option<CatalogSnapshot>,
}

impl<T: ReadTransaction> ReadTransaction for SqlTransaction<T> {
    fn catalog_rows(&self, table: &str) -> Option<&[(Uuid, Row)]> {
        self.catalog.as_ref()?.rows(table)
    }

    fn definition_dropped(&self, id: &Uuid) -> Option<bool> {
        self.catalog.as_ref().map(|catalog| catalog.dropped(id))
    }

    fn check_read_row(&self, row: &Row) -> EngineResult<()> {
        self.inner.check_read_row(row)
    }

    fn read_limit_exceeded(&self) -> bool {
        self.inner.read_limit_exceeded()
    }

    fn set_read_limits(&mut self, entries: usize, bytes: usize) -> EngineResult<()> {
        self.inner.set_read_limits(entries, bytes)
    }

    async fn get_bytes(&self, table: &str, key: &[u8]) -> EngineResult<Option<Vec<u8>>> {
        self.inner.get_bytes(table, key).await
    }

    fn scan_bytes<'a>(
        &'a self,
        table: &'a str,
    ) -> impl Stream<Item = EngineResult<(Vec<u8>, Vec<u8>)>> + MaybeSend + 'a {
        self.inner.scan_bytes(table)
    }

    fn scan_bytes_range<'a>(
        &'a self,
        table: &'a str,
        range: (Bound<Vec<u8>>, Bound<Vec<u8>>),
    ) -> impl Stream<Item = EngineResult<(Vec<u8>, Vec<u8>)>> + MaybeSend + 'a {
        self.inner.scan_bytes_range(table, range)
    }
}

impl<T: WriteTransaction> WriteTransaction for SqlTransaction<T> {
    async fn ensure_table(&mut self, table: &str) -> EngineResult<()> {
        self.inner.ensure_table(table).await
    }

    async fn drop_table(&mut self, table: &str) -> EngineResult<()> {
        self.inner.drop_table(table).await
    }

    async fn put_bytes(&mut self, table: &str, key: Vec<u8>, value: Vec<u8>) -> EngineResult<()> {
        self.inner.put_bytes(table, key, value).await
    }

    async fn remove_bytes(&mut self, table: &str, key: &[u8]) -> EngineResult<Option<Vec<u8>>> {
        self.inner.remove_bytes(table, key).await
    }

    fn mark_derived_table(&mut self, table: &str) {
        self.inner.mark_derived_table(table);
    }

    fn set_key_invalidation(&mut self, table: &str, key: &[u8], logical: Option<Vec<u8>>) {
        self.inner.set_key_invalidation(table, key, logical);
    }

    fn set_commit_origin(&mut self, origin: btree::CommitOrigin) {
        self.inner.set_commit_origin(origin);
    }

    async fn commit(self) -> EngineResult<()> {
        self.inner.commit().await
    }

    async fn rollback(self) -> EngineResult<()> {
        self.inner.rollback().await
    }
}
