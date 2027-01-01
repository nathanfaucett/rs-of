#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use platform::{MaybeSend, MaybeSync};

use async_stream::stream;
use futures::{Stream, StreamExt, pin_mut};
pub use uuid::Uuid;
use value::Row;

use crate::{EngineResult, ReadTransaction, WriteTransaction};

/// Complete live raw table/field catalogs from the same transaction operation as the scan.
pub type RowCatalog<'a> = (&'a [(Uuid, Row)], &'a [(Uuid, Row)]);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MutationMode {
    /// Reject both live and deleted row IDs before writing.
    Insert,
    Write,
    Resolve,
}

pub trait RowCodec: MaybeSend + MaybeSync {
    fn ensure_table<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
    ) -> impl Future<Output = EngineResult<()>> + MaybeSend;
    fn drop_table<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
    ) -> impl Future<Output = EngineResult<()>> + MaybeSend;
    fn get_row<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: &Uuid,
    ) -> impl Future<Output = EngineResult<Option<Row>>> + MaybeSend;
    fn get_row_state<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: &Uuid,
    ) -> impl Future<Output = EngineResult<Option<(Row, bool)>>> + MaybeSend {
        async move {
            Ok(self
                .get_row(transaction, table, row)
                .await?
                .map(|value| (value, false)))
        }
    }
    fn scan_rows<'a, T: ReadTransaction>(
        &'a self,
        transaction: &'a T,
        table: &'a str,
        catalog: Option<RowCatalog<'a>>,
    ) -> impl Stream<Item = EngineResult<(Uuid, Row)>> + MaybeSend + 'a;
    fn scan_row_states<'a, T: ReadTransaction>(
        &'a self,
        transaction: &'a T,
        table: &'a str,
    ) -> impl Stream<Item = EngineResult<(Uuid, Row, bool)>> + MaybeSend + 'a {
        stream! {
            let rows = self.scan_rows(transaction, table, None);
            pin_mut!(rows);
            while let Some(row) = rows.next().await {
                let (id, value) = row?;
                yield Ok((id, value, false));
            }
        }
    }

    /// Table definitions with deletion and explicit drop flags from the same snapshot.
    fn scan_table_definitions<'a, T: ReadTransaction>(
        &'a self,
        transaction: &'a T,
    ) -> impl Stream<Item = EngineResult<(Uuid, Row, bool, bool)>> + MaybeSend + 'a {
        stream! {
            let states = self.scan_row_states(transaction,crate::ENGINE_TABLES_STORAGE);
            pin_mut!(states);
            while let Some(state) = states.next().await {
                let (id,row,deleted) = state?;
                let dropped = self.table_definition_was_dropped(transaction,&id).await?;
                yield Ok((id,row,deleted,dropped));
            }
        }
    }

    fn put_row<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: Uuid,
        value: Row,
    ) -> impl Future<Output = EngineResult<()>> + MaybeSend;
    fn remove_row<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: &Uuid,
    ) -> impl Future<Output = EngineResult<Option<Row>>> + MaybeSend;
    fn encode_row<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: &Uuid,
        value: &Row,
        changed_columns: &[usize],
    ) -> impl Future<Output = EngineResult<Vec<u8>>> + MaybeSend;
    /// Decodes one committed row payload into raw native changes for history synchronization.
    /// The default preserves the existing payload for codecs without a native decoder.
    ///
    /// # Errors
    ///
    /// Returns an error when the codec cannot decode its committed row payload.
    #[cfg(feature = "std")]
    fn committed_changes(&self, value: &[u8]) -> EngineResult<Vec<Vec<u8>>> {
        Ok(Vec::from([value.to_vec()]))
    }
    /// User-table catalogs contain every live table and field row from this operation's snapshot.
    fn conflicted_columns<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: &Uuid,
        table_rows: &[(Uuid, Row)],
        table_fields: &[(Uuid, Row)],
    ) -> impl Future<Output = EngineResult<Vec<usize>>> + MaybeSend;
    fn conflict_values<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: &Uuid,
    ) -> impl Future<Output = EngineResult<Vec<(usize, Vec<value::Value>)>>> + MaybeSend;
    fn encode_resolution<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: &Uuid,
        value: &Row,
        changed_columns: &[usize],
    ) -> impl Future<Output = EngineResult<Vec<u8>>> + MaybeSend;
    fn merge_row<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: Uuid,
        value: &[u8],
    ) -> impl Future<Output = EngineResult<(Option<Row>, Option<Row>)>> + MaybeSend;
    /// Mutates one row from a single load and returns `(old_row, new_row, encoded_delta)`.
    #[allow(
        clippy::too_many_arguments,
        reason = "single-load row mutation keeps limit enforcement explicit"
    )]
    fn mutate_row<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: Uuid,
        value: &Row,
        changed_columns: &[usize],
        mode: MutationMode,
        max_history_bytes: Option<usize>,
    ) -> impl Future<Output = EngineResult<(Option<Row>, Option<Row>, Vec<u8>)>> + MaybeSend {
        async move {
            if mode == MutationMode::Insert {
                if self.row_is_deleted(transaction, table, &row).await? {
                    return Err(crate::EngineError::InvalidQuery("Primary key was deleted"));
                }
                if self.get_row(transaction, table, &row).await?.is_some() {
                    return Err(crate::EngineError::InvalidQuery(
                        "Primary key already exists",
                    ));
                }
            }
            let encoded = if mode == MutationMode::Resolve {
                self.encode_resolution(transaction, table, &row, value, changed_columns)
                    .await?
            } else {
                self.encode_row(transaction, table, &row, value, changed_columns)
                    .await?
            };
            if max_history_bytes.is_some_and(|limit| encoded.len() > limit) {
                return Err(crate::EngineError::LimitExceeded);
            }
            let (old, new) = self.merge_row(transaction, table, row, &encoded).await?;
            Ok((old, new, encoded))
        }
    }
    fn delete_row<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: &Uuid,
    ) -> impl Future<Output = EngineResult<(Option<Row>, Option<Row>)>> + MaybeSend;
    fn row_is_deleted<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: &Uuid,
    ) -> impl Future<Output = EngineResult<bool>> + MaybeSend;
    fn row_has_dropped_definition<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: &Uuid,
    ) -> impl Future<Output = EngineResult<bool>> + MaybeSend {
        let _ = (transaction, table, row);
        async { Ok(false) }
    }
    fn table_definition_was_dropped<T: ReadTransaction>(
        &self,
        transaction: &T,
        row: &Uuid,
    ) -> impl Future<Output = EngineResult<bool>> + MaybeSend {
        let _ = (transaction, row);
        async { Ok(false) }
    }
    fn drop_table_definition<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        row: &Uuid,
        event: Uuid,
    ) -> impl Future<Output = EngineResult<()>> + MaybeSend {
        async move {
            let _ = (transaction, row, event);
            Err(crate::EngineError::Unsupported(
                "Row codec does not support causal table drops",
            ))
        }
    }
    fn table_drop_events<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
    ) -> impl Future<Output = EngineResult<Vec<Uuid>>> + MaybeSend {
        let _ = (transaction, table);
        async { Ok(Vec::new()) }
    }
    fn set_observed_table_drops<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        row: &Uuid,
        events: Vec<Uuid>,
    ) -> impl Future<Output = EngineResult<()>> + MaybeSend {
        let _ = (transaction, row, events);
        async { Ok(()) }
    }
    fn observed_table_drops<T: ReadTransaction>(
        &self,
        transaction: &T,
        row: &Uuid,
    ) -> impl Future<Output = EngineResult<Vec<Uuid>>> + MaybeSend {
        let _ = (transaction, row);
        async { Ok(Vec::new()) }
    }
}
