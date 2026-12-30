use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::atomic::{AtomicU64, Ordering},
};

use core::{mem::take, ops::Bound};

use platform::MaybeSend;

use async_stream::stream;
use automerge::legacy::{Key, ObjectId, OpType};
use automerge::transaction::Transactable;
use automerge::{
    ActorId, AutoCommit, Change, LoadOptions, OnPartialLoad, ROOT, ReadDoc, ScalarValue,
    Value as AutomergeValue,
};
use btree::BTreeRead;
use btree_automerge::{
    AutomergeChangeStore, DocumentChangeKey, DocumentId, ThresholdPolicy, hash_heads,
    reconstruct_document_values, run_compaction,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use engine::{
    BytesTable, BytesTableTransaction, DocumentChangeId, DocumentDigest, DocumentSummary,
    ENGINE_INDEX_FIELDS_STORAGE, ENGINE_INDICES_STORAGE, ENGINE_TABLE_FIELDS_STORAGE,
    ENGINE_TABLES_STORAGE, EngineError, EngineResult, ExportedDelta, InspectedHistory,
    ReadTransaction, RowCatalog, RowCodec, RowReconciler, RowStateView, RowSyncSummary,
    TableStateView, Uuid, WriteTransaction, catalog_table_for_storage,
};
use futures::{Stream, StreamExt, future::Either, pin_mut, stream as futures_stream};
use value::{Row, Value, ValueType};

use crate::{
    RowMetadata, RowSummary, TombstoneClaims,
    catalog_cache::{CatalogCache, CatalogSnapshots},
    summary::is_small_tombstone_value,
};

const COLUMN_COUNT_BYTES: usize = size_of::<u32>();
const DOCUMENT_COLUMNS: &str = "\0engine_columns";
const DOCUMENT_SCHEMA: &str = "\0engine_schema";
const RESOLUTION_ACTOR_DOMAIN: &[u8] = b"ofdb-sql-envelope-resolution-actor-v1";

#[derive(Debug)]
pub struct AutomergeRowCodec {
    actor_prefix: [u8; 16],
    actor_counter: AtomicU64,
    compaction_policy: ThresholdPolicy,
    catalog: CatalogCache,
    catalog_snapshots: CatalogSnapshots,
}

impl AutomergeRowCodec {
    #[must_use]
    pub fn new() -> Self {
        Self::with_compaction_policy(ThresholdPolicy::default())
    }

    #[must_use]
    pub fn with_compaction_policy(compaction_policy: ThresholdPolicy) -> Self {
        Self {
            actor_prefix: *Uuid::now_v7().as_bytes(),
            actor_counter: AtomicU64::new(0),
            compaction_policy,
            catalog: CatalogCache::default(),
            catalog_snapshots: CatalogSnapshots::default(),
        }
    }

    #[must_use]
    pub fn next_actor(&self) -> ActorId {
        let mut bytes = [0u8; 24];
        bytes[..16].copy_from_slice(&self.actor_prefix);
        bytes[16..].copy_from_slice(
            &self
                .actor_counter
                .fetch_add(1, Ordering::Relaxed)
                .to_be_bytes(),
        );
        ActorId::from(bytes.as_slice())
    }
}

impl Default for AutomergeRowCodec {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Column {
    id: String,
    default: Value,
}

struct LoadedRow {
    summary: Option<RowSummary>,
    doc: Option<AutoCommit>,
    chunk_keys: Vec<DocumentChangeKey>,
    chunk_count: u32,
    chunk_bytes: u64,
}

impl AutomergeRowCodec {
    fn scoped_decode<'a, D: Deserialize<'a>>(bytes: &'a [u8]) -> EngineResult<D> {
        let (value, remaining) = postcard::take_from_bytes(bytes).map_err(EngineError::custom)?;
        if !remaining.is_empty() {
            return Err(EngineError::InvalidQuery(
                "Trailing bytes in scoped history value",
            ));
        }
        Ok(value)
    }

    fn document_id(row: &Uuid) -> DocumentId {
        row.as_bytes().to_vec()
    }

    fn row_id(id: &[u8]) -> EngineResult<Uuid> {
        Uuid::from_slice(id).map_err(EngineError::custom)
    }

    fn catalog_states<'a, T>(
        &'a self,
        transaction: &'a T,
        table: &'a str,
    ) -> impl Stream<Item = EngineResult<(Uuid, Row, bool)>> + MaybeSend + 'a
    where
        T: ReadTransaction,
    {
        stream! {
            let entries = transaction.scan_bytes(table);
            pin_mut!(entries);
            let mut source = Vec::new();
            while let Some(entry) = entries.next().await {
                source.push(entry?);
            }
            let digest = CatalogSnapshots::digest(&source);
            if let Some(rows) = self.catalog_snapshots.get(table, &digest) {
                for state in rows {
                    yield Ok(state);
                }
            } else {
                let mut rows = Vec::new();
                let mut history: Vec<(DocumentChangeKey, Vec<u8>)> = Vec::new();
                for (key, bytes) in &source {
                    let key = DocumentChangeKey::decode_ordered(key).map_err(EngineError::custom)?;
                    let completed = if history.first().is_some_and(|(previous, _)| previous.id() != key.id()) {
                        Box::pin(self.catalog_state(table, take(&mut history))).await?
                    } else {
                        None
                    };
                    if let Some(state) = completed {
                        rows.push(state.clone());
                        yield Ok(state);
                    }
                    history.push((key, bytes.clone()));
                }
                if let Some(state) = Box::pin(self.catalog_state(table, history)).await? {
                    rows.push(state.clone());
                    yield Ok(state);
                }
                self.catalog_snapshots.insert(table, digest, rows);
            }
        }
    }

    async fn catalog_state(
        &self,
        table: &str,
        history: Vec<(DocumentChangeKey, Vec<u8>)>,
    ) -> EngineResult<Option<(Uuid, Row, bool)>> {
        let Some(first) = history.first() else {
            return Ok(None);
        };
        let id = first.0.id().clone();
        let row = Self::row_id(&id)?;
        let summary_key = DocumentChangeKey::new_summary(id.clone());
        let summary = history
            .iter()
            .find(|(key, _)| *key == summary_key)
            .map(|(_, bytes)| RowSummary::from_bytes(bytes))
            .transpose()?;
        let deleted = summary.as_ref().is_some_and(|s| s.metadata.deleted);
        let has_chunks = history.iter().any(|(key, _)| !key.r#type().is_summary());
        let columns = catalog_table_for_storage(table)
            .ok_or_else(|| EngineError::custom("Invalid catalog storage"))?
            .columns()
            .iter()
            .map(|column| Column {
                id: String::from(*column),
                default: Value::Null,
            })
            .collect::<Vec<_>>();
        if !has_chunks {
            let Some(summary) = summary else {
                return Ok(None);
            };
            if !deleted {
                return Ok(None);
            }
            let Some(tombstone) = summary.metadata.tombstone.as_ref() else {
                return Ok(None);
            };
            let value = Self::decode_row_from_tombstone(tombstone, &columns);
            return Ok(Some((row, value, true)));
        }
        if let Some(value) = self.catalog.get(table, &id, &history) {
            return Ok(Some((row, value, deleted)));
        }
        let (doc_id, value) = {
            let source = history
                .iter()
                .filter(|(key, _)| !key.r#type().is_summary())
                .cloned()
                .map(Ok);
            let documents = reconstruct_document_values(futures_stream::iter(source));
            pin_mut!(documents);
            let (doc_id, document) = documents
                .next()
                .await
                .ok_or_else(|| EngineError::custom("Missing catalog document"))?
                .map_err(EngineError::custom)?;
            (doc_id, Self::decode_row(&document, &columns)?)
        };
        self.catalog.insert(table, doc_id, history, value.clone());
        Ok(Some((row, value, deleted)))
    }

    fn columns<'a, T>(
        &'a self,
        transaction: &'a T,
        table: &'a str,
        fallback_count: usize,
        catalog: Option<RowCatalog<'a>>,
    ) -> impl Future<Output = EngineResult<Vec<Column>>> + MaybeSend + 'a
    where
        T: ReadTransaction,
    {
        Box::pin(async move {
            if let Some(catalog_table) = catalog_table_for_storage(table) {
                return Ok(catalog_table
                    .columns()
                    .iter()
                    .map(|column| Column {
                        id: String::from(*column),
                        default: Value::Null,
                    })
                    .collect());
            }

            let tables = match catalog {
                Some((tables, _)) => Either::Left(futures_stream::iter(
                    tables.iter().map(|(id, row)| Ok((*id, row.clone(), false))),
                )),
                None => {
                    Either::Right(self.catalog_states(transaction, engine::ENGINE_TABLES_STORAGE))
                }
            };
            pin_mut!(tables);
            let mut table_id = None;
            while let Some(entry) = tables.next().await {
                let (identity, row, deleted) = entry?;
                if !deleted
                    && row.values.first().and_then(Value::as_text) == Some(table)
                    && table_id.is_none_or(|selected| identity > selected)
                {
                    table_id = Some(identity);
                }
            }
            let mut columns = Vec::new();
            if let Some(table_id) = table_id {
                let fields = match catalog {
                    Some((_, fields)) => Either::Left(futures_stream::iter(
                        fields
                            .iter()
                            .map(|field| Ok((Uuid::nil(), field.clone(), false))),
                    )),
                    None => {
                        Either::Right(self.catalog_states(transaction, ENGINE_TABLE_FIELDS_STORAGE))
                    }
                };
                pin_mut!(fields);
                while let Some(field) = fields.next().await {
                    let (_, field, deleted) = field?;
                    if deleted
                        || field.values.first().and_then(Value::as_uuid).copied() != Some(table_id)
                    {
                        continue;
                    }
                    let id = field
                        .values
                        .get(2)
                        .and_then(Value::to_text)
                        .ok_or_else(|| EngineError::custom("Invalid table field name"))?;
                    let index = field
                        .values
                        .get(5)
                        .and_then(Value::to_integer)
                        .ok_or_else(|| EngineError::custom("Invalid table field column index"))?;
                    let default = field
                        .values
                        .get(4)
                        .cloned()
                        .ok_or_else(|| EngineError::custom("Invalid table field default"))?;
                    columns.push((index, Column { id, default }));
                }
            }
            columns.sort_by(|(left_index, left), (right_index, right)| {
                left_index
                    .cmp(right_index)
                    .then_with(|| left.id.cmp(&right.id))
            });
            if columns.is_empty() {
                return Ok((0..fallback_count)
                    .map(|index| Column {
                        id: index.to_string(),
                        default: Value::Null,
                    })
                    .collect());
            }
            Ok(columns.into_iter().map(|(_, column)| column).collect())
        })
    }

    fn decode_row_from_tombstone(tombstone: &TombstoneClaims, columns: &[Column]) -> Row {
        let mut values = Vec::with_capacity(columns.len());
        for column in columns {
            let value = tombstone
                .value_for(&column.id)
                .cloned()
                .unwrap_or_else(|| column.default.clone());
            values.push(value);
        }
        Row::new(values)
    }

    async fn read_summary<T>(
        transaction: &T,
        table: &str,
        id: &DocumentId,
    ) -> EngineResult<Option<RowSummary>>
    where
        T: ReadTransaction,
    {
        let key = DocumentChangeKey::new_summary(id.clone()).encode_ordered();
        transaction
            .get_bytes(table, &key)
            .await?
            .map(|bytes| RowSummary::from_bytes(&bytes))
            .transpose()
    }

    /// Reads the persisted summary record for a row.
    ///
    /// # Errors
    ///
    /// Returns an error when storage reads or summary decoding fails.
    pub async fn read_row_summary<T: ReadTransaction>(
        transaction: &T,
        table: &str,
        row: &Uuid,
    ) -> EngineResult<Option<RowSummary>> {
        Self::read_summary(transaction, table, &Self::document_id(row)).await
    }

    async fn write_summary<T>(
        transaction: &mut T,
        table: &str,
        id: &DocumentId,
        summary: &RowSummary,
    ) -> EngineResult<()>
    where
        T: WriteTransaction,
    {
        let key = DocumentChangeKey::new_summary(id.clone()).encode_ordered();
        transaction.set_key_invalidation(table, &key, Some(id.clone()));
        transaction.put_bytes(table, key, summary.to_bytes()?).await
    }

    async fn load_row_state<T>(
        transaction: &T,
        table: &str,
        id: &DocumentId,
        skip_deleted_doc: bool,
    ) -> EngineResult<LoadedRow>
    where
        T: ReadTransaction,
    {
        let changes = AutomergeChangeStore::new(BytesTable::new(transaction, table));
        let entries = changes.range(DocumentChangeKey::range_for(id));
        pin_mut!(entries);
        let mut summary = None;
        let mut doc: Option<AutoCommit> = None;
        let mut chunk_keys = Vec::new();
        let mut chunk_count = 0u32;
        let mut chunk_bytes = 0u64;
        while let Some(entry) = entries.next().await {
            let (key, data) = entry.map_err(EngineError::custom)?;
            if key.r#type().is_summary() {
                summary = Some(RowSummary::from_bytes(&data)?);
                continue;
            }
            chunk_count = chunk_count.saturating_add(1);
            chunk_bytes = chunk_bytes.saturating_add(data.len() as u64);
            chunk_keys.push(key.clone());
            if skip_deleted_doc && summary.as_ref().is_some_and(|s| s.metadata.deleted) {
                continue;
            }
            if let Some(existing) = doc.as_mut() {
                existing
                    .load_incremental(&data)
                    .map_err(EngineError::custom)?;
            } else if key.r#type().is_snapshot() {
                doc = Some(AutoCommit::load(&data).map_err(EngineError::custom)?);
            } else {
                return Err(EngineError::custom(format!(
                    "Expected snapshot for document {:x?}, but found incremental",
                    key.id()
                )));
            }
        }
        Ok(LoadedRow {
            summary,
            doc,
            chunk_keys,
            chunk_count,
            chunk_bytes,
        })
    }

    fn document<'a, T>(
        transaction: &'a T,
        table: &'a str,
        id: &'a DocumentId,
    ) -> impl Future<Output = EngineResult<Option<AutoCommit>>> + MaybeSend + 'a
    where
        T: ReadTransaction,
    {
        Box::pin(async move {
            Ok(Self::load_row_state(transaction, table, id, false)
                .await?
                .doc)
        })
    }

    async fn row_metadata<T>(transaction: &T, table: &str, row: &Uuid) -> EngineResult<RowMetadata>
    where
        T: ReadTransaction,
    {
        let id = Self::document_id(row);
        Ok(Self::read_summary(transaction, table, &id)
            .await?
            .map_or_else(RowMetadata::default, |summary| summary.metadata))
    }

    async fn metadata_deleted<T>(transaction: &T, table: &str, row: &Uuid) -> EngineResult<bool>
    where
        T: ReadTransaction,
    {
        Ok(Self::row_metadata(transaction, table, row).await?.deleted)
    }

    fn should_compact_chunks(&self, count: u32, bytes: u64) -> bool {
        use btree_automerge::CompactionPolicy;
        let count_usize = usize::try_from(count).unwrap_or(usize::MAX);
        let bytes_usize = usize::try_from(bytes).unwrap_or(usize::MAX);
        count > 1
            && self
                .compaction_policy
                .should_compact(count_usize, bytes_usize)
    }

    fn chunk_hash(bytes: &[u8]) -> [u8; 32] {
        Sha256::digest(bytes).into()
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "document persistence shares loaded state, compaction, and optional pre-saved snapshot"
    )]
    async fn write_document_and_summary<T>(
        &self,
        transaction: &mut T,
        table: &str,
        id: &DocumentId,
        document: &mut AutoCommit,
        metadata: RowMetadata,
        previous_heads: &[automerge::ChangeHash],
        loaded_keys: &[DocumentChangeKey],
        loaded_count: u32,
        loaded_bytes: u64,
        pre_saved_snapshot: Option<Vec<u8>>,
        force_compact: bool,
    ) -> EngineResult<()>
    where
        T: WriteTransaction,
    {
        let heads: Vec<[u8; 32]> = {
            let mut heads: Vec<[u8; 32]> = document.get_heads().into_iter().map(|h| h.0).collect();
            heads.sort_unstable();
            heads.dedup();
            heads
        };
        let (delta_count, delta_bytes) = if loaded_count == 0 {
            let snapshot = pre_saved_snapshot.unwrap_or_else(|| document.save());
            let size = snapshot.len() as u64;
            let key = DocumentChangeKey::new_snapshot(id.clone(), hash_heads(document.get_heads()))
                .encode_ordered();
            transaction.set_key_invalidation(table, &key, None);
            transaction.put_bytes(table, key, snapshot).await?;
            (1u32, size)
        } else if force_compact {
            let mut store =
                AutomergeChangeStore::new(BytesTableTransaction::non_logical(transaction, table));
            let saved_bytes = run_compaction(&mut store, id, document)
                .await
                .map_err(EngineError::custom)?;
            (1u32, saved_bytes as u64)
        } else {
            let delta = document.save_after(previous_heads);
            let next_count = loaded_count.saturating_add(1);
            let next_bytes = loaded_bytes.saturating_add(delta.len() as u64);
            if self.should_compact_chunks(next_count, next_bytes) {
                let mut store = AutomergeChangeStore::new(BytesTableTransaction::non_logical(
                    transaction,
                    table,
                ));
                let saved_bytes = run_compaction(&mut store, id, document)
                    .await
                    .map_err(EngineError::custom)?;
                (1u32, saved_bytes as u64)
            } else {
                let chunk_key =
                    DocumentChangeKey::new_incremental(id.clone(), Self::chunk_hash(&delta));
                let existed = loaded_keys.iter().any(|existing| existing == &chunk_key);
                if existed {
                    (loaded_count, loaded_bytes)
                } else {
                    let encoded = chunk_key.encode_ordered();
                    transaction.set_key_invalidation(table, &encoded, None);
                    transaction.put_bytes(table, encoded, delta).await?;
                    (next_count, next_bytes)
                }
            }
        };
        let summary = RowSummary {
            heads,
            metadata,
            delta_count,
            delta_bytes,
        };
        Self::write_summary(transaction, table, id, &summary).await
    }

    async fn prune_chunks<T>(
        transaction: &mut T,
        table: &str,
        chunk_keys: &[DocumentChangeKey],
    ) -> EngineResult<()>
    where
        T: WriteTransaction,
    {
        for key in chunk_keys {
            if !key.r#type().is_summary() {
                let encoded = key.encode_ordered();
                transaction.set_key_invalidation(table, &encoded, None);
                transaction.remove_bytes(table, &encoded).await?;
            }
        }
        Ok(())
    }

    fn scan_row_records<'a, T: ReadTransaction>(
        transaction: &'a T,
        table: &'a str,
        skip_deleted_docs: bool,
    ) -> impl Stream<Item = EngineResult<(DocumentId, Option<RowSummary>, Option<AutoCommit>)>>
    + MaybeSend
    + 'a {
        stream! {
            let entries = transaction.scan_bytes(table);
            pin_mut!(entries);
            let mut current_id: Option<DocumentId> = None;
            let mut current_summary: Option<RowSummary> = None;
            let mut current_doc: Option<AutoCommit> = None;
            let mut skip_current = false;

            while let Some(entry) = entries.next().await {
                let (raw_key, data) = entry?;
                let key = DocumentChangeKey::decode_ordered(&raw_key).map_err(EngineError::custom)?;
                if current_id.as_ref().is_some_and(|id| id != key.id()) {
                    let id = current_id.take().expect("current id present");
                    let summary = current_summary.take();
                    let doc = current_doc.take();
                    skip_current = false;
                    yield Ok((id, summary, doc));
                }
                if current_id.is_none() {
                    current_id = Some(key.id().clone());
                }
                if key.r#type().is_summary() {
                    let summary = RowSummary::from_bytes(&data)?;
                    skip_current = summary.metadata.deleted
                        && (skip_deleted_docs || summary.metadata.tombstone.is_some());
                    current_summary = Some(summary);
                    continue;
                }
                if skip_current {
                    continue;
                }
                if let Some(doc) = current_doc.as_mut() {
                    doc.load_incremental(&data).map_err(EngineError::custom)?;
                } else if key.r#type().is_snapshot() {
                    current_doc = Some(AutoCommit::load(&data).map_err(EngineError::custom)?);
                } else {
                    yield Err(EngineError::custom(format!(
                        "Expected snapshot for document {:x?}, but found incremental",
                        key.id()
                    )));
                    return;
                }
            }

            if let Some(id) = current_id {
                yield Ok((id, current_summary, current_doc));
            }
        }
    }

    async fn document_has_dropped_definition<T>(
        transaction: &T,
        document: &AutoCommit,
    ) -> EngineResult<bool>
    where
        T: ReadTransaction,
    {
        for schema_id in Self::document_schema_ids(document)? {
            if !Self::row_metadata(transaction, engine::ENGINE_TABLES_STORAGE, &schema_id)
                .await?
                .drop_events
                .is_empty()
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn document_is_stale<T>(
        &self,
        transaction: &T,
        table: &str,
        document: &AutoCommit,
    ) -> EngineResult<bool>
    where
        T: ReadTransaction,
    {
        if catalog_table_for_storage(table).is_some() {
            return Ok(false);
        }
        if Self::document_has_dropped_definition(transaction, document).await? {
            return Ok(true);
        }
        if !Self::document_schema_ids(document)?.is_empty() {
            return Ok(false);
        }
        let tables = self.catalog_states(transaction, engine::ENGINE_TABLES_STORAGE);
        pin_mut!(tables);
        while let Some(entry) = tables.next().await {
            let (id, value, _) = entry?;
            if value.values.first().and_then(Value::as_text) == Some(table)
                && !Self::row_metadata(transaction, engine::ENGINE_TABLES_STORAGE, &id)
                    .await?
                    .drop_events
                    .is_empty()
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn decode_row(document: &AutoCommit, columns: &[Column]) -> EngineResult<Row> {
        let mut values = Vec::with_capacity(columns.len());
        for column in columns {
            let Some((AutomergeValue::Scalar(value), _)) = document
                .get(ROOT, &column.id)
                .map_err(EngineError::custom)?
            else {
                values.push(column.default.clone());
                continue;
            };
            let ScalarValue::Bytes(bytes) = value.as_ref() else {
                return Err(EngineError::custom(
                    "Logical row column is not encoded bytes",
                ));
            };
            values.push(postcard::from_bytes(bytes).map_err(EngineError::custom)?);
        }
        Ok(Row::new(values))
    }

    fn conflicted_columns(document: &AutoCommit, columns: &[Column]) -> EngineResult<Vec<usize>> {
        let mut result = Vec::new();
        for (index, column) in columns.iter().enumerate() {
            if document
                .get_all(ROOT, &column.id)
                .map_err(EngineError::custom)?
                .len()
                > 1
            {
                result.push(index);
            }
        }
        Ok(result)
    }

    fn document_conflict_values(
        document: &AutoCommit,
        columns: &[Column],
    ) -> EngineResult<Vec<(usize, Vec<Value>)>> {
        let mut conflicts = Vec::new();
        for (index, column) in columns.iter().enumerate() {
            let values = document
                .get_all(ROOT, &column.id)
                .map_err(EngineError::custom)?;
            if values.len() < 2 {
                continue;
            }
            let values = values
                .into_iter()
                .map(|(value, _)| {
                    let AutomergeValue::Scalar(value) = value else {
                        return Err(EngineError::custom(
                            "Logical row column is not encoded bytes",
                        ));
                    };
                    let ScalarValue::Bytes(bytes) = value.as_ref() else {
                        return Err(EngineError::custom(
                            "Logical row column is not encoded bytes",
                        ));
                    };
                    postcard::from_bytes(bytes.as_ref()).map_err(EngineError::custom)
                })
                .collect::<EngineResult<Vec<_>>>()?;
            conflicts.push((index, values));
        }
        Ok(conflicts)
    }

    fn has_conflicts(
        document: &AutoCommit,
        columns: &[Column],
        changed_columns: &[usize],
    ) -> EngineResult<bool> {
        for &index in changed_columns {
            let column = columns.get(index).ok_or(EngineError::InvalidQuery(
                "Logical row has an invalid column index",
            ))?;
            if document
                .get_all(ROOT, &column.id)
                .map_err(EngineError::custom)?
                .len()
                > 1
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Requires the current values of a protected group to come from one native change.
    ///
    /// # Errors
    ///
    /// Returns an error for missing, independently written, or conflicted fields.
    pub fn verify_history_group(state: &[u8], columns: &[&str]) -> EngineResult<()> {
        let incomplete = EngineError::InvalidQuery("Incomplete source history envelope");
        let mut document = AutoCommit::load(state).map_err(EngineError::custom)?;
        let mut operations = Vec::with_capacity(columns.len());
        for column in columns {
            let values = document
                .get_all(ROOT, *column)
                .map_err(EngineError::custom)?;
            let [(_, automerge::ObjId::Id(op, actor, _))] = values.as_slice() else {
                return Err(incomplete);
            };
            operations.push((*op, actor.clone()));
        }
        let Some((first, author)) = operations.first() else {
            return Err(incomplete);
        };
        if !document.get_changes(&[]).iter().any(|change| {
            let range = change.start_op().get()..=change.max_op();
            change.actor_id() == author
                && range.contains(first)
                && operations
                    .iter()
                    .all(|(op, actor)| actor == author && range.contains(op))
        }) {
            return Err(incomplete);
        }
        Ok(())
    }

    /// Adds a deterministic resolution to a live row snapshot without replacing its history.
    ///
    /// # Errors
    ///
    /// Returns an error if the live row or its complete history is unavailable, or encoding fails.
    pub async fn resolve_history_group<T: ReadTransaction + MaybeSend>(
        &self,
        tx: &T,
        table: &str,
        row: &Uuid,
        assignments: &[(String, Value)],
    ) -> EngineResult<Vec<u8>> {
        let mut document = Self::document(tx, table, &Self::document_id(row))
            .await?
            .ok_or(EngineError::InvalidQuery("Missing history envelope row"))?;
        if Self::metadata_deleted(tx, table, row).await?
            || !document.get_missing_deps(&[]).is_empty()
        {
            return Err(EngineError::InvalidQuery(
                "Unavailable history envelope row",
            ));
        }
        let mut sorted_heads: Vec<[u8; 32]> =
            document.get_heads().into_iter().map(|h| h.0).collect();
        sorted_heads.sort_unstable();
        sorted_heads.dedup();
        let writes = postcard::to_allocvec(assignments).map_err(EngineError::custom)?;
        let mut actor_hasher = Sha256::new();
        actor_hasher.update(RESOLUTION_ACTOR_DOMAIN);
        actor_hasher.update((sorted_heads.len() as u64).to_le_bytes());
        for head in &sorted_heads {
            actor_hasher.update(head);
        }
        actor_hasher.update((writes.len() as u64).to_le_bytes());
        actor_hasher.update(&writes);
        let actor = ActorId::from(actor_hasher.finalize().to_vec());
        if document
            .get_changes(&[])
            .iter()
            .any(|change| change.actor_id() == &actor)
        {
            return Err(EngineError::InvalidQuery(
                "History envelope resolution actor collision",
            ));
        }
        document.set_actor(actor);
        for (column, value) in assignments {
            let bytes = postcard::to_allocvec(value).map_err(EngineError::custom)?;
            document
                .put(ROOT, column, ScalarValue::Bytes(bytes))
                .map_err(EngineError::custom)?;
        }
        // Snapshot bytes depend on change order, even when the native heads agree.
        let mut changes = document.get_changes(&[]);
        changes.sort_unstable_by_key(Change::hash);
        let mut ordered = AutoCommit::new();
        ordered
            .apply_changes(changes)
            .map_err(EngineError::custom)?;
        if ordered.get_heads() != document.get_heads() {
            return Err(EngineError::SyncDependencyUnavailable);
        }
        Ok(ordered.save())
    }

    /// Checks for one original SQL insert with optional catalog identity stamp, and no later edits.
    ///
    /// # Errors
    ///
    /// Returns an error if the document cannot be decoded.
    pub fn is_unedited_insert(state: &[u8], columns: &[String]) -> EngineResult<bool> {
        let mut document = AutoCommit::load(state).map_err(EngineError::custom)?;
        Ok(Self::is_unedited_insert_document(&mut document, columns))
    }

    /// Checks whether canonical tombstone metadata marks an unedited insert.
    ///
    /// # Errors
    ///
    /// Returns an error if metadata bytes are malformed.
    pub fn tombstone_is_unedited_insert(metadata: &[u8]) -> EngineResult<bool> {
        let parsed = RowMetadata::from_canonical_bytes(metadata)?;
        Ok(parsed
            .tombstone
            .is_some_and(|claims| claims.unedited_insert && claims.mutated_columns.is_empty()))
    }

    fn is_unedited_insert_document(document: &mut AutoCommit, columns: &[String]) -> bool {
        fn initial_puts(change: &Change) -> Option<BTreeSet<String>> {
            let mut keys = BTreeSet::new();
            for op in change.decode().operations {
                let Key::Map(key) = op.key else {
                    return None;
                };
                if op.obj != ObjectId::Root
                    || op.insert
                    || !matches!(op.action, OpType::Put(ScalarValue::Bytes(_)))
                    || !keys.insert(key.to_string())
                {
                    return None;
                }
            }
            Some(keys)
        }

        if !document.get_missing_deps(&[]).is_empty() {
            return false;
        }
        let changes = document.get_changes(&[]);
        match changes.as_slice() {
            [insert] => {
                if !insert.deps().is_empty() {
                    return false;
                }
                initial_puts(insert).is_some_and(|keys| {
                    keys.len() == columns.len() + 2
                        && keys.contains(DOCUMENT_COLUMNS)
                        && keys.contains(DOCUMENT_SCHEMA)
                        && columns.iter().all(|column| keys.contains(column))
                })
            }
            [insert, stamp] => {
                if !insert.deps().is_empty() || stamp.deps() != [insert.hash()] {
                    return false;
                }
                initial_puts(insert).is_some_and(|keys| {
                    keys.len() == columns.len() + 1
                        && keys.contains(DOCUMENT_COLUMNS)
                        && columns.iter().all(|column| keys.contains(column))
                }) && initial_puts(stamp)
                    .is_some_and(|keys| keys.len() == 1 && keys.contains(DOCUMENT_SCHEMA))
            }
            _ => false,
        }
    }

    fn encode_row(&self, row: &Row, columns: &[Column]) -> EngineResult<AutoCommit> {
        let mut document = AutoCommit::new().with_actor(self.next_actor());
        Self::update_document(&mut document, row, columns)?;
        Ok(document)
    }

    fn write_columns_if_changed(document: &mut AutoCommit, columns: &[Column]) -> EngineResult<()> {
        let existing_count = document
            .get_all(ROOT, DOCUMENT_COLUMNS)
            .map_err(EngineError::custom)?
            .len();
        if existing_count == 1 && Self::stored_columns(document)?.as_deref() == Some(columns) {
            return Ok(());
        }
        let layout: Vec<_> = columns
            .iter()
            .map(|column| (column.id.clone(), column.default.clone()))
            .collect();
        document
            .put(
                ROOT,
                DOCUMENT_COLUMNS,
                ScalarValue::Bytes(postcard::to_allocvec(&layout).map_err(EngineError::custom)?),
            )
            .map_err(EngineError::custom)?;
        Ok(())
    }

    fn stored_columns(document: &AutoCommit) -> EngineResult<Option<Vec<Column>>> {
        let Some((AutomergeValue::Scalar(value), _)) = document
            .get(ROOT, DOCUMENT_COLUMNS)
            .map_err(EngineError::custom)?
        else {
            return Ok(None);
        };
        let ScalarValue::Bytes(bytes) = value.as_ref() else {
            return Err(EngineError::custom("Invalid row column layout"));
        };
        let layout: Vec<(String, Value)> =
            postcard::from_bytes(bytes).map_err(EngineError::custom)?;
        Ok(Some(
            layout
                .into_iter()
                .map(|(id, default)| Column { id, default })
                .collect(),
        ))
    }

    fn update_document(
        document: &mut AutoCommit,
        row: &Row,
        columns: &[Column],
    ) -> EngineResult<()> {
        Self::write_columns_if_changed(document, columns)?;
        for (value, column) in row.values.iter().zip(columns) {
            let bytes = postcard::to_allocvec(value).map_err(EngineError::custom)?;
            document
                .put(ROOT, &column.id, ScalarValue::Bytes(bytes))
                .map_err(EngineError::custom)?;
        }
        Ok(())
    }

    fn update_document_columns(
        document: &mut AutoCommit,
        row: &Row,
        columns: &[Column],
        changed_columns: &[usize],
    ) -> EngineResult<()> {
        Self::write_columns_if_changed(document, columns)?;
        for &index in changed_columns {
            let (value, column) =
                row.values
                    .get(index)
                    .zip(columns.get(index))
                    .ok_or(EngineError::InvalidQuery(
                        "Logical row has an invalid column index",
                    ))?;
            let bytes = postcard::to_allocvec(value).map_err(EngineError::custom)?;
            document
                .put(ROOT, &column.id, ScalarValue::Bytes(bytes))
                .map_err(EngineError::custom)?;
        }
        Ok(())
    }

    #[allow(
        clippy::map_err_ignore,
        reason = "column-count overflow has one stable error"
    )]
    fn encode_incremental(column_count: usize, bytes: &[u8]) -> EngineResult<Vec<u8>> {
        let column_count = u32::try_from(column_count)
            .map_err(|_| EngineError::InvalidQuery("Logical row has too many columns"))?;
        let mut value = Vec::with_capacity(COLUMN_COUNT_BYTES + bytes.len());
        value.extend_from_slice(&column_count.to_be_bytes());
        value.extend_from_slice(bytes);
        Ok(value)
    }

    fn native_changes(mut payload: &[u8]) -> EngineResult<Vec<Change>> {
        let mut changes = Vec::new();
        while !payload.is_empty() {
            // Automerge chunks have an eight-byte magic/checksum prefix, a type,
            // and an unsigned LEB128 body length. The native decoder validates each chunk.
            let mut end = 9usize;
            let mut length = 0usize;
            let mut shift = 0;
            loop {
                let byte = *payload
                    .get(end)
                    .ok_or_else(|| EngineError::custom("Truncated change header"))?;
                if shift >= usize::BITS || usize::from(byte & 0x7f) > (usize::MAX >> shift) {
                    return Err(EngineError::custom("Invalid change length"));
                }
                length |= usize::from(byte & 0x7f) << shift;
                end += 1;
                if byte & 0x80 == 0 {
                    break;
                }
                shift += 7;
            }
            let end = end
                .checked_add(length)
                .ok_or_else(|| EngineError::custom("Invalid change length"))?;
            let chunk = payload
                .get(..end)
                .ok_or_else(|| EngineError::custom("Truncated change payload"))?;
            let change = Change::try_from(chunk).map_err(EngineError::custom)?;
            // Validate this single chunk's checksum without requiring its history.
            AutoCommit::load_with_options(
                chunk,
                LoadOptions::new().on_partial_load(OnPartialLoad::Ignore),
            )
            .map_err(EngineError::custom)?;
            changes.push(change);
            payload = &payload[end..];
        }
        Ok(changes)
    }

    #[allow(
        clippy::map_err_ignore,
        reason = "fixed-width decoding has one stable invalid-row error"
    )]
    fn decode_incremental(value: &[u8]) -> EngineResult<(usize, &[u8])> {
        let Some((column_count, bytes)) = value.split_at_checked(COLUMN_COUNT_BYTES) else {
            return Err(EngineError::custom("Invalid Automerge row change"));
        };
        let column_count = u32::from_be_bytes(
            column_count
                .try_into()
                .map_err(|_| EngineError::custom("Invalid Automerge row change"))?,
        );
        Ok((column_count as usize, bytes))
    }

    async fn document_columns<T>(
        &self,
        transaction: &T,
        table: &str,
        _row: &Uuid,
        document: &AutoCommit,
    ) -> EngineResult<Vec<Column>>
    where
        T: ReadTransaction,
    {
        let columns = self.columns(transaction, table, 0, None).await?;
        if columns.is_empty() {
            Ok(Self::document_columns_for(document, &columns)?.into_owned())
        } else {
            Ok(columns)
        }
    }

    fn document_columns_for<'a>(
        document: &AutoCommit,
        columns: &'a [Column],
    ) -> EngineResult<Cow<'a, [Column]>> {
        if !columns.is_empty() {
            return Ok(Cow::Borrowed(columns));
        }
        if let Some(columns) = Self::stored_columns(document)? {
            return Ok(Cow::Owned(columns));
        }
        Ok(Cow::Owned(
            document
                .keys(ROOT)
                .filter(|key| key != DOCUMENT_COLUMNS && key != DOCUMENT_SCHEMA)
                .map(|id| Column {
                    id,
                    default: Value::Null,
                })
                .collect(),
        ))
    }

    async fn table_definition_id<T>(
        &self,
        transaction: &T,
        table: &str,
    ) -> EngineResult<Option<Uuid>>
    where
        T: ReadTransaction,
    {
        let tables = self.catalog_states(transaction, engine::ENGINE_TABLES_STORAGE);
        pin_mut!(tables);
        let mut selected = None;
        while let Some(entry) = tables.next().await {
            let (id, row, deleted) = entry?;
            if !deleted
                && row.values.first().and_then(Value::as_text) == Some(table)
                && selected.is_none_or(|selected_id| id > selected_id)
            {
                selected = Some(id);
            }
        }
        Ok(selected)
    }

    fn document_schema_ids(document: &AutoCommit) -> EngineResult<Vec<Uuid>> {
        let mut ids = Vec::new();
        for (value, _) in document
            .get_all(ROOT, DOCUMENT_SCHEMA)
            .map_err(EngineError::custom)?
        {
            let AutomergeValue::Scalar(value) = value else {
                return Err(EngineError::custom("Invalid row schema identity"));
            };
            let ScalarValue::Bytes(bytes) = value.as_ref() else {
                return Err(EngineError::custom("Invalid row schema identity"));
            };
            ids.push(Uuid::from_slice(bytes).map_err(EngineError::custom)?);
        }
        Ok(ids)
    }

    #[allow(
        clippy::too_many_lines,
        reason = "collects catalog, primary-key, and active-index columns in one pass"
    )]
    async fn required_tombstone_columns<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
    ) -> EngineResult<(Vec<Column>, BTreeSet<String>)> {
        if let Some(catalog) = catalog_table_for_storage(table) {
            let columns: Vec<Column> = catalog
                .columns()
                .iter()
                .map(|name| Column {
                    id: String::from(*name),
                    default: Value::Null,
                })
                .collect();
            let required = columns.iter().map(|col| col.id.clone()).collect();
            return Ok((columns, required));
        }

        let tables = self.catalog_states(transaction, ENGINE_TABLES_STORAGE);
        pin_mut!(tables);
        let mut table_id = None;
        while let Some(entry) = tables.next().await {
            let (identity, row, deleted) = entry?;
            if !deleted
                && row.values.first().and_then(Value::as_text) == Some(table)
                && table_id.is_none_or(|selected| identity > selected)
            {
                table_id = Some(identity);
            }
        }
        let mut indexed_cols = Vec::new();
        let mut required = BTreeSet::new();
        if let Some(table_id) = table_id {
            let fields = self.catalog_states(transaction, ENGINE_TABLE_FIELDS_STORAGE);
            pin_mut!(fields);
            while let Some(entry) = fields.next().await {
                let (_, field, deleted) = entry?;
                if deleted
                    || field.values.first().and_then(Value::as_uuid).copied() != Some(table_id)
                {
                    continue;
                }
                let id = field
                    .values
                    .get(2)
                    .and_then(Value::to_text)
                    .ok_or_else(|| EngineError::custom("Invalid table field name"))?;
                let position = field
                    .values
                    .get(5)
                    .and_then(Value::to_integer)
                    .ok_or_else(|| EngineError::custom("Invalid table field column index"))?;
                let default = field
                    .values
                    .get(4)
                    .cloned()
                    .ok_or_else(|| EngineError::custom("Invalid table field default"))?;
                if field.values.get(6).and_then(Value::to_bool) == Some(true) {
                    required.insert(id.clone());
                }
                indexed_cols.push((position, Column { id, default }));
            }
            let indices = self.catalog_states(transaction, ENGINE_INDICES_STORAGE);
            pin_mut!(indices);
            let mut active_indices: BTreeMap<String, (Uuid, Uuid)> = BTreeMap::new();
            while let Some(entry) = indices.next().await {
                let (idx_id, row, deleted) = entry?;
                if deleted {
                    continue;
                }
                let Some(name) = row.values.first().and_then(Value::to_text) else {
                    continue;
                };
                let Some(idx_table_id) = row.values.get(3).and_then(Value::to_uuid) else {
                    continue;
                };
                match active_indices.get(&name) {
                    Some((winner, _)) if idx_id <= *winner => {}
                    _ => {
                        active_indices.insert(name, (idx_id, idx_table_id));
                    }
                }
            }
            let target_indices: BTreeSet<Uuid> = active_indices
                .into_values()
                .filter(|(_, idx_table_id)| *idx_table_id == table_id)
                .map(|(idx_id, _)| idx_id)
                .collect();
            if !target_indices.is_empty() {
                let index_fields = self.catalog_states(transaction, ENGINE_INDEX_FIELDS_STORAGE);
                pin_mut!(index_fields);
                while let Some(entry) = index_fields.next().await {
                    let (_, row, deleted) = entry?;
                    if deleted {
                        continue;
                    }
                    let Some(idx_id) = row.values.first().and_then(Value::to_uuid) else {
                        continue;
                    };
                    if target_indices.contains(&idx_id)
                        && let Some(col_name) = row.values.get(2).and_then(Value::to_text)
                    {
                        required.insert(col_name);
                    }
                }
            }
        }
        indexed_cols.sort_by(|(left_index, left), (right_index, right)| {
            left_index
                .cmp(right_index)
                .then_with(|| left.id.cmp(&right.id))
        });
        let columns: Vec<Column> = indexed_cols.into_iter().map(|(_, col)| col).collect();
        Ok((columns, required))
    }

    async fn extract_tombstone_claims<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        document: &mut AutoCommit,
    ) -> EngineResult<TombstoneClaims> {
        let (catalog_columns, required) =
            self.required_tombstone_columns(transaction, table).await?;
        let active_columns = Self::document_columns_for(document, &catalog_columns)?;
        let column_names: Vec<String> = active_columns.iter().map(|c| c.id.clone()).collect();
        let schema_ids = {
            let mut ids = Self::document_schema_ids(document)?;
            ids.sort_unstable();
            ids.dedup();
            ids
        };
        let unedited_insert = Self::is_unedited_insert_document(document, &column_names);

        let mut seen_values: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        let mut mutated: BTreeSet<String> = BTreeSet::new();
        for change in document.get_changes(&[]) {
            for op in change.decode().operations {
                if op.obj != ObjectId::Root {
                    continue;
                }
                let Key::Map(key) = op.key else {
                    continue;
                };
                let name = key.as_str();
                if name == DOCUMENT_COLUMNS || name == DOCUMENT_SCHEMA {
                    continue;
                }
                match op.action {
                    OpType::Put(ScalarValue::Bytes(bytes)) => match seen_values.get(name) {
                        Some(existing) if existing.as_slice() != bytes.as_slice() => {
                            mutated.insert(name.to_owned());
                        }
                        None => {
                            seen_values.insert(name.to_owned(), bytes);
                        }
                        _ => {}
                    },
                    OpType::Delete => {
                        mutated.insert(name.to_owned());
                    }
                    _ => {}
                }
            }
        }

        let is_catalog = catalog_table_for_storage(table).is_some();
        let mut claims_cols = Vec::new();
        let root_keys: Vec<String> = document
            .keys(ROOT)
            .filter(|key| key != DOCUMENT_COLUMNS && key != DOCUMENT_SCHEMA)
            .collect();
        for key in root_keys {
            let entries = document.get_all(ROOT, &key).map_err(EngineError::custom)?;
            if entries.len() > 1 {
                mutated.insert(key.clone());
            }
            let Some((value, obj_id)) =
                entries.into_iter().max_by_key(|(_, obj_id)| match obj_id {
                    automerge::ObjId::Id(op, actor, _) => (*op, actor.to_bytes().to_vec()),
                    automerge::ObjId::Root => (0, Vec::new()),
                })
            else {
                continue;
            };
            let AutomergeValue::Scalar(scalar) = value else {
                continue;
            };
            let ScalarValue::Bytes(bytes) = scalar.as_ref() else {
                continue;
            };
            let Ok(decoded) = postcard::from_bytes::<Value>(bytes) else {
                continue;
            };
            let keep = is_catalog || required.contains(&key) || is_small_tombstone_value(&decoded);
            if !keep {
                continue;
            }
            let (lamport, actor) = match obj_id {
                automerge::ObjId::Id(op, actor, _) => (op, actor.to_bytes().to_vec()),
                automerge::ObjId::Root => (0, Vec::new()),
            };
            claims_cols.push((key, lamport, actor, decoded));
        }

        let mut claims = TombstoneClaims {
            schema_ids,
            columns: claims_cols,
            mutated_columns: mutated.into_iter().collect(),
            unedited_insert,
        };
        claims.canonicalize();
        Ok(claims)
    }

    async fn store_row<T>(
        &self,
        transaction: &mut T,
        table: &str,
        id: DocumentId,
        columns: &[Column],
        value: &Row,
    ) -> EngineResult<()>
    where
        T: WriteTransaction + MaybeSend,
    {
        let schema_id = if catalog_table_for_storage(table).is_none() {
            self.table_definition_id(transaction, table).await?
        } else {
            None
        };
        let loaded = Self::load_row_state(transaction, table, &id, false).await?;
        let metadata = loaded
            .summary
            .as_ref()
            .map_or_else(RowMetadata::default, |summary| summary.metadata.clone());
        let (mut document, previous_heads) = if let Some(existing) = loaded.doc {
            let changed_columns: Vec<_> = (0..columns.len()).collect();
            if Self::has_conflicts(&existing, columns, &changed_columns)? {
                return Err(EngineError::InvalidQuery(
                    "Logical row column is conflicted",
                ));
            }
            let previous_heads = existing.clone().get_heads();
            (existing.with_actor(self.next_actor()), previous_heads)
        } else {
            (self.encode_row(value, columns)?, Vec::new())
        };
        let is_new = loaded.chunk_count == 0;
        if !is_new {
            Self::update_document(&mut document, value, columns)?;
        }
        if Self::document_schema_ids(&document)?.is_empty()
            && let Some(schema_id) = schema_id
        {
            document
                .put(
                    ROOT,
                    DOCUMENT_SCHEMA,
                    ScalarValue::Bytes(schema_id.as_bytes().to_vec()),
                )
                .map_err(EngineError::custom)?;
        }
        self.write_document_and_summary(
            transaction,
            table,
            &id,
            &mut document,
            metadata,
            &previous_heads,
            &loaded.chunk_keys,
            loaded.chunk_count,
            loaded.chunk_bytes,
            None,
            false,
        )
        .await
    }

    /// Compacts a live row with more than one stored chunk into a single snapshot.
    ///
    /// # Errors
    ///
    /// Returns an error when loading or compacting the row fails.
    pub async fn compact_row<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: &Uuid,
    ) -> EngineResult<bool> {
        let id = Self::document_id(row);
        let loaded = Self::load_row_state(transaction, table, &id, true).await?;
        if loaded.summary.as_ref().is_some_and(|s| s.metadata.deleted) || loaded.chunk_count <= 1 {
            return Ok(false);
        }
        let Some(mut document) = loaded.doc else {
            return Ok(false);
        };
        let mut store =
            AutomergeChangeStore::new(BytesTableTransaction::non_logical(transaction, table));
        run_compaction(&mut store, &id, &mut document)
            .await
            .map_err(EngineError::custom)?;
        Ok(true)
    }

    async fn delete_row_with_loaded<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        id: &DocumentId,
        mut loaded: LoadedRow,
        extra_drop_event: Option<Uuid>,
    ) -> EngineResult<Option<Row>> {
        let mut metadata = loaded
            .summary
            .as_ref()
            .map_or_else(RowMetadata::default, |summary| summary.metadata.clone());
        let was_deleted = metadata.deleted;
        let old_row = if !was_deleted && let Some(document) = loaded.doc.as_ref() {
            let columns = self
                .document_columns(transaction, table, &Self::row_id(id)?, document)
                .await?;
            Some(Self::decode_row(document, &columns)?)
        } else {
            None
        };
        if let Some(document) = loaded.doc.as_mut() {
            let extracted = self
                .extract_tombstone_claims(transaction, table, document)
                .await?;
            metadata.tombstone = Some(match &metadata.tombstone {
                Some(existing) => existing.merge(&extracted),
                None => extracted,
            });
        }
        metadata.deleted = true;
        if let Some(event) = extra_drop_event {
            metadata.drop_events.push(event);
        }
        metadata.canonicalize();
        Self::prune_chunks(transaction, table, &loaded.chunk_keys).await?;
        let summary = RowSummary {
            heads: Vec::new(),
            metadata,
            delta_count: 0,
            delta_bytes: 0,
        };
        Self::write_summary(transaction, table, id, &summary).await?;
        Ok(old_row)
    }
}

impl RowCodec for AutomergeRowCodec {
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
        let id = Self::document_id(row);
        let loaded = Self::load_row_state(transaction, table, &id, true).await?;
        if loaded.summary.as_ref().is_some_and(|s| s.metadata.deleted) {
            return Ok(None);
        }
        let Some(document) = loaded.doc else {
            return Ok(None);
        };
        let columns = self
            .document_columns(transaction, table, row, &document)
            .await?;
        Self::decode_row(&document, &columns).map(Some)
    }

    async fn get_row_state<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: &Uuid,
    ) -> EngineResult<Option<(Row, bool)>> {
        let id = Self::document_id(row);
        let loaded = Self::load_row_state(transaction, table, &id, true).await?;
        let deleted = loaded.summary.as_ref().is_some_and(|s| s.metadata.deleted);
        if deleted {
            if let Some(tombstone) = loaded.summary.and_then(|s| s.metadata.tombstone) {
                let columns = self.columns(transaction, table, 0, None).await?;
                return Ok(Some((
                    Self::decode_row_from_tombstone(&tombstone, &columns),
                    true,
                )));
            }
            if !loaded.chunk_keys.is_empty() {
                let full = Self::load_row_state(transaction, table, &id, false).await?;
                if let Some(document) = full.doc {
                    let columns = self
                        .document_columns(transaction, table, row, &document)
                        .await?;
                    return Ok(Some((Self::decode_row(&document, &columns)?, true)));
                }
            }
            return Ok(None);
        }
        let Some(document) = loaded.doc else {
            return Ok(None);
        };
        let columns = self
            .document_columns(transaction, table, row, &document)
            .await?;
        Ok(Some((Self::decode_row(&document, &columns)?, false)))
    }

    fn scan_rows<'a, T: ReadTransaction>(
        &'a self,
        transaction: &'a T,
        table: &'a str,
        catalog: Option<RowCatalog<'a>>,
    ) -> impl Stream<Item = EngineResult<(Uuid, Row)>> + MaybeSend + 'a {
        stream! {
            let records = Self::scan_row_records(transaction, table, true);
            pin_mut!(records);
            let mut columns = None;

            while let Some(record) = records.next().await {
                let (id, summary, doc) = record?;
                if summary.as_ref().is_some_and(|s| s.metadata.deleted) {
                    continue;
                }
                let Some(document) = doc else {
                    continue;
                };
                let row = Self::row_id(&id)?;
                if columns.is_none() {
                    columns = Some(self.columns(transaction, table, 0, catalog).await?);
                }
                let columns = Self::document_columns_for(
                    &document,
                    columns.as_deref().expect("scan initialized current column layout"),
                )?;
                yield Self::decode_row(&document, &columns).map(|value| (row, value));
            }
        }
    }

    fn scan_row_states<'a, T: ReadTransaction>(
        &'a self,
        transaction: &'a T,
        table: &'a str,
    ) -> impl Stream<Item = EngineResult<(Uuid, Row, bool)>> + MaybeSend + 'a {
        stream! {
            if catalog_table_for_storage(table).is_some() {
                let states = self.catalog_states(transaction, table);
                pin_mut!(states);
                while let Some(state) = states.next().await {
                    yield state;
                }
            } else {
                let records = Self::scan_row_records(transaction, table, false);
                pin_mut!(records);
                let mut columns = None;
                while let Some(record) = records.next().await {
                    let (id, summary, doc) = record?;
                    let row = Self::row_id(&id)?;
                    let deleted = summary.as_ref().is_some_and(|s| s.metadata.deleted);
                    if columns.is_none() {
                        columns = Some(self.columns(transaction, table, 0, None).await?);
                    }
                    let active_columns = columns
                        .as_deref()
                        .expect("scan initialized current column layout");
                    if let Some(document) = doc {
                        let resolved = Self::document_columns_for(&document, active_columns)?;
                        yield Self::decode_row(&document, &resolved)
                            .map(|value| (row, value, deleted));
                    } else if deleted
                        && let Some(tombstone) = summary.and_then(|s| s.metadata.tombstone)
                    {
                        yield Ok((
                            row,
                            Self::decode_row_from_tombstone(&tombstone, active_columns),
                            true,
                        ));
                    }
                }
            }
        }
    }

    async fn encode_row<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: &Uuid,
        value: &Row,
        changed_columns: &[usize],
    ) -> EngineResult<Vec<u8>> {
        let id = Self::document_id(row);
        let mut document = Self::document(transaction, table, &id)
            .await?
            .unwrap_or_else(AutoCommit::new)
            .with_actor(self.next_actor());
        let columns = self
            .columns(transaction, table, value.values.len(), None)
            .await?;
        if Self::has_conflicts(&document, &columns, changed_columns)? {
            return Err(EngineError::InvalidQuery(
                "Logical row column is conflicted",
            ));
        }
        let previous_heads = document.get_heads();
        Self::update_document_columns(&mut document, value, &columns, changed_columns)?;
        Self::encode_incremental(columns.len(), &document.save_after(&previous_heads))
    }

    fn committed_changes(&self, value: &[u8]) -> EngineResult<Vec<Vec<u8>>> {
        let (_, incremental) = Self::decode_incremental(value)?;
        Ok(Self::native_changes(incremental)?
            .iter()
            .map(|change| change.raw_bytes().to_vec())
            .collect())
    }

    async fn conflicted_columns<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: &Uuid,
        table_rows: &[(Uuid, Row)],
        table_fields: &[Row],
    ) -> EngineResult<Vec<usize>> {
        let table_name = table;
        let id = Self::document_id(row);
        let Some(document) = Self::document(transaction, table, &id).await? else {
            return Ok(Vec::new());
        };
        let columns = self
            .columns(transaction, table_name, 0, Some((table_rows, table_fields)))
            .await?;
        let columns = Self::document_columns_for(&document, &columns)?;
        Self::conflicted_columns(&document, &columns)
    }

    async fn conflict_values<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: &Uuid,
    ) -> EngineResult<Vec<(usize, Vec<Value>)>> {
        let id = Self::document_id(row);
        let Some(document) = Self::document(transaction, table, &id).await? else {
            return Ok(Vec::new());
        };
        let mut has_conflicts = false;
        for key in document.keys(ROOT).filter(|key| key != DOCUMENT_COLUMNS) {
            if document
                .get_all(ROOT, &key)
                .map_err(EngineError::custom)?
                .len()
                >= 2
            {
                has_conflicts = true;
                break;
            }
        }
        if !has_conflicts {
            return Ok(Vec::new());
        }
        let columns = self
            .document_columns(transaction, table, row, &document)
            .await?;
        Self::document_conflict_values(&document, &columns)
    }

    async fn encode_resolution<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: &Uuid,
        value: &Row,
        changed_columns: &[usize],
    ) -> EngineResult<Vec<u8>> {
        let id = Self::document_id(row);
        let mut document = Self::document(transaction, table, &id)
            .await?
            .unwrap_or_else(AutoCommit::new)
            .with_actor(self.next_actor());
        let columns = self
            .columns(transaction, table, value.values.len(), None)
            .await?;
        let previous_heads = document.get_heads();
        Self::update_document_columns(&mut document, value, &columns, changed_columns)?;
        Self::encode_incremental(columns.len(), &document.save_after(&previous_heads))
    }

    #[allow(
        clippy::too_many_lines,
        reason = "single-load row mutation handles schema stamp, conflicts, and history limit atomically"
    )]
    async fn mutate_row<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: Uuid,
        value: &Row,
        changed_columns: &[usize],
        allow_conflicts: bool,
        max_history_bytes: Option<usize>,
    ) -> EngineResult<(Option<Row>, Option<Row>, Vec<u8>)> {
        let id = Self::document_id(&row);
        let loaded = Self::load_row_state(transaction, table, &id, true).await?;
        let metadata = loaded
            .summary
            .as_ref()
            .map_or_else(RowMetadata::default, |summary| summary.metadata.clone());
        if metadata.deleted {
            return Err(EngineError::InvalidQuery("Logical row is deleted"));
        }
        let columns = self
            .columns(transaction, table, value.values.len(), None)
            .await?;
        let old = match loaded.doc.as_ref() {
            Some(document) => {
                let old_columns = Self::document_columns_for(document, &columns)?;
                Some(Self::decode_row(document, &old_columns)?)
            }
            None => None,
        };
        let was_existing = loaded.doc.is_some();
        let mut document = loaded
            .doc
            .unwrap_or_else(AutoCommit::new)
            .with_actor(self.next_actor());
        if !allow_conflicts && Self::has_conflicts(&document, &columns, changed_columns)? {
            return Err(EngineError::InvalidQuery(
                "Logical row column is conflicted",
            ));
        }
        let previous_heads = document.get_heads();
        Self::update_document_columns(&mut document, value, &columns, changed_columns)?;
        if catalog_table_for_storage(table).is_none()
            && Self::document_schema_ids(&document)?.is_empty()
            && let Some(schema_id) = self.table_definition_id(transaction, table).await?
        {
            document
                .put(
                    ROOT,
                    DOCUMENT_SCHEMA,
                    ScalarValue::Bytes(schema_id.as_bytes().to_vec()),
                )
                .map_err(EngineError::custom)?;
        }
        let encoded_delta = document.save_after(&previous_heads);
        let encoded = Self::encode_incremental(columns.len(), &encoded_delta)?;
        if self
            .document_is_stale(transaction, table, &document)
            .await?
        {
            let stale_loaded = LoadedRow {
                summary: loaded.summary,
                doc: Some(document),
                chunk_keys: loaded.chunk_keys,
                chunk_count: loaded.chunk_count,
                chunk_bytes: loaded.chunk_bytes,
            };
            self.delete_row_with_loaded(transaction, table, &id, stale_loaded, None)
                .await?;
            return Ok((old, None, encoded));
        }
        let new_row = Self::decode_row(&document, &columns)?;
        if was_existing && document.get_heads() == previous_heads {
            return Ok((old, Some(new_row), encoded));
        }
        let mut pre_saved_snapshot = None;
        let mut force_compact = false;
        if let Some(limit) = max_history_bytes {
            if loaded.chunk_count == 0 {
                let snapshot = document.save();
                if snapshot.len() > limit {
                    return Err(EngineError::LimitExceeded);
                }
                pre_saved_snapshot = Some(snapshot);
            } else {
                let projected = loaded
                    .chunk_bytes
                    .saturating_add(encoded_delta.len() as u64);
                if projected > limit as u64 || encoded_delta.len() > limit {
                    let compacted = document.save();
                    if compacted.len() > limit {
                        return Err(EngineError::LimitExceeded);
                    }
                    force_compact = true;
                }
            }
        }
        self.write_document_and_summary(
            transaction,
            table,
            &id,
            &mut document,
            metadata,
            &previous_heads,
            &loaded.chunk_keys,
            loaded.chunk_count,
            loaded.chunk_bytes,
            pre_saved_snapshot,
            force_compact,
        )
        .await?;
        Ok((old, Some(new_row), encoded))
    }

    async fn merge_row<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: Uuid,
        value: &[u8],
    ) -> EngineResult<(Option<Row>, Option<Row>)> {
        let id = Self::document_id(&row);
        let loaded = Self::load_row_state(transaction, table, &id, true).await?;
        let metadata = loaded
            .summary
            .as_ref()
            .map_or_else(RowMetadata::default, |summary| summary.metadata.clone());
        if metadata.deleted {
            return Ok((None, None));
        }
        let (column_count, incremental) = Self::decode_incremental(value)?;
        let columns = self.columns(transaction, table, column_count, None).await?;
        let old = match loaded.doc.as_ref() {
            Some(document) => {
                let old_columns = Self::document_columns_for(document, &columns)?;
                Some(Self::decode_row(document, &old_columns)?)
            }
            None => None,
        };
        let was_existing = loaded.doc.is_some();
        let previous_heads = loaded
            .doc
            .as_ref()
            .map_or_else(Vec::new, |document| document.clone().get_heads());
        let mut document = loaded
            .doc
            .unwrap_or_else(AutoCommit::new)
            .with_actor(self.next_actor());
        document
            .load_incremental(incremental)
            .map_err(EngineError::custom)?;
        if catalog_table_for_storage(table).is_none()
            && Self::document_schema_ids(&document)?.is_empty()
            && let Some(schema_id) = self.table_definition_id(transaction, table).await?
        {
            document
                .put(
                    ROOT,
                    DOCUMENT_SCHEMA,
                    ScalarValue::Bytes(schema_id.as_bytes().to_vec()),
                )
                .map_err(EngineError::custom)?;
        }
        if self
            .document_is_stale(transaction, table, &document)
            .await?
        {
            let stale_loaded = LoadedRow {
                summary: loaded.summary,
                doc: Some(document),
                chunk_keys: loaded.chunk_keys,
                chunk_count: loaded.chunk_count,
                chunk_bytes: loaded.chunk_bytes,
            };
            self.delete_row_with_loaded(transaction, table, &id, stale_loaded, None)
                .await?;
            return Ok((old, None));
        }
        let decoded = Self::decode_row(&document, &columns)?;
        if was_existing && document.get_heads() == previous_heads {
            return Ok((old, Some(decoded)));
        }
        self.write_document_and_summary(
            transaction,
            table,
            &id,
            &mut document,
            metadata,
            &previous_heads,
            &loaded.chunk_keys,
            loaded.chunk_count,
            loaded.chunk_bytes,
            None,
            false,
        )
        .await?;
        Ok((old, Some(decoded)))
    }

    async fn delete_row<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: &Uuid,
    ) -> EngineResult<(Option<Row>, Option<Row>)> {
        let id = Self::document_id(row);
        let loaded = Self::load_row_state(transaction, table, &id, true).await?;
        self.delete_row_with_loaded(transaction, table, &id, loaded, None)
            .await
            .map(|old| (old, None))
    }

    async fn row_is_deleted<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: &Uuid,
    ) -> EngineResult<bool> {
        Self::metadata_deleted(transaction, table, row).await
    }

    async fn row_has_dropped_definition<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: &Uuid,
    ) -> EngineResult<bool> {
        let loaded =
            Self::load_row_state(transaction, table, &Self::document_id(row), false).await?;
        let schema_ids = match loaded.doc.as_ref() {
            Some(document) => Self::document_schema_ids(document)?,
            None => loaded
                .summary
                .as_ref()
                .and_then(|s| s.metadata.tombstone.as_ref())
                .map_or_default(|t| t.schema_ids.clone()),
        };
        for schema_id in schema_ids {
            if !Self::row_metadata(transaction, engine::ENGINE_TABLES_STORAGE, &schema_id)
                .await?
                .drop_events
                .is_empty()
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn table_definition_was_dropped<T: ReadTransaction>(
        &self,
        transaction: &T,
        row: &Uuid,
    ) -> EngineResult<bool> {
        Ok(
            !Self::row_metadata(transaction, engine::ENGINE_TABLES_STORAGE, row)
                .await?
                .drop_events
                .is_empty(),
        )
    }

    async fn drop_table_definition<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        row: &Uuid,
        event: Uuid,
    ) -> EngineResult<()> {
        let id = Self::document_id(row);
        let loaded =
            Self::load_row_state(transaction, engine::ENGINE_TABLES_STORAGE, &id, true).await?;
        self.delete_row_with_loaded(
            transaction,
            engine::ENGINE_TABLES_STORAGE,
            &id,
            loaded,
            Some(event),
        )
        .await?;
        Ok(())
    }

    async fn table_drop_events<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
    ) -> EngineResult<Vec<Uuid>> {
        let rows = self.catalog_states(transaction, engine::ENGINE_TABLES_STORAGE);
        pin_mut!(rows);
        let mut events = Vec::new();
        while let Some(entry) = rows.next().await {
            let (id, value, _) = entry?;
            if value.values.first().and_then(Value::as_text) == Some(table) {
                events.extend(
                    Self::row_metadata(transaction, engine::ENGINE_TABLES_STORAGE, &id)
                        .await?
                        .drop_events,
                );
            }
        }
        events.sort_unstable();
        events.dedup();
        Ok(events)
    }

    async fn set_observed_table_drops<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        row: &Uuid,
        mut events: Vec<Uuid>,
    ) -> EngineResult<()> {
        events.sort_unstable();
        events.dedup();
        let id = Self::document_id(row);
        let loaded =
            Self::load_row_state(transaction, engine::ENGINE_TABLES_STORAGE, &id, true).await?;
        if loaded
            .summary
            .as_ref()
            .is_some_and(|s| s.metadata.observed_drops == events)
        {
            return Ok(());
        }
        let mut summary = if let Some(existing) = loaded.summary {
            existing
        } else {
            let mut heads: Vec<[u8; 32]> = loaded
                .doc
                .map_or_default(|mut doc| doc.get_heads().into_iter().map(|h| h.0).collect());
            heads.sort_unstable();
            heads.dedup();
            RowSummary {
                heads,
                metadata: RowMetadata::default(),
                delta_count: loaded.chunk_count,
                delta_bytes: loaded.chunk_bytes,
            }
        };
        summary.metadata.observed_drops = events;
        summary.metadata.canonicalize();
        Self::write_summary(transaction, engine::ENGINE_TABLES_STORAGE, &id, &summary).await
    }

    async fn observed_table_drops<T: ReadTransaction>(
        &self,
        transaction: &T,
        row: &Uuid,
    ) -> EngineResult<Vec<Uuid>> {
        Ok(
            Self::row_metadata(transaction, engine::ENGINE_TABLES_STORAGE, row)
                .await?
                .observed_drops,
        )
    }

    async fn put_row<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: Uuid,
        value: Row,
    ) -> EngineResult<()> {
        if Self::metadata_deleted(transaction, table, &row).await? {
            return Err(EngineError::InvalidQuery("Logical row is deleted"));
        }
        let columns = self
            .columns(transaction, table, value.values.len(), None)
            .await?;
        let id = Self::document_id(&row);
        self.store_row(transaction, table, id, &columns, &value)
            .await
    }

    async fn remove_row<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: &Uuid,
    ) -> EngineResult<Option<Row>> {
        self.delete_row(transaction, table, row)
            .await
            .map(|(old, _)| old)
    }
}

impl RowReconciler for AutomergeRowCodec {
    async fn observe_table_state<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
    ) -> EngineResult<TableStateView> {
        let columns = self.columns(transaction, table, 0, None).await?;
        if columns.is_empty() {
            return Err(EngineError::Unsupported(
                "Candidate rows require a transaction catalog layout",
            ));
        }
        let records = Self::scan_row_records(transaction, table, false);
        pin_mut!(records);
        let mut rows = Vec::new();
        while let Some(record) = records.next().await {
            let (id, summary, doc) = record?;
            let id = Self::row_id(&id)?;
            let deleted = summary.as_ref().is_some_and(|s| s.metadata.deleted);
            if let Some(document) = doc {
                let row = Self::decode_row(&document, &columns)?;
                let conflicts = Self::document_conflict_values(&document, &columns)?
                    .into_iter()
                    .map(|(index, values)| (columns[index].id.clone(), values))
                    .collect();
                rows.push(RowStateView {
                    id,
                    row,
                    deleted,
                    conflicts,
                });
            } else if deleted && let Some(tombstone) = summary.and_then(|s| s.metadata.tombstone) {
                let row = Self::decode_row_from_tombstone(&tombstone, &columns);
                rows.push(RowStateView {
                    id,
                    row,
                    deleted: true,
                    conflicts: Vec::new(),
                });
            }
        }
        Ok(TableStateView {
            name: table.into(),
            columns: columns.into_iter().map(|column| column.id).collect(),
            rows,
        })
    }

    #[allow(
        clippy::too_many_lines,
        reason = "history validation and materialization share one read pass"
    )]
    async fn inspect_history<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
        payloads: &[&[u8]],
        metadata: &[u8],
        columns: &[(String, ValueType, Value, bool)],
    ) -> EngineResult<InspectedHistory> {
        let parsed_metadata = if metadata.is_empty() {
            RowMetadata::default()
        } else {
            let parsed = RowMetadata::from_canonical_bytes(metadata)?;
            if parsed.version != 1
                || !parsed.drop_events.is_empty()
                || !parsed.observed_drops.is_empty()
            {
                return Err(EngineError::Unsupported(
                    "Scoped sessions require immutable catalog history",
                ));
            }
            parsed
        };
        let catalog = catalog_table_for_storage(table).is_some();
        if payloads.iter().all(|payload| payload.is_empty()) {
            if !parsed_metadata.deleted {
                return Err(EngineError::custom(
                    "Scoped payload has no inspectable history",
                ));
            }
            let Some(claims) = parsed_metadata.tombstone.as_ref() else {
                return Err(EngineError::custom(
                    "Deleted scoped row has no tombstone claims",
                ));
            };
            let single_uuid_pk = columns.iter().filter(|column| column.3).count() == 1;
            let mut values = Vec::with_capacity(columns.len());
            let mut observations = Vec::new();
            for (name, expected, default, immutable) in columns {
                if *immutable && claims.mutated_columns.iter().any(|col| col == name) {
                    return Err(EngineError::custom(
                        "Historical scoped primary key is not immutable or differs from row identity",
                    ));
                }
                let value = claims
                    .value_for(name)
                    .cloned()
                    .unwrap_or_else(|| default.clone());
                if *immutable
                    && (value == Value::Null
                        || (single_uuid_pk
                            && *expected == ValueType::Uuid
                            && value != Value::Uuid(row)))
                {
                    return Err(EngineError::custom(
                        "Historical scoped primary key is not immutable or differs from row identity",
                    ));
                }
                if value != Value::Null
                    && *expected != ValueType::Null
                    && value.r#type() != *expected
                {
                    return Err(EngineError::custom("Invalid historical scoped value type"));
                }
                if catalog && claims.mutated_columns.iter().any(|col| col == name) {
                    return Err(EngineError::custom(
                        "Scoped catalog history is not immutable",
                    ));
                }
                observations.push((name.clone(), value.clone()));
                values.push(value);
            }
            let mut schema_ids = claims.schema_ids.clone();
            schema_ids.sort_unstable();
            schema_ids.dedup();
            return Ok((Row::new(values), schema_ids, observations));
        }
        let mut document = Self::document(transaction, table, &Self::document_id(&row))
            .await?
            .unwrap_or_else(AutoCommit::new);
        if !document.get_missing_deps(&[]).is_empty() {
            return Err(EngineError::Unsupported(
                "Existing scoped history contains uninspectable queued changes",
            ));
        }
        // A change that stays queued is not part of the document, so it is inspected by itself.
        let mut queued = Vec::new();
        for payload in payloads {
            let incoming_change = Change::from_bytes(payload.to_vec()).ok();
            if incoming_change.is_none() {
                let incoming = AutoCommit::load(payload).map_err(EngineError::custom)?;
                if !incoming.get_missing_deps(&[]).is_empty() {
                    return Err(EngineError::Unsupported(
                        "Scoped history contains uninspectable queued changes",
                    ));
                }
            }
            document
                .load_incremental(payload)
                .map_err(EngineError::custom)?;
            queued.extend(incoming_change);
        }
        let mut changes = document.get_changes(&[]);
        changes.append(&mut queued);
        if changes.is_empty() {
            return Err(EngineError::custom(
                "Scoped payload has no inspectable history",
            ));
        }
        let layout = columns
            .iter()
            .map(|(id, _, default, _)| Column {
                id: id.clone(),
                default: default.clone(),
            })
            .collect::<Vec<_>>();
        let value = Self::decode_row(&document, &layout)?;
        let mut schema_ids = Vec::new();
        let mut observations = Vec::new();
        for change in changes {
            if !change.extra_bytes().is_empty() || change.message().is_some() {
                return Err(EngineError::custom("Unsupported scoped change metadata"));
            }
            for op in change.decode().operations {
                let Key::Map(key) = op.key else {
                    return Err(EngineError::custom(
                        "Scoped history contains a sequence property",
                    ));
                };
                if op.obj != ObjectId::Root || op.insert {
                    return Err(EngineError::custom(
                        "Scoped history contains a nested property",
                    ));
                }
                let name = key.as_str();
                let column = columns.iter().position(|(id, _, _, _)| id == name);
                if column.is_none()
                    && name != DOCUMENT_COLUMNS
                    && (name != DOCUMENT_SCHEMA || catalog)
                {
                    return Err(EngineError::custom("Unknown historical scoped column"));
                }
                match op.action {
                    OpType::Put(ScalarValue::Bytes(bytes)) => {
                        if name == DOCUMENT_COLUMNS {
                            let stored: Vec<(String, Value)> = Self::scoped_decode(&bytes)?;
                            // A change written before ADD COLUMN stores a shorter layout.
                            if stored.len() > columns.len()
                                || stored.iter().enumerate().any(|(i, (id, default))| {
                                    stored[..i].iter().any(|(previous, _)| previous == id)
                                        || !columns.iter().any(|(allowed, _, expected, _)| {
                                            allowed == id && expected == default
                                        })
                                })
                            {
                                return Err(EngineError::custom(
                                    "Historical scoped layout differs from local schema",
                                ));
                            }
                            observations.extend(stored);
                        } else if name == DOCUMENT_SCHEMA {
                            schema_ids.push(Uuid::from_slice(&bytes).map_err(EngineError::custom)?);
                        } else {
                            let index = column.expect("known column checked before decoding");
                            let decoded: Value = Self::scoped_decode(&bytes)?;
                            if columns[index].3
                                && (decoded == Value::Null
                                    || decoded != value.values[index]
                                    || (columns.iter().filter(|column| column.3).count() == 1
                                        && columns[index].1 == ValueType::Uuid
                                        && decoded != Value::Uuid(row)))
                            {
                                return Err(EngineError::custom(
                                    "Historical scoped primary key is not immutable or differs from row identity",
                                ));
                            }
                            let expected = columns[index].1;
                            if decoded != Value::Null
                                && expected != ValueType::Null
                                && decoded.r#type() != expected
                            {
                                return Err(EngineError::custom(
                                    "Invalid historical scoped value type",
                                ));
                            }
                            observations.push((name.to_string(), decoded.clone()));
                            if catalog && value.values[index] != decoded {
                                return Err(EngineError::custom(
                                    "Scoped catalog history is not immutable",
                                ));
                            }
                        }
                    }
                    OpType::Delete
                        if !catalog && (column.is_some() || name == DOCUMENT_COLUMNS) => {}
                    _ => {
                        return Err(EngineError::custom(format!(
                            "Malformed historical scoped property {table}.{name}"
                        )));
                    }
                }
            }
        }
        if catalog && !Self::conflicted_columns(&document, &layout)?.is_empty() {
            return Err(EngineError::custom("Conflicted scoped catalog"));
        }
        schema_ids.sort_unstable();
        schema_ids.dedup();
        Ok((value, schema_ids, observations))
    }

    #[allow(
        clippy::too_many_lines,
        reason = "summary scan falls back cleanly when legacy rows lack persisted summaries"
    )]
    async fn row_sync_summaries<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        after: Option<Uuid>,
        limit: Option<usize>,
    ) -> EngineResult<Vec<RowSyncSummary>> {
        if limit == Some(0) {
            return Ok(Vec::new());
        }
        let start = after.map_or(Bound::Unbounded, |id| {
            Bound::Excluded(DocumentChangeKey::max_for_id(Self::document_id(&id)).encode_ordered())
        });
        let entries = transaction.scan_bytes_range(table, (start, Bound::Unbounded));
        pin_mut!(entries);
        let mut summaries = Vec::new();
        let mut current_id: Option<DocumentId> = None;
        let mut current_has_summary = false;
        let mut current_bytes = 0u64;
        let mut current_doc: Option<AutoCommit> = None;

        while let Some(entry) = entries.next().await {
            let (raw_key, data) = entry?;
            let key = DocumentChangeKey::decode_ordered(&raw_key).map_err(EngineError::custom)?;
            if current_id.as_ref().is_some_and(|id| id != key.id()) {
                let id = current_id.take().expect("current id present");
                if !current_has_summary && let Some(mut doc) = current_doc.take() {
                    let mut heads: Vec<[u8; 32]> =
                        doc.get_heads().into_iter().map(|h| h.0).collect();
                    heads.sort_unstable();
                    heads.dedup();
                    let metadata_digest = DocumentDigest::from_metadata(&[]);
                    let digest = DocumentDigest::from_heads_and_metadata(&heads, &[]);
                    summaries.push(RowSyncSummary {
                        row: Self::row_id(&id)?,
                        digest,
                        heads,
                        metadata_digest,
                        deleted: false,
                        retained_bytes: current_bytes,
                    });
                }
                if limit.is_some_and(|max| summaries.len() >= max) {
                    return Ok(summaries);
                }
                current_has_summary = false;
                current_bytes = 0;
                current_doc = None;
            }
            if current_id.is_none() {
                current_id = Some(key.id().clone());
            }
            if key.r#type().is_summary() {
                let summary = RowSummary::from_bytes(&data)?;
                let metadata_bytes = summary.metadata.to_canonical_bytes()?;
                let metadata_digest = DocumentDigest::from_metadata(&metadata_bytes);
                let digest =
                    DocumentDigest::from_heads_and_metadata(&summary.heads, &metadata_bytes);
                summaries.push(RowSyncSummary {
                    row: Self::row_id(key.id())?,
                    digest,
                    heads: summary.heads,
                    metadata_digest,
                    deleted: summary.metadata.deleted,
                    retained_bytes: if summary.metadata.deleted {
                        metadata_bytes.len() as u64
                    } else {
                        summary
                            .delta_bytes
                            .saturating_add(metadata_bytes.len() as u64)
                    },
                });
                current_has_summary = true;
                if limit.is_some_and(|max| summaries.len() >= max) {
                    return Ok(summaries);
                }
                continue;
            }
            if current_has_summary {
                continue;
            }
            current_bytes = current_bytes.saturating_add(data.len() as u64);
            if let Some(doc) = current_doc.as_mut() {
                doc.load_incremental(&data).map_err(EngineError::custom)?;
            } else if key.r#type().is_snapshot() {
                current_doc = Some(AutoCommit::load(&data).map_err(EngineError::custom)?);
            } else {
                return Err(EngineError::custom(format!(
                    "Expected snapshot for document {:x?}, but found incremental",
                    key.id()
                )));
            }
        }
        if let Some(id) = current_id
            && !current_has_summary
            && let Some(mut doc) = current_doc
        {
            let mut heads: Vec<[u8; 32]> = doc.get_heads().into_iter().map(|h| h.0).collect();
            heads.sort_unstable();
            heads.dedup();
            let metadata_digest = DocumentDigest::from_metadata(&[]);
            let digest = DocumentDigest::from_heads_and_metadata(&heads, &[]);
            summaries.push(RowSyncSummary {
                row: Self::row_id(&id)?,
                digest,
                heads,
                metadata_digest,
                deleted: false,
                retained_bytes: current_bytes,
            });
        }
        Ok(summaries)
    }

    async fn row_sync_summary<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
    ) -> EngineResult<Option<RowSyncSummary>> {
        let id = Self::document_id(&row);
        if let Some(summary) = Self::read_summary(transaction, table, &id).await? {
            let metadata_bytes = summary.metadata.to_canonical_bytes()?;
            let metadata_digest = DocumentDigest::from_metadata(&metadata_bytes);
            let digest = DocumentDigest::from_heads_and_metadata(&summary.heads, &metadata_bytes);
            return Ok(Some(RowSyncSummary {
                row,
                digest,
                heads: summary.heads,
                metadata_digest,
                deleted: summary.metadata.deleted,
                retained_bytes: if summary.metadata.deleted {
                    metadata_bytes.len() as u64
                } else {
                    summary
                        .delta_bytes
                        .saturating_add(metadata_bytes.len() as u64)
                },
            }));
        }
        let loaded = Self::load_row_state(transaction, table, &id, true).await?;
        let Some(mut doc) = loaded.doc else {
            return Ok(None);
        };
        let mut heads: Vec<[u8; 32]> = doc.get_heads().into_iter().map(|h| h.0).collect();
        heads.sort_unstable();
        heads.dedup();
        let metadata_digest = DocumentDigest::from_metadata(&[]);
        let digest = DocumentDigest::from_heads_and_metadata(&heads, &[]);
        Ok(Some(RowSyncSummary {
            row,
            digest,
            heads,
            metadata_digest,
            deleted: false,
            retained_bytes: loaded.chunk_bytes,
        }))
    }

    async fn export_delta_after<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
        known_heads: &[[u8; 32]],
        max_bytes: usize,
    ) -> EngineResult<ExportedDelta> {
        if known_heads.is_empty() {
            return Ok(ExportedDelta::UseSnapshot);
        }
        let Some(mut document) =
            Self::document(transaction, table, &Self::document_id(&row)).await?
        else {
            return Ok(ExportedDelta::UseSnapshot);
        };
        let mut known = Vec::with_capacity(known_heads.len());
        for head in known_heads {
            let hash = automerge::ChangeHash(*head);
            if document.get_change_by_hash(&hash).is_none() {
                return Ok(ExportedDelta::Diverged);
            }
            known.push(hash);
        }
        let changes = document.get_changes(&known);
        let mut used = 0usize;
        let mut out = Vec::with_capacity(changes.len());
        for change in changes {
            let raw = change.raw_bytes();
            used = used.saturating_add(raw.len());
            if used > max_bytes {
                return Err(EngineError::custom("Change payload exceeds byte budget"));
            }
            out.push((DocumentChangeId(change.hash().0.to_vec()), raw.to_vec()));
        }
        Ok(ExportedDelta::Changes(out))
    }

    async fn head_ancestors<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
        max_hashes: usize,
    ) -> EngineResult<Vec<[u8; 32]>> {
        if max_hashes == 0 {
            return Ok(Vec::new());
        }
        let Some(mut document) =
            Self::document(transaction, table, &Self::document_id(&row)).await?
        else {
            return Ok(Vec::new());
        };
        let mut heads: Vec<automerge::ChangeHash> = document.get_heads();
        heads.sort_unstable();
        heads.dedup();
        let mut visited: BTreeSet<[u8; 32]> = BTreeSet::new();
        let mut queue: VecDeque<(automerge::ChangeHash, usize)> = VecDeque::new();
        for head in heads {
            if visited.insert(head.0) {
                queue.push_back((head, 0));
            }
        }
        let mut sampled: Vec<[u8; 32]> = Vec::new();
        let mut sampled_set: BTreeSet<[u8; 32]> = BTreeSet::new();
        while let Some((hash, depth)) = queue.pop_front() {
            let Some(change) = document.get_change_by_hash(&hash) else {
                continue;
            };
            let deps = change.deps().to_vec();
            let is_sample = depth <= 8
                || depth.is_power_of_two()
                || (depth.is_multiple_of(3) && (depth / 3).is_power_of_two())
                || deps.is_empty();
            if is_sample && sampled_set.insert(hash.0) {
                sampled.push(hash.0);
                if sampled.len() >= max_hashes {
                    break;
                }
            }
            let mut sorted_deps = deps;
            sorted_deps.sort_unstable();
            for dep in sorted_deps {
                if visited.insert(dep.0) {
                    queue.push_back((dep, depth + 1));
                }
            }
        }
        Ok(sampled)
    }

    async fn export_delta_from_ancestors<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
        remote_ancestors: &[[u8; 32]],
        max_bytes: usize,
    ) -> EngineResult<ExportedDelta> {
        let Some(mut document) =
            Self::document(transaction, table, &Self::document_id(&row)).await?
        else {
            return Ok(ExportedDelta::UseSnapshot);
        };
        let mut common = Vec::new();
        for raw in remote_ancestors {
            let hash = automerge::ChangeHash(*raw);
            if document.get_change_by_hash(&hash).is_some() {
                common.push(hash);
            }
        }
        if common.is_empty() {
            return Ok(ExportedDelta::UseSnapshot);
        }
        common.sort_unstable();
        common.dedup();
        let changes = document.get_changes(&common);
        let mut used = 0usize;
        let mut out = Vec::with_capacity(changes.len());
        for change in changes {
            let raw = change.raw_bytes();
            used = used.saturating_add(raw.len());
            if used > max_bytes {
                return Err(EngineError::custom("Change payload exceeds byte budget"));
            }
            out.push((DocumentChangeId(change.hash().0.to_vec()), raw.to_vec()));
        }
        Ok(ExportedDelta::Changes(out))
    }

    async fn row_digests<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
    ) -> EngineResult<Vec<(Uuid, DocumentDigest)>> {
        let entries = transaction.scan_bytes(table);
        pin_mut!(entries);
        let mut digests = Vec::new();
        let mut current_id: Option<DocumentId> = None;
        let mut current_has_summary = false;
        let mut current_doc: Option<AutoCommit> = None;

        while let Some(entry) = entries.next().await {
            let (raw_key, data) = entry?;
            let key = DocumentChangeKey::decode_ordered(&raw_key).map_err(EngineError::custom)?;
            if current_id.as_ref().is_some_and(|id| id != key.id()) {
                let id = current_id.take().expect("current id present");
                if !current_has_summary && let Some(mut doc) = current_doc.take() {
                    let heads: Vec<[u8; 32]> = doc.get_heads().into_iter().map(|h| h.0).collect();
                    digests.push((
                        Self::row_id(&id)?,
                        DocumentDigest::from_heads_and_metadata(&heads, &[]),
                    ));
                }
                current_has_summary = false;
                current_doc = None;
            }
            if current_id.is_none() {
                current_id = Some(key.id().clone());
            }
            if key.r#type().is_summary() {
                let summary = RowSummary::from_bytes(&data)?;
                let id_bytes = key.id();
                digests.push((Self::row_id(id_bytes)?, summary.digest()?));
                current_has_summary = true;
                continue;
            }
            if current_has_summary {
                continue;
            }
            if let Some(doc) = current_doc.as_mut() {
                doc.load_incremental(&data).map_err(EngineError::custom)?;
            } else if key.r#type().is_snapshot() {
                current_doc = Some(AutoCommit::load(&data).map_err(EngineError::custom)?);
            } else {
                return Err(EngineError::custom(format!(
                    "Expected snapshot for document {:x?}, but found incremental",
                    key.id()
                )));
            }
        }
        if let Some(id) = current_id
            && !current_has_summary
            && let Some(mut doc) = current_doc
        {
            let heads: Vec<[u8; 32]> = doc.get_heads().into_iter().map(|h| h.0).collect();
            digests.push((
                Self::row_id(&id)?,
                DocumentDigest::from_heads_and_metadata(&heads, &[]),
            ));
        }
        Ok(digests)
    }

    fn row_ids<'a, T: ReadTransaction>(
        &'a self,
        transaction: &'a T,
        table: &'a str,
    ) -> impl Stream<Item = EngineResult<Uuid>> + MaybeSend + 'a {
        stream! {
            let changes = AutomergeChangeStore::new(BytesTable::new(transaction, table));
            let entries = changes.range(..);
            pin_mut!(entries);
            let mut previous = None;
            while let Some(entry) = entries.next().await {
                let (key, _) = entry.map_err(EngineError::custom)?;
                if previous.as_ref() == Some(key.id()) {
                    continue;
                }
                let row = Self::row_id(key.id())?;
                previous = Some(key.id().clone());
                yield Ok(row);
            }
        }
    }

    async fn export_state<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
        max_bytes: usize,
    ) -> EngineResult<Option<Vec<u8>>> {
        let id = Self::document_id(&row);
        let Some(mut document) = Self::document(transaction, table, &id).await? else {
            return Ok(None);
        };
        let state = document.save();
        if state.len() > max_bytes {
            return Err(EngineError::custom(format!(
                "sync state payload of {} bytes exceeds the {max_bytes}-byte budget",
                state.len()
            )));
        }
        Ok(Some(state))
    }

    fn manifest_digest(&self, state: &[u8], metadata: &[u8]) -> EngineResult<DocumentDigest> {
        let heads = if state.is_empty() {
            Vec::new()
        } else {
            let mut document = AutoCommit::load(state).map_err(EngineError::custom)?;
            document.get_heads().into_iter().map(|h| h.0).collect()
        };
        let canonical = RowMetadata::from_canonical_bytes(metadata)?.to_canonical_bytes()?;
        Ok(DocumentDigest::from_heads_and_metadata(&heads, &canonical))
    }

    async fn merge_state<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: Uuid,
        state: &[u8],
    ) -> EngineResult<(Option<Row>, Option<Row>)> {
        let mut incoming = AutoCommit::load(state).map_err(EngineError::custom)?;
        if !incoming.get_missing_deps(&[]).is_empty() {
            return Err(EngineError::SyncDependencyUnavailable);
        }
        let id = Self::document_id(&row);
        let loaded = Self::load_row_state(transaction, table, &id, true).await?;
        let mut metadata = loaded
            .summary
            .as_ref()
            .map_or_else(RowMetadata::default, |summary| summary.metadata.clone());
        if metadata.deleted {
            let incoming_claims = self
                .extract_tombstone_claims(transaction, table, &mut incoming)
                .await?;
            metadata.tombstone = Some(match &metadata.tombstone {
                Some(existing) => existing.merge(&incoming_claims),
                None => incoming_claims,
            });
            metadata.canonicalize();
            Self::prune_chunks(transaction, table, &loaded.chunk_keys).await?;
            let summary = RowSummary {
                heads: Vec::new(),
                metadata,
                delta_count: 0,
                delta_bytes: 0,
            };
            Self::write_summary(transaction, table, &id, &summary).await?;
            return Ok((None, None));
        }
        let columns = self.columns(transaction, table, 0, None).await?;
        let old = match loaded.doc.as_ref() {
            Some(existing) => {
                let old_columns = Self::document_columns_for(existing, &columns)?;
                Some(Self::decode_row(existing, &old_columns)?)
            }
            None => None,
        };
        let (mut document, previous_heads) = if let Some(mut existing) = loaded.doc {
            let heads = existing.get_heads();
            let previous = Some(hash_heads(heads.iter().copied()));
            if existing.get_missing_deps(&[]).is_empty()
                && heads
                    .iter()
                    .all(|head| incoming.get_change_by_hash(head).is_some())
            {
                (incoming, previous)
            } else {
                existing.merge(&mut incoming).map_err(EngineError::custom)?;
                (existing, previous)
            }
        } else {
            (incoming, None)
        };
        let stale_definition = self
            .document_is_stale(transaction, table, &document)
            .await?;
        if stale_definition {
            let stale_loaded = LoadedRow {
                summary: loaded.summary,
                doc: Some(document),
                chunk_keys: loaded.chunk_keys,
                chunk_count: loaded.chunk_count,
                chunk_bytes: loaded.chunk_bytes,
            };
            self.delete_row_with_loaded(transaction, table, &id, stale_loaded, None)
                .await?;
            return Ok((old, None));
        }
        let new_columns = Self::document_columns_for(&document, &columns)?;
        let value = Self::decode_row(&document, &new_columns)?;
        let heads_hash = hash_heads(document.get_heads());
        if previous_heads == Some(heads_hash) && loaded.summary.is_some() {
            return Ok((old, Some(value)));
        }
        let mut store =
            AutomergeChangeStore::new(BytesTableTransaction::non_logical(transaction, table));
        let saved_bytes = run_compaction(&mut store, &id, &mut document)
            .await
            .map_err(EngineError::custom)?;
        let mut heads: Vec<[u8; 32]> = document.get_heads().into_iter().map(|h| h.0).collect();
        heads.sort_unstable();
        heads.dedup();
        let summary = RowSummary {
            heads,
            metadata,
            delta_count: 1,
            delta_bytes: saved_bytes as u64,
        };
        Self::write_summary(transaction, table, &id, &summary).await?;
        Ok((old, Some(value)))
    }

    async fn export_metadata<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
    ) -> EngineResult<Vec<u8>> {
        let id = Self::document_id(&row);
        let Some(summary) = Self::read_summary(transaction, table, &id).await? else {
            return Ok(Vec::new());
        };
        summary.metadata.to_canonical_bytes()
    }

    async fn merge_metadata<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: Uuid,
        metadata: &[u8],
    ) -> EngineResult<()> {
        let incoming = RowMetadata::from_canonical_bytes(metadata)?;
        let id = Self::document_id(&row);
        let mut loaded = Self::load_row_state(transaction, table, &id, true).await?;
        let existing = loaded
            .summary
            .as_ref()
            .map_or_else(RowMetadata::default, |summary| summary.metadata.clone());
        let mut merged = existing.merge(&incoming);
        if merged.deleted {
            if let Some(document) = loaded.doc.as_mut() {
                let extracted = self
                    .extract_tombstone_claims(transaction, table, document)
                    .await?;
                merged.tombstone = Some(match &merged.tombstone {
                    Some(existing_claims) => existing_claims.merge(&extracted),
                    None => extracted,
                });
                merged.canonicalize();
            }
            Self::prune_chunks(transaction, table, &loaded.chunk_keys).await?;
            let summary = RowSummary {
                heads: Vec::new(),
                metadata: merged,
                delta_count: 0,
                delta_bytes: 0,
            };
            Self::write_summary(transaction, table, &id, &summary).await
        } else {
            let mut summary = loaded.summary.unwrap_or_default();
            summary.metadata = merged;
            if summary.heads.is_empty()
                && let Some(doc) = loaded.doc.as_mut()
            {
                summary.heads = doc.get_heads().into_iter().map(|h| h.0).collect();
                summary.delta_count = loaded.chunk_count;
                summary.delta_bytes = loaded.chunk_bytes;
            }
            Self::write_summary(transaction, table, &id, &summary).await
        }
    }

    async fn history_summary<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
        max_bytes: usize,
    ) -> EngineResult<Option<DocumentSummary>> {
        let id = Self::document_id(&row);
        let loaded = Self::load_row_state(transaction, table, &id, true).await?;
        if loaded.summary.is_none() && loaded.doc.is_none() {
            return Ok(None);
        }
        let summary = loaded.summary.unwrap_or_default();
        let metadata = summary.metadata.to_canonical_bytes()?;
        let (heads, changes) = if let Some(mut document) = loaded.doc {
            let heads: Vec<[u8; 32]> = document.get_heads().into_iter().map(|h| h.0).collect();
            let changes: Vec<_> = document
                .get_changes(&[])
                .into_iter()
                .map(|change| DocumentChangeId(change.hash().0.to_vec()))
                .collect();
            (heads, changes)
        } else {
            (summary.heads, Vec::new())
        };
        if metadata
            .len()
            .saturating_add(changes.len().saturating_mul(160))
            > max_bytes
        {
            return Err(EngineError::custom("History summary exceeds byte budget"));
        }
        Ok(Some(DocumentSummary {
            digest: DocumentDigest::from_heads_and_metadata(&heads, &metadata),
            metadata,
            changes,
        }))
    }

    async fn change_inventory<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
        max_bytes: usize,
    ) -> EngineResult<Vec<DocumentChangeId>> {
        let Some(mut document) =
            Self::document(transaction, table, &Self::document_id(&row)).await?
        else {
            return Ok(Vec::new());
        };
        let changes = document.get_changes(&[]);
        if changes.len().saturating_mul(160) > max_bytes {
            return Err(EngineError::custom("Change inventory exceeds byte budget"));
        }
        Ok(changes
            .into_iter()
            .map(|change| DocumentChangeId(change.hash().0.to_vec()))
            .collect())
    }

    #[allow(
        clippy::map_err_ignore,
        reason = "a change ID with the wrong length has one stable error"
    )]
    async fn export_change<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
        id: &DocumentChangeId,
        max_bytes: usize,
    ) -> EngineResult<Option<Vec<u8>>> {
        let hash: [u8; 32] =
            id.0.as_slice()
                .try_into()
                .map_err(|error| EngineError::custom(format!("Invalid sync change ID: {error}")))?;
        let Some(document) = Self::document(transaction, table, &Self::document_id(&row)).await?
        else {
            return Ok(None);
        };
        let Some(change) = document.get_change_by_hash(&automerge::ChangeHash(hash)) else {
            return Ok(None);
        };
        if change.raw_bytes().len() > max_bytes {
            return Err(EngineError::custom("Change payload exceeds byte budget"));
        }
        Ok(Some(change.raw_bytes().to_vec()))
    }

    async fn export_changes<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
        ids: &[DocumentChangeId],
        max_bytes: usize,
    ) -> EngineResult<Option<Vec<Vec<u8>>>> {
        let Some(document) = Self::document(transaction, table, &Self::document_id(&row)).await?
        else {
            return Ok(None);
        };
        let mut remaining = max_bytes;
        let mut payloads = Vec::with_capacity(ids.len());
        for id in ids {
            let hash: [u8; 32] =
                id.0.as_slice().try_into().map_err(|error| {
                    EngineError::custom(format!("Invalid sync change ID: {error}"))
                })?;
            let Some(change) = document.get_change_by_hash(&automerge::ChangeHash(hash)) else {
                return Ok(None);
            };
            let bytes = change.raw_bytes();
            if bytes.len() > remaining {
                return Err(EngineError::custom("Change payload exceeds byte budget"));
            }
            remaining -= bytes.len();
            payloads.push(bytes.to_vec());
        }
        Ok(Some(payloads))
    }

    async fn snapshot_extends<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        _row: Uuid,
        current_state: &[u8],
        current_metadata: &[u8],
        candidate_state: &[u8],
        candidate_metadata: &[u8],
    ) -> EngineResult<Option<bool>> {
        let current_meta = RowMetadata::from_canonical_bytes(current_metadata)?;
        let candidate_meta = RowMetadata::from_canonical_bytes(candidate_metadata)?;
        let metadata_extends = current_meta.version <= candidate_meta.version
            && (!current_meta.deleted || candidate_meta.deleted)
            && current_meta
                .drop_events
                .iter()
                .all(|event| candidate_meta.drop_events.contains(event))
            && current_meta
                .observed_drops
                .iter()
                .all(|event| candidate_meta.observed_drops.contains(event));
        if !metadata_extends {
            return Ok(Some(false));
        }
        if candidate_meta.deleted && candidate_state.is_empty() {
            let Some(candidate_claims) = candidate_meta.tombstone.as_ref() else {
                return Ok(Some(
                    current_state.is_empty() && current_meta.tombstone.is_none(),
                ));
            };
            let current_claims = if current_state.is_empty() {
                current_meta.tombstone
            } else {
                let mut current = AutoCommit::load(current_state).map_err(EngineError::custom)?;
                let extracted = self
                    .extract_tombstone_claims(transaction, table, &mut current)
                    .await?;
                Some(match &current_meta.tombstone {
                    Some(existing) => existing.merge(&extracted),
                    None => extracted,
                })
            };
            return Ok(Some(
                current_claims.is_none_or(|older| candidate_claims.extends(&older)),
            ));
        }
        let state_extends = if current_state.is_empty() {
            true
        } else if candidate_state.is_empty() {
            false
        } else {
            let mut current = AutoCommit::load(current_state).map_err(EngineError::custom)?;
            let mut candidate = AutoCommit::load(candidate_state).map_err(EngineError::custom)?;
            let candidate_changes = candidate
                .get_changes(&[])
                .into_iter()
                .map(|change| change.hash())
                .collect::<BTreeSet<_>>();
            current
                .get_changes(&[])
                .into_iter()
                .all(|change| candidate_changes.contains(&change.hash()))
        };
        Ok(Some(state_extends))
    }

    async fn apply_change<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: Uuid,
        id: &DocumentChangeId,
        payload: &[u8],
    ) -> EngineResult<(Option<Row>, Option<Row>)> {
        self.apply_changes(transaction, table, row, &[(id.clone(), payload)])
            .await
    }

    #[allow(
        clippy::map_err_ignore,
        reason = "a change ID with the wrong length has one stable error"
    )]
    async fn apply_changes<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: Uuid,
        changes: &[(DocumentChangeId, &[u8])],
    ) -> EngineResult<(Option<Row>, Option<Row>)> {
        if changes.is_empty() {
            return Ok((None, None));
        }
        let mut all_changes = Vec::new();
        for (id, payload) in changes {
            let hash: [u8; 32] =
                id.0.as_slice()
                    .try_into()
                    .map_err(|_| EngineError::custom("Invalid sync change ID"))?;
            let changes = Self::native_changes(payload)?;
            if !changes.iter().any(|change| change.hash().0 == hash) {
                return Err(EngineError::custom(
                    "Incremental change hash does not match payload",
                ));
            }
            all_changes.extend(changes);
        }
        let document_id = Self::document_id(&row);
        let loaded = Self::load_row_state(transaction, table, &document_id, true).await?;
        let metadata = loaded
            .summary
            .as_ref()
            .map_or_else(RowMetadata::default, |summary| summary.metadata.clone());
        if metadata.deleted {
            return Ok((None, None));
        }
        let Some(mut document) = loaded.doc else {
            return Err(EngineError::SyncDependencyUnavailable);
        };
        let columns = self.columns(transaction, table, 0, None).await?;
        let old_columns = Self::document_columns_for(&document, &columns)?;
        let old = Self::decode_row(&document, &old_columns)?;
        let previous_heads = document.get_heads();
        document
            .apply_changes(all_changes)
            .map_err(EngineError::custom)?;
        if !document.get_missing_deps(&[]).is_empty() {
            return Err(EngineError::SyncDependencyUnavailable);
        }
        if document.get_heads() == previous_heads {
            return Ok((Some(old.clone()), Some(old)));
        }
        let new_columns = Self::document_columns_for(&document, &columns)?;
        let new = Self::decode_row(&document, &new_columns)?;
        if self
            .document_is_stale(transaction, table, &document)
            .await?
        {
            let stale_loaded = LoadedRow {
                summary: loaded.summary,
                doc: Some(document),
                chunk_keys: loaded.chunk_keys,
                chunk_count: loaded.chunk_count,
                chunk_bytes: loaded.chunk_bytes,
            };
            self.delete_row_with_loaded(transaction, table, &document_id, stale_loaded, None)
                .await?;
            return Ok((Some(old), None));
        }
        self.write_document_and_summary(
            transaction,
            table,
            &document_id,
            &mut document,
            metadata,
            &previous_heads,
            &loaded.chunk_keys,
            loaded.chunk_count,
            loaded.chunk_bytes,
            None,
            false,
        )
        .await?;
        Ok((Some(old), Some(new)))
    }
}

#[cfg(test)]
mod tests {
    use automerge::transaction::Transactable;
    use automerge::{AutoCommit, ROOT};
    use uuid::Uuid;

    use super::AutomergeRowCodec;

    #[test]
    fn decodes_dependent_change_and_rejects_bad_checksum() {
        let mut doc = AutoCommit::new();
        doc.put(ROOT, "value", 1).expect("write initial value");
        let heads = doc.get_heads();
        doc.put(ROOT, "value", 2).expect("update value");
        let mut delta = doc.save_after(&heads);

        let changes = AutomergeRowCodec::native_changes(&delta).expect("decode dependent delta");
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].deps(), heads.as_slice());

        delta[4] ^= 1;
        AutomergeRowCodec::native_changes(&delta).unwrap_err();
    }

    #[test]
    fn uuid_round_trips_through_document_ids() {
        let row = Uuid::from_bytes([7; 16]);
        let id = AutomergeRowCodec::document_id(&row);
        assert_eq!(id, row.as_bytes());
        assert_eq!(
            AutomergeRowCodec::row_id(&id).expect("UUID bytes were encoded"),
            row
        );
    }
}
