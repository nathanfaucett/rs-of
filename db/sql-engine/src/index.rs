#[cfg(not(feature = "std"))]
use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::{String, ToString},
    vec,
    vec::Vec,
};
#[cfg(feature = "std")]
use std::collections::{BTreeMap, BTreeSet};

use futures::{StreamExt, pin_mut};
use uuid::Uuid;
use value::{Row, Value};

use crate::{
    EngineError, EngineResult, ReadTransaction, RowCodec, RowMutation, RowTable, WriteTransaction,
    executor::{execution_stage, materialize_defaults, uuid_primary_key, validate_row},
    row_table::encode_prefix,
    schema::{ENGINE_INDICES_STORAGE, index_schema, index_storage, table_schema_for},
};
use schema::{IndexSchema, TableSchema};

fn tombstone_entry() -> Row {
    Row::new(vec![Value::Bool(true)])
}

fn is_tombstone_entry(row: &Row) -> bool {
    row.values.as_slice() == [Value::Bool(true)]
}

fn has_null_prefix(key: &Row) -> bool {
    key.values[..key.values.len() - 1]
        .iter()
        .any(|value| matches!(value, Value::Null))
}

pub async fn indexes_for_table<T: ReadTransaction, R: RowCodec>(
    transaction: &T,
    codec: &R,
    table: &str,
    validated_schema: Option<&TableSchema>,
) -> EngineResult<Vec<(String, IndexSchema)>> {
    let entries = codec.scan_rows(transaction, ENGINE_INDICES_STORAGE, None);
    pin_mut!(entries);
    let mut names: Vec<String> = Vec::new();
    while let Some(entry) = entries.next().await {
        let (_, value) = entry?;
        if value.values.get(1).and_then(Value::as_text) == Some(table)
            && let Some(name) = value.values.first().and_then(Value::to_text)
        {
            names.push(name);
        }
    }
    names.sort();
    names.dedup();
    let mut result = Vec::new();
    for name in names {
        if let Some((_, schema)) = index_schema(transaction, codec, &name, validated_schema).await?
            && schema.table_name == table
        {
            result.push((index_storage(&schema.name).to_string(), schema));
        }
    }
    Ok(result)
}

fn schema_row_is_valid(schema: &TableSchema, id: Uuid, row: &Row) -> bool {
    validate_row(schema, row).is_ok()
        && uuid_primary_key(schema).is_none_or(|index| row.values[index].as_uuid() == Some(&id))
}

fn record_key(schema: &IndexSchema, row_id: Uuid, row: &Row) -> EngineResult<Row> {
    let mut values = Vec::with_capacity(schema.column_indices.len() + 1);
    for column in &schema.column_indices {
        values.push(
            row.values
                .get(*column as usize)
                .cloned()
                .ok_or(EngineError::InvalidQuery(
                    "Index column is missing from row",
                ))?,
        );
    }
    values.push(Value::Uuid(row_id));
    Ok(Row::new(values))
}

pub async fn lookup<T: ReadTransaction, R: RowCodec>(
    transaction: &T,
    codec: &R,
    name: &str,
    values: &Row,
) -> EngineResult<Option<(Uuid, Row)>> {
    let (_, schema) = index_schema(transaction, codec, name, None)
        .await?
        .ok_or(EngineError::InvalidQuery("Index not found"))?;
    if values.values.len() != schema.column_indices.len() {
        return Err(EngineError::InvalidQuery(
            "Index key has the wrong column count",
        ));
    }
    let storage = index_storage(&schema.name);
    let entries = transaction.scan_prefix_entries(storage, &values.values);
    pin_mut!(entries);
    let mut winner = None;
    while let Some(entry) = entries.next().await {
        let (key, entry_value) = entry?;
        if is_tombstone_entry(&entry_value) {
            continue;
        }
        if key.values.get(..values.values.len()) == Some(values.values.as_slice()) {
            winner = key.values.last().and_then(Value::as_uuid).copied();
            break;
        }
    }
    match winner {
        Some(id) => Ok(codec
            .get_row(transaction, &schema.table_name, &id)
            .await?
            .map(|row| (id, row))),
        None => Ok(None),
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "single-pass index rebuild validation and writes share one transaction"
)]
pub async fn rebuild_table<T: WriteTransaction, R: RowCodec>(
    transaction: &mut T,
    codec: &R,
    table: &str,
    enforce_unique: bool,
) -> EngineResult<()> {
    let indexes = execution_stage(|| indexes_for_table(transaction, codec, table, None)).await?;
    for (name, _) in &indexes {
        transaction.mark_derived_table(name);
        transaction.ensure_table(name).await?;
        let stale = {
            let entries = transaction.scan_bytes(name);
            pin_mut!(entries);
            let mut keys = Vec::new();
            while let Some(entry) = entries.next().await {
                keys.push(entry?.0);
            }
            keys
        };
        for key in stale {
            transaction.remove_bytes(name, &key).await?;
        }
    }
    let schema =
        execution_stage(|| table_schema_for(transaction, codec, table, table.into())).await?;
    let has_table_drops = !codec
        .table_drop_events(transaction, table)
        .await?
        .is_empty();
    let mut valid_rows = Vec::new();
    let mut invalid_live = Vec::new();
    {
        let stream = codec.scan_row_states(transaction, table);
        pin_mut!(stream);
        while let Some(entry) = stream.next().await {
            let (id, row, deleted) = entry?;
            let stale_definition = has_table_drops
                && codec
                    .row_has_dropped_definition(transaction, table, &id)
                    .await?;
            if !stale_definition && schema_row_is_valid(&schema, id, &row) {
                valid_rows.push((id, materialize_defaults(&schema, row), deleted));
            } else if !deleted {
                invalid_live.push(id);
            }
        }
    }
    for id in invalid_live {
        codec.delete_row(transaction, table, &id).await?;
    }
    if enforce_unique {
        for (_, index) in indexes.iter().filter(|(_, index)| index.unique) {
            let mut live_owners: BTreeMap<Vec<u8>, Uuid> = BTreeMap::new();
            let mut max_deleted: BTreeMap<Vec<u8>, Uuid> = BTreeMap::new();
            for &(id, ref row, deleted) in &valid_rows {
                let key = record_key(index, id, row)?;
                if has_null_prefix(&key) {
                    continue;
                }
                let prefix = encode_prefix(&key.values[..key.values.len() - 1]);
                if deleted {
                    max_deleted
                        .entry(prefix)
                        .and_modify(|existing| {
                            if id > *existing {
                                *existing = id;
                            }
                        })
                        .or_insert(id);
                } else if live_owners.insert(prefix, id).is_some() {
                    return Err(EngineError::InvalidQuery("Unique index violation"));
                }
            }
            for (prefix, live_id) in live_owners {
                if max_deleted
                    .get(&prefix)
                    .is_some_and(|deleted_id| *deleted_id > live_id)
                {
                    return Err(EngineError::InvalidQuery("Unique index violation"));
                }
            }
        }
    } else {
        let mut losers: BTreeSet<Uuid> = BTreeSet::new();
        for (_, index) in indexes.iter().filter(|(_, index)| index.unique) {
            let mut owners: BTreeMap<Vec<u8>, Uuid> = BTreeMap::new();
            for &(id, ref row, _) in &valid_rows {
                let key = record_key(index, id, row)?;
                if has_null_prefix(&key) {
                    continue;
                }
                let prefix = encode_prefix(&key.values[..key.values.len() - 1]);
                if let Some(winner) = owners.get_mut(&prefix) {
                    if id > *winner {
                        losers.insert(*winner);
                        *winner = id;
                    } else {
                        losers.insert(id);
                    }
                } else {
                    owners.insert(prefix, id);
                }
            }
        }
        for (id, _, deleted) in &mut valid_rows {
            if losers.contains(id) && !*deleted {
                codec.delete_row(transaction, table, id).await?;
                *deleted = true;
            }
        }
    }
    for (id, row, deleted) in valid_rows {
        for (name, index) in &indexes {
            let key = record_key(index, id, &row)?;
            if deleted {
                if index.unique && !has_null_prefix(&key) {
                    transaction.put_entry(name, key, tombstone_entry()).await?;
                }
            } else {
                transaction.put_entry(name, key, Row::new(vec![])).await?;
            }
        }
    }
    Ok(())
}

// Keep nested index and schema futures out of caller poll frames.
pub fn update_row<'a, T: WriteTransaction, R: RowCodec>(
    transaction: &'a mut T,
    codec: &'a R,
    table: &'a str,
    id: Uuid,
    old: Option<&'a Row>,
    new: Option<&'a Row>,
    enforce_unique: bool,
) -> platform::BoxFuture<'a, EngineResult<()>> {
    execution_stage(move || async move {
        let single = [(id, old, new)];
        apply_index_updates(transaction, codec, table, &single, enforce_unique).await
    })
}

// Keep nested index and schema futures out of caller poll frames.
pub fn update_rows<'a, T: WriteTransaction, R: RowCodec>(
    transaction: &'a mut T,
    codec: &'a R,
    table: &'a str,
    mutations: &'a [RowMutation],
    enforce_unique: bool,
) -> platform::BoxFuture<'a, EngineResult<()>> {
    execution_stage(move || async move {
        if mutations.is_empty() {
            return Ok(());
        }
        let borrowed = mutations
            .iter()
            .map(|mutation| (mutation.row, mutation.old.as_ref(), mutation.new.as_ref()))
            .collect::<Vec<_>>();
        apply_index_updates(transaction, codec, table, &borrowed, enforce_unique).await
    })
}

#[allow(
    clippy::too_many_lines,
    reason = "two-phase incremental index update and collision resolution share one transaction"
)]
async fn apply_index_updates<T: WriteTransaction, R: RowCodec>(
    transaction: &mut T,
    codec: &R,
    table: &str,
    mutations: &[(Uuid, Option<&Row>, Option<&Row>)],
    enforce_unique: bool,
) -> EngineResult<()> {
    let schema = table_schema_for(transaction, codec, table, table.into()).await?;
    if enforce_unique {
        for &(id, _, new) in mutations {
            if let Some(row) = new {
                validate_row(&schema, row)?;
                if !schema_row_is_valid(&schema, id, row) {
                    return Err(EngineError::InvalidQuery(
                        "Primary key must match the row UUID",
                    ));
                }
            }
        }
    }
    let indexes = indexes_for_table(transaction, codec, table, Some(&schema)).await?;
    let has_table_drops = !enforce_unique
        && !codec
            .table_drop_events(transaction, table)
            .await?
            .is_empty();
    let has_unique = indexes.iter().any(|(_, index)| index.unique);
    if indexes.is_empty() && enforce_unique {
        return Ok(());
    }
    for (name, _) in &indexes {
        transaction.mark_derived_table(name);
        transaction.ensure_table(name).await?;
    }

    let prepared: Vec<(Uuid, Option<Row>, Option<Row>)> = mutations
        .iter()
        .map(|&(id, old, new)| {
            (
                id,
                old.map(|row| materialize_defaults(&schema, row.clone())),
                new.map(|row| materialize_defaults(&schema, row.clone())),
            )
        })
        .collect();

    // Phase 1: remove changed old index entries before inserting or checking new keys.
    for &(id, ref old_mat, ref new_mat) in &prepared {
        let Some(old_row) = old_mat.as_ref() else {
            continue;
        };
        if !enforce_unique && !schema_row_is_valid(&schema, id, old_row) {
            continue;
        }
        let new_valid = new_mat
            .as_ref()
            .filter(|row| enforce_unique || schema_row_is_valid(&schema, id, row));
        for (name, index) in &indexes {
            let old_key = record_key(index, id, old_row)?;
            let new_key = new_valid
                .map(|row| record_key(index, id, row))
                .transpose()?;
            if new_key.as_ref() == Some(&old_key) {
                continue;
            }
            if new_mat.is_none() && enforce_unique && index.unique && !has_null_prefix(&old_key) {
                continue;
            }
            transaction.remove_entry(name, &old_key).await?;
        }
    }

    // Phase 2: apply live entries, tombstoned unique claims, and sync collision resolution.
    let mut tombstoned_in_batch: BTreeSet<Uuid> = BTreeSet::new();
    for &(id, ref old_mat, ref new_mat) in &prepared {
        if tombstoned_in_batch.contains(&id) {
            continue;
        }
        if let Some(new_row) = new_mat.as_ref() {
            if enforce_unique {
                for (name, index) in &indexes {
                    let new_key = record_key(index, id, new_row)?;
                    let old_key = old_mat
                        .as_ref()
                        .map(|row| record_key(index, id, row))
                        .transpose()?;
                    if old_key.as_ref() == Some(&new_key) {
                        continue;
                    }
                    if index.unique
                        && !has_null_prefix(&new_key)
                        && (unique_key_exists(transaction, name, &new_key).await?
                            || deleted_unique_claim_exists(transaction, name, &new_key).await?)
                    {
                        return Err(EngineError::InvalidQuery("Unique index violation"));
                    }
                    transaction
                        .put_entry(name, new_key, Row::new(vec![]))
                        .await?;
                }
                continue;
            }
            let stale = has_table_drops
                && codec
                    .row_has_dropped_definition(transaction, table, &id)
                    .await?;
            if stale || !schema_row_is_valid(&schema, id, new_row) {
                tombstoned_in_batch.insert(id);
                let _ = codec.delete_row(transaction, table, &id).await?;
                continue;
            }
            let old_valid = old_mat
                .as_ref()
                .filter(|row| schema_row_is_valid(&schema, id, row));
            let mut id_lost = false;
            let mut losers = BTreeSet::new();
            for (name, index) in indexes.iter().filter(|(_, index)| index.unique) {
                let new_key = record_key(index, id, new_row)?;
                if has_null_prefix(&new_key) {
                    continue;
                }
                let old_key = old_valid
                    .map(|row| record_key(index, id, row))
                    .transpose()?;
                if old_key.as_ref() == Some(&new_key) {
                    continue;
                }
                collect_unique_collisions(
                    transaction,
                    name,
                    &new_key,
                    id,
                    &mut id_lost,
                    &mut losers,
                )
                .await?;
            }
            for loser_id in losers {
                tombstone_loser(
                    transaction,
                    codec,
                    table,
                    &schema,
                    &indexes,
                    loser_id,
                    &mut tombstoned_in_batch,
                )
                .await?;
            }
            if id_lost {
                tombstoned_in_batch.insert(id);
                let _ = codec.delete_row(transaction, table, &id).await?;
                for (name, index) in &indexes {
                    let new_key = record_key(index, id, new_row)?;
                    if let Some(old_row) = old_valid {
                        let old_key = record_key(index, id, old_row)?;
                        if old_key == new_key {
                            if index.unique && !has_null_prefix(&old_key) {
                                transaction
                                    .put_entry(name, old_key, tombstone_entry())
                                    .await?;
                            } else {
                                transaction.remove_entry(name, &old_key).await?;
                            }
                            continue;
                        }
                    }
                    if index.unique && !has_null_prefix(&new_key) {
                        transaction
                            .put_entry(name, new_key, tombstone_entry())
                            .await?;
                    }
                }
            } else {
                for (name, index) in &indexes {
                    let new_key = record_key(index, id, new_row)?;
                    let old_key = old_valid
                        .map(|row| record_key(index, id, row))
                        .transpose()?;
                    if old_key.as_ref() == Some(&new_key) {
                        continue;
                    }
                    transaction
                        .put_entry(name, new_key, Row::new(vec![]))
                        .await?;
                }
            }
        } else {
            if !has_unique {
                continue;
            }
            let deleted = codec.row_is_deleted(transaction, table, &id).await?;
            if !deleted {
                if enforce_unique && let Some(old_row) = old_mat.as_ref() {
                    for (name, index) in indexes.iter().filter(|(_, index)| index.unique) {
                        let old_key = record_key(index, id, old_row)?;
                        if !has_null_prefix(&old_key) {
                            transaction.remove_entry(name, &old_key).await?;
                        }
                    }
                }
                continue;
            }
            let stale = has_table_drops
                && codec
                    .row_has_dropped_definition(transaction, table, &id)
                    .await?;
            if stale {
                continue;
            }
            let tombstone_row = if enforce_unique {
                old_mat.clone()
            } else {
                codec
                    .get_row_state(transaction, table, &id)
                    .await?
                    .map(|(row, _)| materialize_defaults(&schema, row))
            };
            if let Some(row) = tombstone_row
                && schema_row_is_valid(&schema, id, &row)
            {
                let mut losers = BTreeSet::new();
                for (name, index) in indexes.iter().filter(|(_, index)| index.unique) {
                    let key = record_key(index, id, &row)?;
                    if has_null_prefix(&key) {
                        continue;
                    }
                    if !enforce_unique {
                        let mut ignored = false;
                        collect_unique_collisions(
                            transaction,
                            name,
                            &key,
                            id,
                            &mut ignored,
                            &mut losers,
                        )
                        .await?;
                    }
                    transaction.put_entry(name, key, tombstone_entry()).await?;
                }
                for loser_id in losers {
                    tombstone_loser(
                        transaction,
                        codec,
                        table,
                        &schema,
                        &indexes,
                        loser_id,
                        &mut tombstoned_in_batch,
                    )
                    .await?;
                }
            }
        }
    }
    Ok(())
}

async fn collect_unique_collisions<T: ReadTransaction>(
    transaction: &T,
    storage: &str,
    key: &Row,
    id: Uuid,
    id_lost: &mut bool,
    losers: &mut BTreeSet<Uuid>,
) -> EngineResult<()> {
    let unique_values = &key.values[..key.values.len() - 1];
    let entries = transaction.scan_prefix_entries(storage, unique_values);
    pin_mut!(entries);
    while let Some(entry) = entries.next().await {
        let (candidate, value) = entry?;
        if candidate.values.get(..unique_values.len()) != Some(unique_values) {
            continue;
        }
        let Some(other_id) = candidate.values.last().and_then(Value::as_uuid).copied() else {
            continue;
        };
        if other_id == id {
            continue;
        }
        if other_id > id {
            *id_lost = true;
        } else if !is_tombstone_entry(&value) {
            losers.insert(other_id);
        }
    }
    Ok(())
}

async fn tombstone_loser<T: WriteTransaction, R: RowCodec>(
    transaction: &mut T,
    codec: &R,
    table: &str,
    schema: &TableSchema,
    indexes: &[(String, IndexSchema)],
    loser_id: Uuid,
    tombstoned_in_batch: &mut BTreeSet<Uuid>,
) -> EngineResult<()> {
    if !tombstoned_in_batch.insert(loser_id) {
        return Ok(());
    }
    let (old, _) = codec.delete_row(transaction, table, &loser_id).await?;
    let Some(loser_row) = old.map(|row| materialize_defaults(schema, row)) else {
        return Ok(());
    };
    let valid = schema_row_is_valid(schema, loser_id, &loser_row);
    for (name, index) in indexes {
        let Ok(key) = record_key(index, loser_id, &loser_row) else {
            continue;
        };
        if valid && index.unique && !has_null_prefix(&key) {
            transaction.put_entry(name, key, tombstone_entry()).await?;
        } else {
            transaction.remove_entry(name, &key).await?;
        }
    }
    Ok(())
}

async fn deleted_unique_claim_exists<T: ReadTransaction>(
    transaction: &T,
    storage: &str,
    key: &Row,
) -> EngineResult<bool> {
    let candidate_id = key
        .values
        .last()
        .and_then(Value::as_uuid)
        .copied()
        .ok_or(EngineError::InvalidQuery("Index key has no row UUID"))?;
    let unique_values = &key.values[..key.values.len() - 1];
    let entries = transaction.scan_prefix_entries(storage, unique_values);
    pin_mut!(entries);
    while let Some(entry) = entries.next().await {
        let (candidate, value) = entry?;
        if is_tombstone_entry(&value)
            && candidate.values.get(..unique_values.len()) == Some(unique_values)
            && candidate
                .values
                .last()
                .and_then(Value::as_uuid)
                .is_some_and(|id| *id > candidate_id)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

async fn unique_key_exists<T: ReadTransaction>(
    transaction: &T,
    storage: &str,
    key: &Row,
) -> EngineResult<bool> {
    let candidate_id = key
        .values
        .last()
        .and_then(Value::as_uuid)
        .copied()
        .ok_or(EngineError::InvalidQuery("Index key has no row UUID"))?;
    let unique_values = &key.values[..key.values.len() - 1];
    let entries = transaction.scan_prefix_entries(storage, unique_values);
    pin_mut!(entries);
    while let Some(entry) = entries.next().await {
        let (candidate, value) = entry?;
        if !is_tombstone_entry(&value)
            && candidate.values.get(..unique_values.len()) == Some(unique_values)
            && candidate.values.last().and_then(Value::as_uuid) != Some(&candidate_id)
        {
            return Ok(true);
        }
    }
    Ok(false)
}
