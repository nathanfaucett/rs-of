#[cfg(not(feature = "std"))]
use alloc::{string::String, vec::Vec};

use postcard::experimental::serialized_size;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use value::Row;

use crate::{
    EngineError, EngineResult, MutationMode, RowCodec, RowWriteLimits, WriteTransaction,
    index::update_row,
    schema::{active_user_row, catalog_table_for_storage, columns},
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub id: Uuid,
    pub key: ChangeKey,
    pub value: Option<Vec<u8>>,
}

impl Change {
    #[must_use]
    pub const fn row(id: Uuid, table: String, row: Uuid, value: Option<Vec<u8>>) -> Self {
        Self {
            id,
            key: ChangeKey::Row { table, row },
            value,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum ChangeKey {
    Row { table: String, row: Uuid },
}

#[allow(
    clippy::too_many_arguments,
    reason = "single-load row mutation keeps transaction, target, layout, and conflict policy explicit"
)]
pub async fn apply_local_mutation<T: WriteTransaction, R: RowCodec>(
    transaction: &mut T,
    codec: &R,
    changes: &mut Vec<Change>,
    change_id: Uuid,
    table: &str,
    row: Uuid,
    value: &Row,
    changed_columns: &[usize],
    mode: MutationMode,
    write_limits: Option<RowWriteLimits>,
) -> EngineResult<()> {
    let catalog = catalog_table_for_storage(table).is_some();
    if !catalog && columns(transaction, codec, table).await.is_err() {
        return Ok(());
    }
    let max_history_bytes = if !catalog && let Some(limits) = write_limits {
        let payload_bytes = serialized_size(value).map_err(|_error| EngineError::LimitExceeded)?;
        if payload_bytes > limits.max_row_payload_bytes {
            return Err(EngineError::LimitExceeded);
        }
        Some(limits.max_row_history_bytes)
    } else {
        None
    };
    let (old, new, encoded) = codec
        .mutate_row(
            transaction,
            table,
            row,
            value,
            changed_columns,
            mode,
            max_history_bytes,
        )
        .await?;
    if !catalog
        && let Some(new_value) = new.as_ref()
        && active_user_row(transaction, codec, table, &row).await?
    {
        update_row(
            transaction,
            codec,
            table,
            row,
            old.as_ref(),
            Some(new_value),
            true,
        )
        .await?;
    }
    changes.push(Change::row(
        change_id,
        String::from(table),
        row,
        Some(encoded),
    ));
    Ok(())
}

pub async fn apply_local_change<T: WriteTransaction, R: RowCodec>(
    transaction: &mut T,
    codec: &R,
    changes: &mut Vec<Change>,
    change: Change,
) -> EngineResult<()> {
    let _ = materialize_change(transaction, codec, &change, true).await?;
    changes.push(change);
    Ok(())
}

pub async fn materialize_change<T: WriteTransaction, R: RowCodec>(
    transaction: &mut T,
    codec: &R,
    change: &Change,
    enforce_unique: bool,
) -> EngineResult<bool> {
    let ChangeKey::Row { table, row } = &change.key;
    let catalog = catalog_table_for_storage(table).is_some();
    if !catalog && columns(transaction, codec, table).await.is_err() {
        return Ok(true);
    }
    if let Some(value) = &change.value {
        let (old, new) = codec.merge_row(transaction, table, *row, value).await?;
        if old.is_none() && new.is_none() {
            return Ok(true);
        }
        let missing_new = new.is_none();
        if !catalog && active_user_row(transaction, codec, table, row).await? {
            update_row(
                transaction,
                codec,
                table,
                *row,
                old.as_ref(),
                new.as_ref(),
                enforce_unique,
            )
            .await?;
        }
        return Ok(missing_new);
    }
    let old = codec.remove_row(transaction, table, row).await?;
    if !catalog && active_user_row(transaction, codec, table, row).await? {
        update_row(
            transaction,
            codec,
            table,
            *row,
            old.as_ref(),
            None,
            enforce_unique,
        )
        .await?;
    }
    Ok(false)
}
