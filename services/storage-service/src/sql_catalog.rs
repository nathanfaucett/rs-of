use std::io;

use of_model::{id::Id, storage::database_resource::DatabaseResource};
use ofdb_sql::{Client, QueryParams, Transaction, Value, decode};

use super::{Catalog, CatalogRecord};
use crate::{
    ResourceOwner,
    persistence::{error, run},
};

#[allow(
    clippy::significant_drop_tightening,
    reason = "Transaction::commit consumes and drops the transaction"
)]
pub fn edit<R: Send>(
    client: &Client,
    table: &str,
    owner: &str,
    application: Id,
    write: bool,
    edit: impl FnOnce(&mut Catalog) -> io::Result<R> + Send,
) -> io::Result<R> {
    run(async move {
        let scope = [Value::Text(owner.to_owned()), Value::Uuid(application)];
        let mut transaction = client.transaction().await.map_err(error)?;
        let rows = transaction
            .execute_sql(
                &format!("SELECT resource_id, name, initializing, deleted FROM {table} WHERE owner_subject = $1 AND application_id = $2 ORDER BY id DESC"),
                Some(&QueryParams::Positional(scope.to_vec())),
            )
            .await
            .map_err(error)?;
        let mut catalog = Catalog::default();
        for row in &rows[0].rows {
            let id = decode(&row.values[0], "resource_id").map_err(error)?;
            let name = decode(&row.values[1], "name").map_err(error)?;
            let initializing: bool = decode(&row.values[2], "initializing").map_err(error)?;
            let deleted: bool = decode(&row.values[3], "deleted").map_err(error)?;
            // Independent registrations have different Logical Row IDs. Keep all of
            // them visible so deletion is absorbing and cannot be shadowed by a new row.
            let record = catalog.records.entry(id).or_insert_with(|| CatalogRecord {
                resource: DatabaseResource { id, name: None },
                deleted: false,
                initializing: true,
            });
            if record.resource.name.is_none() {
                record.resource.name = name;
            }
            record.initializing &= initializing;
            record.deleted |= deleted;
        }
        if !write {
            drop(transaction);
            return edit(&mut catalog);
        }
        let before = catalog.records.clone();
        let result = edit(&mut catalog)?;
        for (id, record) in &catalog.records {
            persist(&mut transaction, table, &scope, record, before.get(id)).await?;
        }
        transaction.commit().await.map_err(error)?;
        Ok(result)
    })
}

/// Removes the live records of one identity. Tombstones stay.
pub fn forget(
    client: &Client,
    table: &str,
    owner: &str,
    application: Id,
    id: Id,
) -> io::Result<()> {
    run(async {
        client
            .execute_sql(
                &format!(
                    "DELETE FROM {table} WHERE owner_subject = $1 AND application_id = $2 AND resource_id = $3 AND deleted = FALSE"
                ),
                Some(&QueryParams::Positional(vec![
                    Value::Text(owner.to_owned()),
                    Value::Uuid(application),
                    Value::Uuid(id),
                ])),
            )
            .await
            .map_err(error)?;
        Ok(())
    })
}

async fn persist(
    transaction: &mut Transaction,
    table: &str,
    scope: &[Value; 2],
    record: &CatalogRecord,
    before: Option<&CatalogRecord>,
) -> io::Result<()> {
    let mut params = scope.to_vec();
    params.push(Value::Uuid(record.resource.id));
    let sql = match before {
        None => {
            params.extend([
                record
                    .resource
                    .name
                    .clone()
                    .map_or(Value::Null, Value::Text),
                Value::Bool(record.initializing),
                Value::Bool(record.deleted),
            ]);
            format!(
                "INSERT INTO {table} (owner_subject, application_id, resource_id, name, initializing, deleted) VALUES ($1, $2, $3, $4, $5, $6)"
            )
        }
        Some(before) if !before.deleted && record.deleted => {
            format!(
                "UPDATE {table} SET deleted = TRUE WHERE owner_subject = $1 AND application_id = $2 AND resource_id = $3"
            )
        }
        Some(before) if before.initializing && !record.initializing => {
            format!(
                "UPDATE {table} SET initializing = FALSE WHERE owner_subject = $1 AND application_id = $2 AND resource_id = $3"
            )
        }
        Some(_) => return Ok(()),
    };
    transaction
        .execute_sql(&sql, Some(&QueryParams::Positional(params)))
        .await
        .map_err(error)?;
    Ok(())
}

pub fn owner_scope(client: &Client, table: &str, id: Id) -> io::Result<Option<ResourceOwner>> {
    run(async {
        let results = client
            .execute_sql(
                &format!(
                    "SELECT owner_subject, application_id FROM {table} WHERE resource_id = $1"
                ),
                Some(&QueryParams::Positional(vec![Value::Uuid(id)])),
            )
            .await
            .map_err(error)?;
        let mut owner = None;
        for row in &results[0].rows {
            let candidate = ResourceOwner {
                user_sub: decode(&row.values[0], "owner_subject").map_err(error)?,
                application_id: decode(&row.values[1], "application_id").map_err(error)?,
            };
            if owner.as_ref().is_some_and(|owner| owner != &candidate) {
                return Ok(None);
            }
            owner = Some(candidate);
        }
        Ok(owner)
    })
}
