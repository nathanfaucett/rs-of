#[cfg(not(feature = "std"))]
use alloc::{
    borrow::Cow,
    collections::BTreeMap,
    string::{String, ToString},
    vec::Vec,
};
#[cfg(feature = "std")]
use std::{borrow::Cow, collections::BTreeMap};

use platform::MaybeSend;

use futures::{StreamExt, pin_mut};
use schema::{ColumnSchema, ColumnSchemaIndex, IndexSchema, TableSchema};
use uuid::Uuid;
use value::{Row, Value, ValueType};

use crate::{
    EngineError, EngineResult, ReadTransaction, RowCodec, WriteTransaction,
    engine::SchemaObservation,
    executor::{execution_stage, is_primary_key_index, uuid_primary_key},
    index::indexes_for_table,
};

pub const ENGINE_TABLES_STORAGE: &str = "tables";
pub const ENGINE_TABLE_FIELDS_STORAGE: &str = "table_fields";
pub const ENGINE_INDICES_STORAGE: &str = "indices";
pub const ENGINE_INDEX_FIELDS_STORAGE: &str = "index_fields";
pub const ENGINE_PUBLISH_RECEIPTS_STORAGE: &str = "ofdb:local:publish-receipts";
pub const ENGINE_INITIAL_RESTORE_STORAGE: &str = "ofdb:local:initial-restore";

#[must_use]
pub fn is_local_metadata_storage(name: &str) -> bool {
    matches!(
        name,
        ENGINE_INITIAL_RESTORE_STORAGE | ENGINE_PUBLISH_RECEIPTS_STORAGE
    )
}

#[must_use]
pub fn is_reserved_storage(name: &str) -> bool {
    is_local_metadata_storage(name) || catalog_table_for_storage(name).is_some()
}

/// The longest table name. Sync peers retain one name per exchanged row key.
pub const MAX_TABLE_NAME_BYTES: usize = 255;

/// Validates RFC `UUIDv7` Logical Row identities.
///
/// # Errors
///
/// Returns an error for a UUID with an unsupported version or variant.
pub fn validate_row_id(table: &str, id: &Uuid) -> EngineResult<()> {
    let bytes = id.as_bytes();
    if bytes[8] & 0xc0 == 0x80 && bytes[6] >> 4 == 7 {
        Ok(())
    } else {
        Err(EngineError::InvalidQuery(
            if catalog_table_for_storage(table).is_some() {
                "Catalog primary key must be a UUIDv7"
            } else {
                "Logical Row identity must be an RFC UUIDv7"
            },
        ))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TableRow {
    pub name: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TableFieldRow {
    pub table_id: Uuid,
    pub table: String,
    pub name: String,
    pub r#type: ValueType,
    pub default: Value,
    pub position: i64,
    pub primary_key: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IndexRow {
    pub name: String,
    pub table: String,
    pub unique: bool,
    pub table_id: Uuid,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IndexFieldRow {
    pub index_id: Uuid,
    pub position: i64,
    pub column: String,
    pub column_id: Uuid,
}

impl TryFrom<&Row> for TableRow {
    type Error = EngineError;

    fn try_from(row: &Row) -> EngineResult<Self> {
        Ok(Self {
            name: row
                .values
                .first()
                .and_then(Value::to_text)
                .ok_or_else(|| EngineError::custom("Invalid table name"))?,
        })
    }
}

impl TryFrom<&Row> for TableFieldRow {
    type Error = EngineError;

    fn try_from(row: &Row) -> EngineResult<Self> {
        let values = &row.values;
        Ok(Self {
            table_id: values
                .first()
                .and_then(Value::to_uuid)
                .ok_or_else(|| EngineError::custom("Invalid column table identity"))?,
            table: values
                .get(1)
                .and_then(Value::to_text)
                .ok_or_else(|| EngineError::custom("Invalid column table"))?,
            name: values
                .get(2)
                .and_then(Value::to_text)
                .ok_or_else(|| EngineError::custom("Invalid column name"))?,
            r#type: values
                .get(3)
                .and_then(Value::to_type)
                .ok_or_else(|| EngineError::custom("Invalid column type"))?,
            default: values
                .get(4)
                .cloned()
                .ok_or_else(|| EngineError::custom("Invalid column default"))?,
            position: values
                .get(5)
                .and_then(Value::to_integer)
                .ok_or_else(|| EngineError::custom("Invalid column position"))?,
            primary_key: values
                .get(6)
                .and_then(Value::to_bool)
                .ok_or_else(|| EngineError::custom("Invalid primary key"))?,
        })
    }
}

impl TryFrom<&Row> for IndexRow {
    type Error = EngineError;

    fn try_from(row: &Row) -> EngineResult<Self> {
        let values = &row.values;
        Ok(Self {
            name: values
                .first()
                .and_then(Value::to_text)
                .ok_or_else(|| EngineError::custom("Invalid index name"))?,
            table: values
                .get(1)
                .and_then(Value::to_text)
                .ok_or_else(|| EngineError::custom("Invalid index table"))?,
            unique: values
                .get(2)
                .and_then(Value::to_bool)
                .ok_or_else(|| EngineError::custom("Invalid index uniqueness"))?,
            table_id: values
                .get(3)
                .and_then(Value::to_uuid)
                .ok_or_else(|| EngineError::custom("Invalid index table identity"))?,
        })
    }
}

impl TryFrom<&Row> for IndexFieldRow {
    type Error = EngineError;

    fn try_from(row: &Row) -> EngineResult<Self> {
        let values = &row.values;
        Ok(Self {
            index_id: values
                .first()
                .and_then(Value::to_uuid)
                .ok_or_else(|| EngineError::custom("Invalid index identity"))?,
            position: values
                .get(1)
                .and_then(Value::to_integer)
                .ok_or_else(|| EngineError::custom("Invalid index field position"))?,
            column: values
                .get(2)
                .and_then(Value::to_text)
                .ok_or_else(|| EngineError::custom("Invalid index column"))?,
            column_id: values
                .get(3)
                .and_then(Value::to_uuid)
                .ok_or_else(|| EngineError::custom("Invalid index column identity"))?,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CatalogTable {
    Tables,
    TableFields,
    Indices,
    IndexFields,
}

impl CatalogTable {
    #[must_use]
    pub const fn columns(self) -> &'static [&'static str] {
        match self {
            Self::Tables => &["name"],
            Self::TableFields => &[
                "table_id",
                "table",
                "name",
                "type",
                "default",
                "position",
                "primary_key",
            ],
            Self::Indices => &["name", "table", "unique", "table_id"],
            Self::IndexFields => &["index_id", "position", "column", "column_id"],
        }
    }

    pub(crate) fn schema(self) -> TableSchema {
        TableSchema {
            name: self.storage().to_string(),
            columns: self
                .columns()
                .iter()
                .map(|name| ColumnSchema {
                    name: (*name).to_string(),
                    r#type: match *name {
                        "table_id" | "index_id" | "column_id" => ValueType::Uuid,
                        "position" => ValueType::Integer,
                        "primary_key" | "unique" => ValueType::Bool,
                        "type" => ValueType::Type,
                        _ => ValueType::Text,
                    },
                    default: Value::Null,
                    primary_key: false,
                })
                .collect(),
        }
    }

    #[must_use]
    pub const fn storage(self) -> &'static str {
        match self {
            Self::Tables => ENGINE_TABLES_STORAGE,
            Self::TableFields => ENGINE_TABLE_FIELDS_STORAGE,
            Self::Indices => ENGINE_INDICES_STORAGE,
            Self::IndexFields => ENGINE_INDEX_FIELDS_STORAGE,
        }
    }
}

#[must_use]
pub fn catalog_table_for_storage(storage: &str) -> Option<CatalogTable> {
    [
        CatalogTable::Tables,
        CatalogTable::TableFields,
        CatalogTable::Indices,
        CatalogTable::IndexFields,
    ]
    .into_iter()
    .find(|table| table.storage() == storage)
}

#[allow(
    clippy::too_many_lines,
    reason = "catalog reconciliation validates and repairs one namespace"
)]
pub async fn reconcile_schema_names<T: WriteTransaction, R: RowCodec>(
    transaction: &mut T,
    codec: &R,
) -> EngineResult<()> {
    execution_stage(|| validate_storage_namespace(transaction, codec)).await?;
    let states = {
        let rows = codec.scan_row_states(transaction, ENGINE_TABLES_STORAGE);
        pin_mut!(rows);
        let mut states = Vec::new();
        while let Some(row) = rows.next().await {
            let (id, value, deleted) = row?;
            states.push((id, TableRow::try_from(&value)?.name, deleted));
        }
        states
    };
    let mut states = states;
    for (id, name, deleted) in &mut states {
        if *deleted {
            continue;
        }
        let events = codec.table_drop_events(transaction, name).await?;
        let observed = codec.observed_table_drops(transaction, id).await?;
        let unobserved: Vec<_> = events
            .into_iter()
            .filter(|event| !observed.contains(event))
            .collect();
        if !unobserved.is_empty() {
            codec
                .delete_row(transaction, ENGINE_TABLES_STORAGE, id)
                .await?;
            for event in unobserved {
                codec.drop_table_definition(transaction, id, event).await?;
            }
            *deleted = true;
        }
    }
    for (id, name, _) in &states {
        if codec.table_definition_was_dropped(transaction, id).await? {
            execution_stage(|| delete_dropped_table_dependents(transaction, codec, name, id))
                .await?;
        }
    }
    let mut winners: Vec<(String, Uuid)> = Vec::new();
    for (id, name, _) in &states {
        if let Some((_, winner)) = winners.iter_mut().find(|(key, _)| key == name) {
            if id > winner {
                *winner = *id;
            }
        } else {
            winners.push((name.clone(), *id));
        }
    }
    for (id, name, deleted) in states {
        let winner = winners
            .iter()
            .find(|(key, _)| key == &name)
            .expect("schema name has a winning row")
            .1;
        if id != winner && !deleted {
            codec
                .delete_row(transaction, ENGINE_TABLES_STORAGE, &id)
                .await?;
        }
    }
    let states = {
        let rows = codec.scan_row_states(transaction, ENGINE_INDICES_STORAGE);
        pin_mut!(rows);
        let mut states = Vec::new();
        while let Some(row) = rows.next().await {
            let (id, value, deleted) = row?;
            states.push((id, IndexRow::try_from(&value)?, deleted));
        }
        states
    };
    let mut states = states;
    for (id, index, deleted) in &mut states {
        if *deleted {
            execution_stage(|| delete_index_dependents(transaction, codec, id, &index.name, false))
                .await?;
            continue;
        }
        if codec
            .table_definition_was_dropped(transaction, &index.table_id)
            .await?
        {
            execution_stage(|| delete_index_dependents(transaction, codec, id, &index.name, true))
                .await?;
            *deleted = true;
        }
    }
    for (id, index, deleted) in &mut states {
        if *deleted {
            continue;
        }
        let (winner, value) = execution_stage(|| active_index(transaction, codec, &index.name))
            .await?
            .ok_or(EngineError::InvalidQuery("Index not found"))?;
        if winner != *id {
            continue;
        }
        let invalid = match execution_stage(|| {
            index_schema_for(transaction, codec, &index.name, winner, value, None)
        })
        .await
        {
            Ok(_) => false,
            Err(EngineError::InvalidQuery("Index column not found")) => true,
            Err(error) => return Err(error),
        };
        if !invalid {
            continue;
        }
        codec
            .delete_row(transaction, ENGINE_INDICES_STORAGE, id)
            .await?;
        let fields = {
            let rows = codec.scan_row_states(transaction, ENGINE_INDEX_FIELDS_STORAGE);
            pin_mut!(rows);
            let mut ids = Vec::new();
            while let Some(entry) = rows.next().await {
                let (field_id, field, field_deleted) = entry?;
                if !field_deleted
                    && field.values.first().and_then(Value::as_uuid).copied() == Some(*id)
                {
                    ids.push(field_id);
                }
            }
            ids
        };
        for field in fields {
            codec
                .delete_row(transaction, ENGINE_INDEX_FIELDS_STORAGE, &field)
                .await?;
        }
        execution_stage(|| drop_inactive_index_storage(transaction, codec, &index.name)).await?;
        *deleted = true;
    }
    let mut winners: Vec<(String, Uuid)> = Vec::new();
    for (id, index, _) in &states {
        if let Some((_, winner)) = winners.iter_mut().find(|(key, _)| key == &index.name) {
            if id > winner {
                *winner = *id;
            }
        } else {
            winners.push((index.name.clone(), *id));
        }
    }
    for (id, index, deleted) in states {
        let winner = winners
            .iter()
            .find(|(key, _)| key == &index.name)
            .expect("index name has a winning row")
            .1;
        if id != winner {
            execution_stage(|| {
                delete_index_dependents(transaction, codec, &id, &index.name, !deleted)
            })
            .await?;
        }
    }
    for table in execution_stage(|| active_table_names(transaction, codec)).await? {
        let schema = execution_stage(|| table_schema(transaction, codec, &table)).await?;
        schema
            .validate_primary_key()
            .map_err(EngineError::InvalidQuery)?;
        if uuid_primary_key(&schema).is_none()
            && !execution_stage(|| indexes_for_table(transaction, codec, &table, None))
                .await?
                .iter()
                .any(|(_, index)| is_primary_key_index(&schema, index))
        {
            return Err(EngineError::InvalidQuery(
                "Table has no unique primary key index",
            ));
        }
    }
    Ok(())
}

async fn delete_dropped_table_dependents<T: WriteTransaction, R: RowCodec>(
    transaction: &mut T,
    codec: &R,
    table: &str,
    table_id: &Uuid,
) -> EngineResult<()> {
    let fields = {
        let rows = codec.scan_row_states(transaction, ENGINE_TABLE_FIELDS_STORAGE);
        pin_mut!(rows);
        let mut ids = Vec::new();
        while let Some(entry) = rows.next().await {
            let (id, value, deleted) = entry?;
            if !deleted && TableFieldRow::try_from(&value)?.table_id == *table_id {
                ids.push(id);
            }
        }
        ids
    };
    for id in fields {
        codec
            .delete_row(transaction, ENGINE_TABLE_FIELDS_STORAGE, &id)
            .await?;
    }
    let table_is_active = match lookup_table_id(transaction, codec, table).await {
        Ok(_) => true,
        Err(EngineError::InvalidQuery("Table not found")) => false,
        Err(error) => return Err(error),
    };
    let rows = {
        let rows = codec.scan_row_states(transaction, table);
        pin_mut!(rows);
        let mut ids = Vec::new();
        while let Some(entry) = rows.next().await {
            let (id, _, deleted) = entry?;
            if !deleted
                && (!table_is_active
                    || codec
                        .row_has_dropped_definition(transaction, table, &id)
                        .await?)
            {
                ids.push(id);
            }
        }
        ids
    };
    for id in rows {
        codec.delete_row(transaction, table, &id).await?;
    }
    Ok(())
}

async fn delete_index_dependents<T: WriteTransaction, R: RowCodec>(
    transaction: &mut T,
    codec: &R,
    index_id: &Uuid,
    name: &str,
    delete_definition: bool,
) -> EngineResult<()> {
    if delete_definition {
        codec
            .delete_row(transaction, ENGINE_INDICES_STORAGE, index_id)
            .await?;
    }
    let fields = {
        let rows = codec.scan_row_states(transaction, ENGINE_INDEX_FIELDS_STORAGE);
        pin_mut!(rows);
        let mut ids = Vec::new();
        while let Some(entry) = rows.next().await {
            let (field_id, field, deleted) = entry?;
            if !deleted && field.values.first().and_then(Value::as_uuid).copied() == Some(*index_id)
            {
                ids.push(field_id);
            }
        }
        ids
    };
    for field in fields {
        codec
            .delete_row(transaction, ENGINE_INDEX_FIELDS_STORAGE, &field)
            .await?;
    }
    drop_inactive_index_storage(transaction, codec, name).await
}

pub async fn drop_inactive_index_storage<T: WriteTransaction, R: RowCodec>(
    transaction: &mut T,
    codec: &R,
    name: &str,
) -> EngineResult<()> {
    if active_index(transaction, codec, name).await?.is_none() {
        let storage = index_storage(name);
        transaction.mark_derived_table(storage);
        transaction.ensure_table(storage).await?;
        transaction.drop_table(storage).await?;
    }
    Ok(())
}

async fn validate_storage_namespace<T: ReadTransaction, R: RowCodec>(
    transaction: &T,
    codec: &R,
) -> EngineResult<()> {
    let mut tables = Vec::new();
    let rows = codec.scan_row_states(transaction, ENGINE_TABLES_STORAGE);
    pin_mut!(rows);
    while let Some(row) = rows.next().await {
        let (_, value, _) = row?;
        let name = TableRow::try_from(&value)?.name;
        if is_reserved_storage(&name) {
            return Err(EngineError::InvalidQuery(
                "Catalog table names are reserved",
            ));
        }
        tables.push(name);
    }
    let rows = codec.scan_row_states(transaction, ENGINE_INDICES_STORAGE);
    pin_mut!(rows);
    while let Some(row) = rows.next().await {
        let (_, value, _) = row?;
        let name = IndexRow::try_from(&value)?.name;
        if is_reserved_storage(&name) || tables.contains(&name) {
            return Err(EngineError::InvalidQuery("Index storage name is reserved"));
        }
    }
    Ok(())
}

pub async fn largest_schema_name_claim<T: ReadTransaction, R: RowCodec>(
    transaction: &T,
    codec: &R,
    storage: &str,
    name: &str,
) -> EngineResult<Option<Uuid>> {
    let rows = codec.scan_row_states(transaction, storage);
    pin_mut!(rows);
    let mut largest = None;
    while let Some(entry) = rows.next().await {
        let (id, value, _) = entry?;
        let row_name = match storage {
            ENGINE_TABLES_STORAGE => TableRow::try_from(&value)?.name,
            ENGINE_INDICES_STORAGE => IndexRow::try_from(&value)?.name,
            _ => return Err(EngineError::custom("Invalid schema name storage")),
        };
        if row_name == name && largest.is_none_or(|largest_id| id > largest_id) {
            largest = Some(id);
        }
    }
    Ok(largest)
}

pub async fn ensure<T: WriteTransaction, R: RowCodec>(
    transaction: &mut T,
    codec: &R,
) -> EngineResult<()> {
    for table in [
        ENGINE_TABLES_STORAGE,
        ENGINE_TABLE_FIELDS_STORAGE,
        ENGINE_INDICES_STORAGE,
        ENGINE_INDEX_FIELDS_STORAGE,
    ] {
        codec.ensure_table(transaction, table).await?;
    }
    Ok(())
}

pub const fn index_storage(name: &str) -> &str {
    name
}

pub async fn lookup_table_id<T: ReadTransaction, R: RowCodec>(
    transaction: &T,
    codec: &R,
    name: &str,
) -> EngineResult<Uuid> {
    read_table_id(transaction, codec, name, |_, _| {}).await
}

pub async fn lookup_table_id_with_rows<T: ReadTransaction, R: RowCodec>(
    transaction: &T,
    codec: &R,
    name: &str,
) -> EngineResult<(Uuid, Vec<(Uuid, Row)>)> {
    let mut rows = Vec::new();
    let id = read_table_id(transaction, codec, name, |id, row| {
        rows.push((id, row.clone()));
    })
    .await?;
    Ok((id, rows))
}

async fn read_table_id<T: ReadTransaction, R: RowCodec>(
    transaction: &T,
    codec: &R,
    name: &str,
    mut observe: impl FnMut(Uuid, &Row) + MaybeSend,
) -> EngineResult<Uuid> {
    let rows = codec.scan_row_states(transaction, ENGINE_TABLES_STORAGE);
    pin_mut!(rows);
    let mut selected = None;
    while let Some(entry) = rows.next().await {
        let (id, value, deleted) = entry?;
        if deleted {
            continue;
        }
        observe(id, &value);
        if TableRow::try_from(&value)?.name != name {
            continue;
        }
        if selected
            .as_ref()
            .is_none_or(|(selected_id, _)| id > *selected_id)
        {
            selected = Some((id, value));
        }
    }
    selected
        .map(|(id, _)| id)
        .ok_or(EngineError::InvalidQuery("Table not found"))
}

pub async fn active_user_row<T: ReadTransaction, R: RowCodec>(
    transaction: &T,
    codec: &R,
    table: &str,
    row: &Uuid,
) -> EngineResult<bool> {
    let _ = row;
    match lookup_table_id(transaction, codec, table).await {
        Ok(_) => Ok(true),
        Err(EngineError::InvalidQuery("Table not found")) => Ok(false),
        Err(error) => Err(error),
    }
}

async fn active_index<T: ReadTransaction, R: RowCodec>(
    transaction: &T,
    codec: &R,
    name: &str,
) -> EngineResult<Option<(Uuid, Row)>> {
    let rows = codec.scan_row_states(transaction, ENGINE_INDICES_STORAGE);
    pin_mut!(rows);
    let mut selected = None;
    while let Some(entry) = rows.next().await {
        let (id, value, deleted) = entry?;
        if deleted || IndexRow::try_from(&value)?.name != name {
            continue;
        }
        if selected
            .as_ref()
            .is_none_or(|(selected_id, _)| id > *selected_id)
        {
            selected = Some((id, value));
        }
    }
    let Some((id, value)) = selected else {
        return Ok(None);
    };
    let index = IndexRow::try_from(&value)?;
    let table = index.table;
    if codec
        .table_definition_was_dropped(transaction, &index.table_id)
        .await?
        || lookup_table_id(transaction, codec, &table).await.is_err()
    {
        return Ok(None);
    }
    Ok(Some((id, value)))
}

pub async fn lookup_table_name<T: ReadTransaction, R: RowCodec>(
    transaction: &T,
    codec: &R,
    name: &str,
) -> EngineResult<String> {
    if catalog_table_for_storage(name).is_none() {
        lookup_table_id(transaction, codec, name).await?;
    }
    Ok(name.to_string())
}

pub async fn columns<T: ReadTransaction, R: RowCodec>(
    transaction: &T,
    codec: &R,
    table: &str,
) -> EngineResult<Vec<(String, ColumnSchema)>> {
    let table_id = lookup_table_id(transaction, codec, table).await?;
    read_columns(transaction, codec, table, table_id, |_, _| {}).await
}

#[allow(
    clippy::too_many_lines,
    reason = "schema observation reconstructs tables and indices in one catalog pass"
)]
pub async fn observe_schema<T: ReadTransaction, R: RowCodec>(
    transaction: &T,
    codec: &R,
    names: &[&str],
    index_names: Option<&[&str]>,
) -> EngineResult<SchemaObservation> {
    let mut states = Vec::new();
    for storage in [
        ENGINE_TABLES_STORAGE,
        ENGINE_TABLE_FIELDS_STORAGE,
        ENGINE_INDICES_STORAGE,
        ENGINE_INDEX_FIELDS_STORAGE,
    ] {
        let rows = codec.scan_row_states(transaction, storage);
        pin_mut!(rows);
        while let Some(row) = rows.next().await {
            let (id, value, deleted) = row?;
            states.push((storage, id, value, deleted));
        }
    }
    let catalog = CatalogSnapshot {
        writes: None,
        dropped: Vec::new(),
        tables: states
            .iter()
            .filter(|(storage, _, _, deleted)| *storage == ENGINE_TABLES_STORAGE && !deleted)
            .map(|(_, id, row, _)| (*id, row.clone()))
            .collect(),
        fields: states
            .iter()
            .filter(|(storage, _, _, deleted)| *storage == ENGINE_TABLE_FIELDS_STORAGE && !deleted)
            .map(|(_, id, row, _)| (*id, row.clone()))
            .collect(),
    };
    let tables = names
        .iter()
        .map(|name| catalog.table_schema(name))
        .collect::<EngineResult<Vec<_>>>()?;
    let mut discovered = Vec::new();
    if index_names.is_none() {
        let mut winners = BTreeMap::new();
        for (storage, id, row, deleted) in &states {
            if *storage != ENGINE_INDICES_STORAGE || *deleted {
                continue;
            }
            let index = IndexRow::try_from(row)?;
            let winner = winners
                .entry(index.name.clone())
                .or_insert_with(|| (*id, index.clone()));
            if *id > winner.0 {
                *winner = (*id, index);
            }
        }
        for (name, (_, winner)) in winners {
            if names.contains(&winner.table.as_str()) {
                discovered.push(name);
            }
        }
    }
    let requested = discovered.iter().map(String::as_str).collect::<Vec<_>>();
    let mut indices = Vec::new();
    for name in index_names.unwrap_or(&requested) {
        let mut selected = None;
        for (storage, id, row, deleted) in &states {
            if *storage != ENGINE_INDICES_STORAGE || *deleted {
                continue;
            }
            let index = IndexRow::try_from(row)?;
            if index.name == *name
                && selected
                    .as_ref()
                    .is_none_or(|(selected_id, _)| id > selected_id)
            {
                selected = Some((*id, index));
            }
        }
        let (id, index) = selected.ok_or(EngineError::InvalidQuery("Index not found"))?;
        if codec
            .table_definition_was_dropped(transaction, &index.table_id)
            .await?
            || catalog.table_id(&index.table).is_err()
        {
            return Err(EngineError::InvalidQuery("Index not found"));
        }
        let table = catalog.table_schema(&index.table)?;
        let mut fields = Vec::new();
        for (storage, _, row, deleted) in &states {
            if *storage != ENGINE_INDEX_FIELDS_STORAGE || *deleted {
                continue;
            }
            let field = IndexFieldRow::try_from(row)?;
            if field.index_id == id {
                fields.push(field);
            }
        }
        fields.sort_by_key(|field| field.position);
        let mut column_indices = Vec::new();
        for index_field in fields {
            let mut active = false;
            for (storage, field_id, row, deleted) in &states {
                if *storage != ENGINE_TABLE_FIELDS_STORAGE
                    || *field_id != index_field.column_id
                    || *deleted
                {
                    continue;
                }
                let TableFieldRow {
                    table: column_table,
                    name: column_name,
                    ..
                } = &TableFieldRow::try_from(row)?;
                if column_table != &index.table || column_name != &index_field.column {
                    continue;
                }
                active = true;
                break;
            }
            if !active {
                return Err(EngineError::InvalidQuery(
                    "Index column identity is inactive",
                ));
            }
            column_indices.push(
                table
                    .columns
                    .iter()
                    .position(|column| column.name == index_field.column)
                    .map(|position| {
                        ColumnSchemaIndex::try_from(position).map_err(EngineError::custom)
                    })
                    .ok_or(EngineError::InvalidQuery("Index column not found"))??,
            );
        }
        indices.push(IndexSchema {
            name: name.to_string(),
            table_name: index.table,
            column_indices,
            unique: index.unique,
        });
    }
    Ok((
        tables,
        indices,
        states
            .into_iter()
            .map(|(storage, id, row, _)| (storage, id, row))
            .collect(),
    ))
}

struct WriteCatalog {
    indices: Vec<(Uuid, Row)>,
    index_fields: Vec<(Uuid, Row)>,
}

pub struct CatalogSnapshot {
    writes: Option<WriteCatalog>,
    dropped: Vec<Uuid>,
    pub tables: Vec<(Uuid, Row)>,
    pub fields: Vec<(Uuid, Row)>,
}

impl CatalogSnapshot {
    pub fn rows(&self, table: &str) -> Option<&[(Uuid, Row)]> {
        let writes = self.writes.as_ref()?;
        match table {
            ENGINE_TABLES_STORAGE => Some(&self.tables),
            ENGINE_TABLE_FIELDS_STORAGE => Some(&self.fields),
            ENGINE_INDICES_STORAGE => Some(&writes.indices),
            ENGINE_INDEX_FIELDS_STORAGE => Some(&writes.index_fields),
            _ => None,
        }
    }

    pub fn dropped(&self, id: &Uuid) -> bool {
        self.dropped.contains(id)
    }

    pub async fn prepare_write<T: ReadTransaction, R: RowCodec>(
        &mut self,
        transaction: &T,
        codec: &R,
    ) -> EngineResult<()> {
        if self.writes.is_none() {
            use futures::TryStreamExt;
            let indices = codec
                .scan_rows(transaction, ENGINE_INDICES_STORAGE, None)
                .try_collect()
                .await?;
            let index_fields = codec
                .scan_rows(transaction, ENGINE_INDEX_FIELDS_STORAGE, None)
                .try_collect()
                .await?;
            self.writes = Some(WriteCatalog {
                indices,
                index_fields,
            });
        }
        Ok(())
    }

    fn table_id(&self, name: &str) -> EngineResult<Uuid> {
        let mut selected = None;
        for (id, row) in &self.tables {
            if TableRow::try_from(row)?.name == name
                && selected.is_none_or(|selected_id| *id > selected_id)
            {
                selected = Some(*id);
            }
        }
        selected.ok_or(EngineError::InvalidQuery("Table not found"))
    }

    pub fn table_schema(&self, name: &str) -> EngineResult<TableSchema> {
        if let Some(table) = catalog_table_for_storage(name) {
            return Ok(table.schema());
        }
        self.user_table_schema(name)
    }

    fn user_table_schema(&self, name: &str) -> EngineResult<TableSchema> {
        let table_id = self.table_id(name)?;
        let fields = self
            .fields
            .iter()
            .map(|(id, row)| Ok((*id, TableFieldRow::try_from(row)?)))
            .collect::<EngineResult<Vec<_>>>()?;
        Ok(TableSchema {
            name: name.to_string(),
            columns: columns_from_fields(name, table_id, fields)
                .into_iter()
                .map(|(_, column)| column)
                .collect(),
        })
    }
}

pub async fn cached_table_schema<'a, T: ReadTransaction, R: RowCodec>(
    transaction: &T,
    codec: &R,
    name: &str,
    catalog: &'a mut Option<CatalogSnapshot>,
) -> EngineResult<(TableSchema, &'a CatalogSnapshot)> {
    let schema = if let Some(catalog) = catalog.as_ref() {
        catalog.user_table_schema(name)?
    } else {
        let mut snapshot = CatalogSnapshot {
            writes: None,
            dropped: Vec::new(),
            tables: Vec::new(),
            fields: Vec::new(),
        };
        let definitions = codec.scan_table_definitions(transaction);
        pin_mut!(definitions);
        while let Some(state) = definitions.next().await {
            let (id, row, deleted, dropped) = state?;
            if dropped {
                snapshot.dropped.push(id);
            }
            if !deleted {
                snapshot.tables.push((id, row));
            }
        }
        let table_id = snapshot.table_id(name)?;
        let (schema, fields) = table_schema_with_fields(transaction, codec, name, table_id).await?;
        snapshot.fields = fields;
        *catalog = Some(snapshot);
        schema
    };
    Ok((
        schema,
        catalog.as_ref().expect("validated catalog was loaded"),
    ))
}

async fn read_columns<T: ReadTransaction, R: RowCodec>(
    transaction: &T,
    codec: &R,
    table: &str,
    table_id: Uuid,
    mut observe: impl FnMut(Uuid, &Row) + MaybeSend,
) -> EngineResult<Vec<(String, ColumnSchema)>> {
    let rows = codec.scan_row_states(transaction, ENGINE_TABLE_FIELDS_STORAGE);
    pin_mut!(rows);
    let mut fields = Vec::new();
    while let Some(row) = rows.next().await {
        let (id, value, deleted) = row?;
        if deleted {
            continue;
        }
        observe(id, &value);
        fields.push((id, TableFieldRow::try_from(&value)?));
    }
    Ok(columns_from_fields(table, table_id, fields))
}

/// Replicas that share a table can each add one column. The greatest identity selects its
/// definition, as for tables and indices.
fn columns_from_fields(
    table: &str,
    table_id: Uuid,
    fields: Vec<(Uuid, TableFieldRow)>,
) -> Vec<(String, ColumnSchema)> {
    let mut selected = BTreeMap::<String, (Uuid, TableFieldRow)>::new();
    for (id, field) in fields {
        if field.table_id == table_id
            && field.table == table
            && selected
                .get(&field.name)
                .is_none_or(|(selected_id, _)| id > *selected_id)
        {
            selected.insert(field.name.clone(), (id, field));
        }
    }
    let mut result = Vec::with_capacity(selected.len());
    for (_, field) in selected.into_values() {
        let column = ColumnSchema {
            name: field.name.clone(),
            r#type: field.r#type,
            default: field.default,
            primary_key: field.primary_key,
        };
        result.push((field.position, field.name, column));
    }
    result.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    result
        .into_iter()
        .map(|(_, name, schema)| (name, schema))
        .collect()
}

pub async fn column_id<T: ReadTransaction, R: RowCodec>(
    transaction: &T,
    codec: &R,
    table: &str,
    name: &str,
) -> EngineResult<Uuid> {
    let table_id = lookup_table_id(transaction, codec, table).await?;
    let rows = codec.scan_row_states(transaction, ENGINE_TABLE_FIELDS_STORAGE);
    pin_mut!(rows);
    let mut selected = None;
    while let Some(entry) = rows.next().await {
        let (id, value, deleted) = entry?;
        if deleted {
            continue;
        }
        let field = TableFieldRow::try_from(&value)?;
        if field.table_id != table_id || field.name != name {
            continue;
        }
        if selected.is_none_or(|selected_id| id > selected_id) {
            selected = Some(id);
        }
    }
    selected.ok_or(EngineError::InvalidQuery("Index column not found"))
}

pub async fn table_schema<T: ReadTransaction, R: RowCodec>(
    transaction: &T,
    codec: &R,
    name: &str,
) -> EngineResult<TableSchema> {
    table_schema_for(transaction, codec, name, name.to_string()).await
}

pub async fn table_schema_with_fields<T: ReadTransaction, R: RowCodec>(
    transaction: &T,
    codec: &R,
    name: &str,
    table_id: Uuid,
) -> EngineResult<(TableSchema, Vec<(Uuid, Row)>)> {
    let mut fields = Vec::new();
    let columns = read_columns(transaction, codec, name, table_id, |id, row| {
        fields.push((id, row.clone()));
    })
    .await?;
    Ok((
        TableSchema {
            name: name.to_string(),
            columns: columns.into_iter().map(|(_, column)| column).collect(),
        },
        fields,
    ))
}

pub async fn table_schema_for<T: ReadTransaction, R: RowCodec>(
    transaction: &T,
    codec: &R,
    table: &str,
    name: String,
) -> EngineResult<TableSchema> {
    if let Some(table) = catalog_table_for_storage(table) {
        return Ok(table.schema());
    }
    Ok(TableSchema {
        name,
        columns: execution_stage(|| columns(transaction, codec, table))
            .await?
            .into_iter()
            .map(|(_, column)| column)
            .collect(),
    })
}

async fn column_reference_is_active<T: ReadTransaction, R: RowCodec>(
    transaction: &T,
    codec: &R,
    table: &str,
    name: &str,
    id: Uuid,
) -> EngineResult<bool> {
    let Some(value) = codec
        .get_row(transaction, ENGINE_TABLE_FIELDS_STORAGE, &id)
        .await?
    else {
        return Ok(false);
    };
    let field = TableFieldRow::try_from(&value)?;
    Ok(field.table == table && field.name == name)
}

pub async fn index_schema<T: ReadTransaction, R: RowCodec>(
    transaction: &T,
    codec: &R,
    name: &str,
    validated_schema: Option<&TableSchema>,
) -> EngineResult<Option<(Uuid, IndexSchema)>> {
    let Some((id, value)) = active_index(transaction, codec, name).await? else {
        return Ok(None);
    };
    let schema = index_schema_for(transaction, codec, name, id, value, validated_schema).await?;
    Ok(Some((id, schema)))
}

async fn index_schema_for<T: ReadTransaction, R: RowCodec>(
    transaction: &T,
    codec: &R,
    name: &str,
    id: Uuid,
    value: Row,
    validated_schema: Option<&TableSchema>,
) -> EngineResult<IndexSchema> {
    let index = IndexRow::try_from(&value)?;
    let table = index.table;
    let unique = index.unique;
    let rows = codec.scan_row_states(transaction, ENGINE_INDEX_FIELDS_STORAGE);
    pin_mut!(rows);
    let mut fields = Vec::new();
    while let Some(row) = rows.next().await {
        let (_, value, deleted) = row?;
        if deleted {
            continue;
        }
        let field = IndexFieldRow::try_from(&value)?;
        if id != field.index_id {
            continue;
        }
        fields.push((field.position, field));
    }
    fields.sort_by_key(|(position, _)| *position);
    let mut active_fields = Vec::new();
    for (position, field) in fields {
        let column = field.column;
        let referenced_column_id = field.column_id;
        if !column_reference_is_active(transaction, codec, &table, &column, referenced_column_id)
            .await?
        {
            return Err(EngineError::InvalidQuery(
                "Index column identity is inactive",
            ));
        }
        active_fields.push((position, column));
    }
    let schema_columns: Cow<'_, [ColumnSchema]> =
        match validated_schema.filter(|schema| schema.name == table) {
            Some(schema) => Cow::Borrowed(schema.columns.as_slice()),
            None => Cow::Owned(
                columns(transaction, codec, &table)
                    .await?
                    .into_iter()
                    .map(|(_, column)| column)
                    .collect(),
            ),
        };
    let column_indices = active_fields
        .into_iter()
        .map(|(_, column)| {
            schema_columns
                .iter()
                .position(|schema_column| schema_column.name == column)
                .map(|position| ColumnSchemaIndex::try_from(position).map_err(EngineError::custom))
                .ok_or(EngineError::InvalidQuery("Index column not found"))?
        })
        .collect::<EngineResult<Vec<_>>>()?;
    Ok(IndexSchema {
        name: name.into(),
        table_name: table,
        column_indices,
        unique,
    })
}

/// Lists the active table names in the supplied transaction.
///
/// # Errors
///
/// Returns an error if the catalog cannot be read or decoded.
pub async fn active_table_names<T: ReadTransaction, R: RowCodec>(
    transaction: &T,
    codec: &R,
) -> EngineResult<Vec<String>> {
    let rows = codec.scan_row_states(transaction, ENGINE_TABLES_STORAGE);
    pin_mut!(rows);
    let mut result = Vec::new();
    while let Some(row) = rows.next().await {
        let (_, value, deleted) = row?;
        let name = TableRow::try_from(&value)?.name;
        if !deleted {
            result.push(name);
        }
    }
    result.sort();
    result.dedup();
    Ok(result)
}

#[cfg(test)]
mod identity_tests {
    use uuid::Uuid;

    use super::{ENGINE_TABLES_STORAGE, validate_row_id};

    #[test]
    fn user_and_catalog_row_ids_have_explicit_version_and_variant_contracts() {
        for version in 0..16 {
            for variant in [0, 0x80, 0xc0, 0xe0] {
                let mut bytes = [1; 16];
                bytes[6] = version << 4;
                bytes[8] = variant;
                let id = Uuid::from_bytes(bytes);
                assert_eq!(
                    validate_row_id("user_rows", &id).is_ok(),
                    variant == 0x80 && version == 7
                );
                assert_eq!(
                    validate_row_id(ENGINE_TABLES_STORAGE, &id).is_ok(),
                    variant == 0x80 && version == 7
                );
            }
        }
        assert!(validate_row_id("user_rows", &Uuid::nil()).is_err());
        assert!(validate_row_id("user_rows", &Uuid::max()).is_err());
    }
}
