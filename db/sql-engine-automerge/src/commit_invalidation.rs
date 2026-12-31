use std::collections::{BTreeMap, BTreeSet};

use btree::{ChangeWork, StorageInvalidation};
use btree_automerge::{DocumentChangeKey, DocumentType};
use engine::{Engine, EngineResult, Kernel, Uuid, catalog_table_for_storage};

use crate::AutomergeRowCodec;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SqlInvalidation {
    All,
    Table(String),
    Row { table: String, row: Uuid },
}

/// Maps committed physical changes to SQL invalidations.
///
/// Catalog changes require dependency reconciliation; unknown user-table keys require a table
/// scan. Derived indexes are not replicated identities. Select work before calling this or
/// opening export snapshots.
///
/// # Errors
///
/// Returns an error for storage or catalog failure.
pub async fn committed_invalidations<K: Kernel>(
    engine: &Engine<K, AutomergeRowCodec>,
    work: &ChangeWork,
) -> EngineResult<Vec<SqlInvalidation>> {
    let mut result = BTreeSet::new();
    let mut tables = BTreeMap::new();
    for invalidation in work.invalidations() {
        let table = match invalidation {
            StorageInvalidation::All => return Ok(vec![SqlInvalidation::All]),
            StorageInvalidation::Table(table) | StorageInvalidation::Key { table, .. } => table,
        };
        if engine::is_local_metadata_storage(table) {
            continue;
        }
        if catalog_table_for_storage(table).is_some() {
            return Ok(vec![SqlInvalidation::All]);
        }
        if !tables.contains_key(table) {
            let is_table = engine.table_schema(table).await.is_ok();
            if !is_table && engine.index_schema(table).await.is_err() {
                return Ok(vec![SqlInvalidation::All]);
            }
            tables.insert(table.clone(), is_table);
        }
        if !tables[table] {
            continue;
        }
        let row = match invalidation {
            StorageInvalidation::Key { key, .. } => {
                if key.len() == 16 {
                    Uuid::from_slice(key)
                        .ok()
                        .filter(|row| engine::validate_row_id(table, row).is_ok())
                } else {
                    match DocumentChangeKey::decode_ordered(key) {
                        Ok(decoded) => match decoded.r#type() {
                            DocumentType::Summary => Uuid::from_slice(decoded.id())
                                .ok()
                                .filter(|row| engine::validate_row_id(table, row).is_ok()),
                            DocumentType::Snapshot | DocumentType::Incremental => continue,
                        },
                        Err(_) => None,
                    }
                }
            }
            _ => None,
        };
        result.insert(row.map_or_else(
            || SqlInvalidation::Table(table.clone()),
            |row| SqlInvalidation::Row {
                table: table.clone(),
                row,
            },
        ));
    }
    let broad_tables = result
        .iter()
        .filter_map(|invalidation| match invalidation {
            SqlInvalidation::Table(table) => Some(table.clone()),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    result.retain(|invalidation| match invalidation {
        SqlInvalidation::Row { table, .. } => !broad_tables.contains(table),
        _ => true,
    });
    Ok(result.into_iter().collect())
}
