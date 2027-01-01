#[cfg(not(feature = "std"))]
use alloc::vec::Vec;
#[cfg(feature = "std")]
use std::collections::{BTreeMap, BTreeSet};

use core::{future::ready, ops::Bound};

use btree::CommitOrigin;
use futures::Stream;
use platform::{MaybeSend, MaybeSync};

use crate::EngineResult;

pub trait ReadTransaction: MaybeSend + MaybeSync {
    /// Live catalog rows for SQL data mutations in this transaction.
    fn catalog_rows(&self, _table: &str) -> Option<&[(uuid::Uuid, value::Row)]> {
        None
    }

    /// Table drop history for SQL data mutations.
    fn definition_dropped(&self, _id: &uuid::Uuid) -> Option<bool> {
        None
    }

    /// Sets a cumulative budget before owned native read materialization. Unsupported backends fail closed.
    ///
    /// # Errors
    ///
    /// Returns an error when the backend cannot enforce the requested limits.
    fn set_read_limits(&mut self, _entries: usize, _bytes: usize) -> EngineResult<()> {
        Err(crate::EngineError::Unsupported("native read limits"))
    }

    /// Checks a decoded row before scan accumulation. Backends without limits accept it.
    ///
    /// # Errors
    ///
    /// Returns an error when the row exceeds the configured read budget.
    fn check_read_row(&self, _row: &value::Row) -> EngineResult<()> {
        Ok(())
    }

    fn read_limit_exceeded(&self) -> bool {
        false
    }

    /// Reads never create storage; a missing logical table reads as empty.
    fn get_bytes(
        &self,
        table: &str,
        key: &[u8],
    ) -> impl Future<Output = EngineResult<Option<Vec<u8>>>> + MaybeSend;
    /// Missing logical tables yield no entries without creating storage.
    fn scan_bytes<'a>(
        &'a self,
        table: &'a str,
    ) -> impl Stream<Item = EngineResult<(Vec<u8>, Vec<u8>)>> + MaybeSend + 'a;
    /// Missing logical tables yield no entries without creating storage.
    fn scan_bytes_range<'a>(
        &'a self,
        table: &'a str,
        range: (Bound<Vec<u8>>, Bound<Vec<u8>>),
    ) -> impl Stream<Item = EngineResult<(Vec<u8>, Vec<u8>)>> + MaybeSend + 'a;
}

pub trait WriteTransaction: ReadTransaction {
    fn ensure_table(&mut self, table: &str) -> impl Future<Output = EngineResult<()>> + MaybeSend;
    fn drop_table(&mut self, table: &str) -> impl Future<Output = EngineResult<()>> + MaybeSend;

    fn put_bytes(
        &mut self,
        table: &str,
        key: Vec<u8>,
        value: Vec<u8>,
    ) -> impl Future<Output = EngineResult<()>> + MaybeSend;
    fn remove_bytes(
        &mut self,
        table: &str,
        key: &[u8],
    ) -> impl Future<Output = EngineResult<Option<Vec<u8>>>> + MaybeSend;

    fn set_commit_origin(&mut self, _origin: CommitOrigin) {}

    fn commit_with_origin(
        mut self,
        origin: CommitOrigin,
    ) -> impl Future<Output = EngineResult<()>> + MaybeSend
    where
        Self: Sized,
    {
        async move {
            self.set_commit_origin(origin);
            self.commit().await
        }
    }

    fn mark_derived_table(&mut self, _table: &str) {}

    fn set_key_invalidation(
        &mut self,
        _table: &str,
        _physical_key: &[u8],
        _logical_key: Option<Vec<u8>>,
    ) {
    }

    fn commit(self) -> impl Future<Output = EngineResult<()>> + MaybeSend;

    /// Runs a read-only check under actual writer admission before committing changes.
    ///
    /// # Errors
    ///
    /// Returns a check or storage error. Backends without a writer fence fail closed.
    fn commit_checked<Q, U, E>(self, _check: Q) -> impl Future<Output = Result<(), E>> + MaybeSend
    where
        Self: Sized,
        Q: FnOnce() -> U + MaybeSend,
        U: Future<Output = Result<(), E>> + MaybeSend,
        E: From<crate::EngineError> + MaybeSend,
    {
        ready(Err(crate::EngineError::Unsupported("checked commit").into()))
    }

    fn rollback(self) -> impl Future<Output = EngineResult<()>> + MaybeSend;
}

pub trait Kernel: MaybeSend + MaybeSync {
    type ReadTransaction: ReadTransaction;
    type WriteTransaction: WriteTransaction;

    /// Unsupported backends require caller-driven broad reconciliation.
    #[cfg(feature = "std")]
    fn subscribe_changes(&self) -> Option<btree::ChangeSubscription> {
        None
    }

    #[cfg(feature = "std")]
    fn subscribe_local_commits(&self) -> Option<btree::ChangeSubscription> {
        None
    }

    #[cfg(feature = "std")]
    fn change_signal(&self) -> Option<btree::ChangeSignal> {
        None
    }

    fn read_transaction(
        &self,
    ) -> impl Future<Output = EngineResult<Self::ReadTransaction>> + MaybeSend;
    fn write_transaction(
        &self,
    ) -> impl Future<Output = EngineResult<Self::WriteTransaction>> + MaybeSend;
}

#[cfg(feature = "std")]
#[must_use]
pub fn filter_sql_invalidations(
    origin: CommitOrigin,
    raw: Vec<btree::StorageInvalidation>,
    derived_tables: &BTreeSet<String>,
    key_invalidations: &BTreeMap<(String, Vec<u8>), Option<Vec<u8>>>,
    namespace_prefix: Option<&str>,
) -> Vec<btree::StorageInvalidation> {
    if origin == CommitOrigin::LocalMetadata {
        return Vec::new();
    }
    let mut filtered = Vec::new();
    for invalidation in raw {
        match invalidation {
            btree::StorageInvalidation::All => {
                filtered.push(btree::StorageInvalidation::All);
            }
            btree::StorageInvalidation::Table(table) => {
                let logical_table = namespace_prefix
                    .and_then(|prefix| table.strip_prefix(prefix))
                    .unwrap_or(&table);
                if crate::is_local_metadata_storage(logical_table)
                    || derived_tables.contains(logical_table)
                {
                    continue;
                }
                filtered.push(btree::StorageInvalidation::Table(logical_table.to_owned()));
            }
            btree::StorageInvalidation::Key { table, key } => {
                let logical_table = namespace_prefix
                    .and_then(|prefix| table.strip_prefix(prefix))
                    .unwrap_or(&table);
                if crate::is_local_metadata_storage(logical_table)
                    || derived_tables.contains(logical_table)
                {
                    continue;
                }
                let mapped = key_invalidations.get(&(logical_table.to_owned(), key.clone()));
                match mapped {
                    Some(None) => {}
                    Some(Some(logical_key)) => {
                        if crate::catalog_table_for_storage(logical_table).is_some() {
                            filtered
                                .push(btree::StorageInvalidation::Table(logical_table.to_owned()));
                        } else {
                            filtered.push(btree::StorageInvalidation::Key {
                                table: logical_table.to_owned(),
                                key: logical_key.clone(),
                            });
                        }
                    }
                    None => {
                        if crate::catalog_table_for_storage(logical_table).is_some() {
                            filtered
                                .push(btree::StorageInvalidation::Table(logical_table.to_owned()));
                        } else {
                            filtered.push(btree::StorageInvalidation::Key {
                                table: logical_table.to_owned(),
                                key,
                            });
                        }
                    }
                }
            }
        }
    }
    filtered
}
