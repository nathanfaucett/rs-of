extern crate alloc;

use alloc::{boxed::Box, vec::Vec};
use core::future::ready;

use engine::{
    DocumentChangeId as SyncChangeId, EngineError, EngineResult, ReadTransaction, RowCodec,
    RowReconciler as SyncRowCodec, Uuid, WriteTransaction,
};
use futures::{
    StreamExt,
    stream::{Stream, unfold},
};
use value::{Row, Value};

pub struct TestCodec;

fn decode(bytes: &[u8]) -> EngineResult<Row> {
    postcard::from_bytes(bytes).map_err(EngineError::custom)
}

impl RowCodec for TestCodec {
    async fn ensure_table<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
    ) -> EngineResult<()> {
        transaction.ensure_table(table).await
    }

    async fn drop_table<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
    ) -> EngineResult<()> {
        transaction.drop_table(table).await
    }

    async fn get_row<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: &Uuid,
    ) -> EngineResult<Option<Row>> {
        transaction
            .get_bytes(table, row.as_bytes())
            .await?
            .map(|bytes| decode(&bytes))
            .transpose()
    }

    fn scan_rows<'a, T: ReadTransaction>(
        &'a self,
        transaction: &'a T,
        table: &'a str,
        _catalog: Option<engine::RowCatalog<'a>>,
    ) -> impl Stream<Item = EngineResult<(Uuid, Row)>> + Send + 'a {
        transaction.scan_bytes(table).map(|entry| {
            let (id, value) = entry?;
            Ok((
                Uuid::from_slice(&id).map_err(EngineError::custom)?,
                decode(&value)?,
            ))
        })
    }

    async fn put_row<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: Uuid,
        value: Row,
    ) -> EngineResult<()> {
        transaction
            .put_bytes(
                table,
                row.as_bytes().to_vec(),
                postcard::to_allocvec(&value).map_err(EngineError::custom)?,
            )
            .await
    }

    async fn remove_row<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: &Uuid,
    ) -> EngineResult<Option<Row>> {
        transaction
            .remove_bytes(table, row.as_bytes())
            .await?
            .map(|bytes| decode(&bytes))
            .transpose()
    }

    fn encode_row<T: ReadTransaction>(
        &self,
        _transaction: &T,
        _table: &str,
        _row: &Uuid,
        value: &Row,
        _changed_columns: &[usize],
    ) -> impl Future<Output = EngineResult<Vec<u8>>> + Send {
        ready(postcard::to_allocvec(value).map_err(EngineError::custom))
    }

    fn conflicted_columns<T: ReadTransaction>(
        &self,
        _transaction: &T,
        _table: &str,
        _row: &Uuid,
        _table_rows: &[(Uuid, Row)],
        _table_fields: &[(Uuid, Row)],
    ) -> impl Future<Output = EngineResult<Vec<usize>>> + Send {
        ready(Ok(Vec::new()))
    }

    fn conflict_values<T: ReadTransaction>(
        &self,
        _transaction: &T,
        _table: &str,
        _row: &Uuid,
    ) -> impl Future<Output = EngineResult<Vec<(usize, Vec<Value>)>>> + Send {
        ready(Ok(Vec::new()))
    }

    async fn encode_resolution<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: &Uuid,
        value: &Row,
        changed_columns: &[usize],
    ) -> EngineResult<Vec<u8>> {
        self.encode_row(transaction, table, row, value, changed_columns)
            .await
    }

    async fn merge_row<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: Uuid,
        value: &[u8],
    ) -> EngineResult<(Option<Row>, Option<Row>)> {
        let old = self.get_row(transaction, table, &row).await?;
        let decoded = decode(value)?;
        self.put_row(transaction, table, row, decoded.clone())
            .await?;
        Ok((old, Some(decoded)))
    }

    async fn delete_row<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: &Uuid,
    ) -> EngineResult<(Option<Row>, Option<Row>)> {
        Ok((self.remove_row(transaction, table, row).await?, None))
    }

    fn row_is_deleted<T: ReadTransaction>(
        &self,
        _transaction: &T,
        _table: &str,
        _row: &Uuid,
    ) -> impl Future<Output = EngineResult<bool>> + Send {
        ready(Ok(false))
    }
}

impl SyncRowCodec for TestCodec {
    fn row_ids<'a, T: ReadTransaction>(
        &'a self,
        transaction: &'a T,
        table: &'a str,
    ) -> impl futures::Stream<Item = EngineResult<Uuid>> + Send + 'a {
        let entries = transaction.scan_bytes(table);
        unfold(Box::pin(entries), |mut entries| async move {
            match entries.as_mut().next().await {
                None => None,
                Some(Err(EngineError::Custom(message))) if message == "Table not found" => None,
                Some(Err(error)) => Some((Err(error), entries)),
                Some(Ok((id, _))) => {
                    Some((Uuid::from_slice(&id).map_err(EngineError::custom), entries))
                }
            }
        })
    }

    async fn export_state<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
        max_bytes: usize,
    ) -> EngineResult<Option<Vec<u8>>> {
        let state = transaction.get_bytes(table, row.as_bytes()).await?;
        if state.as_ref().is_some_and(|state| state.len() > max_bytes) {
            return Err(EngineError::custom("sync state payload exceeds budget"));
        }
        Ok(state)
    }

    fn manifest_digest(
        &self,
        state: &[u8],
        metadata: &[u8],
    ) -> EngineResult<engine::DocumentDigest> {
        use sha2::{Digest, Sha256};
        let heads = if state.is_empty() {
            Vec::new()
        } else {
            alloc::vec![Sha256::digest(state).into()]
        };
        Ok(engine::DocumentDigest::from_heads_and_metadata(
            &heads, metadata,
        ))
    }

    async fn merge_state<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: Uuid,
        state: &[u8],
    ) -> EngineResult<(Option<Row>, Option<Row>)> {
        self.merge_row(transaction, table, row, state).await
    }

    fn export_metadata<T: ReadTransaction>(
        &self,
        _transaction: &T,
        _table: &str,
        _row: Uuid,
    ) -> impl Future<Output = EngineResult<Vec<u8>>> + Send {
        ready(Ok(Vec::new()))
    }

    fn merge_metadata<T: WriteTransaction>(
        &self,
        _transaction: &mut T,
        _table: &str,
        _row: Uuid,
        _metadata: &[u8],
    ) -> impl Future<Output = EngineResult<()>> + Send {
        ready(Ok(()))
    }

    fn change_inventory<T: ReadTransaction>(
        &self,
        _transaction: &T,
        _table: &str,
        _row: Uuid,
        _max_bytes: usize,
    ) -> impl Future<Output = EngineResult<Vec<SyncChangeId>>> + Send {
        ready(Ok(Vec::new()))
    }

    async fn export_change<T: ReadTransaction>(
        &self,
        transaction: &T,
        _table: &str,
        _row: Uuid,
        id: &SyncChangeId,
        max_bytes: usize,
    ) -> EngineResult<Option<Vec<u8>>> {
        let payload = transaction.get_bytes("__test_changes", &id.0).await?;
        if payload
            .as_ref()
            .is_some_and(|payload| payload.len() > max_bytes)
        {
            return Err(EngineError::custom("sync change payload exceeds budget"));
        }
        Ok(payload)
    }

    fn apply_change<T: WriteTransaction>(
        &self,
        _transaction: &mut T,
        _table: &str,
        _row: Uuid,
        _id: &SyncChangeId,
        _payload: &[u8],
    ) -> impl Future<Output = EngineResult<(Option<Row>, Option<Row>)>> + Send {
        ready(Err(EngineError::SyncDependencyUnavailable))
    }
}
