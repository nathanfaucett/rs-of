use std::{fs, io, path::PathBuf};

use of_model::{
    id::Id,
    server::storage::selection::SqlSelection,
    storage::{database_resource::DatabaseId, namespace::StorageNamespace},
};
use ofdb_sql::{Client, Database, QueryParams, Value, decode};
use tokio::sync::watch;

use crate::persistence::{error, run};

const SCHEMA_SQL: &str = include_str!("selection_catalog_schema.sql");

pub struct SelectionCatalog {
    client: Client,
    changes: watch::Sender<()>,
}

impl std::fmt::Debug for SelectionCatalog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SelectionCatalog").finish_non_exhaustive()
    }
}

impl SelectionCatalog {
    pub(crate) fn new(path: PathBuf) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let database = Database::open(path).map_err(error)?;
        Self::with_client(database.client())
    }

    pub(crate) fn with_client(client: Client) -> io::Result<Self> {
        run(async {
            db::ofdb::initialize(&client, SCHEMA_SQL)
                .await
                .map_err(error)
        })?;
        Ok(Self {
            client,
            changes: watch::channel(()).0,
        })
    }

    pub fn changes(&self) -> watch::Receiver<()> {
        self.changes.subscribe()
    }

    pub fn list<S: StorageNamespace>(
        &self,
        device_id: Id,
        scope: &S,
    ) -> io::Result<Vec<SqlSelection>> {
        validate(device_id, scope)?;
        let client = self.client.clone();
        let owner = scope.user_sub().to_owned();
        let application = scope.application_id();
        run(async move {
            let rows = client
                .execute_sql(
                    "SELECT device_id, owner_subject, application_id, resource_id FROM storage_sql_selections WHERE device_id = $1 AND owner_subject = $2 AND application_id = $3 AND selected = TRUE ORDER BY resource_id",
                    Some(&QueryParams::Positional(vec![
                        Value::Uuid(device_id),
                        Value::Text(owner),
                        Value::Uuid(application),
                    ])),
                )
                .await
                .map_err(error)?;
            rows[0]
                .rows
                .iter()
                .map(|row| {
                    let device_id = decode(&row.values[0], "device_id").map_err(error)?;
                    let user_id = decode::<String>(&row.values[1], "owner_subject")
                        .map_err(error)?
                        .parse()
                        .map_err(error)?;
                    let application_id = decode(&row.values[2], "application_id").map_err(error)?;
                    let resource_id = decode(&row.values[3], "resource_id").map_err(error)?;
                    Ok(SqlSelection {
                        device_id,
                        user_id,
                        application_id,
                        resource_id,
                    })
                })
                .collect::<io::Result<Vec<_>>>()
        })
    }

    pub fn list_device(&self, device_id: Id) -> io::Result<Vec<SqlSelection>> {
        if device_id.is_nil() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid Device ID",
            ));
        }
        let client = self.client.clone();
        run(async move {
            let rows = client
                .execute_sql(
                    "SELECT device_id, owner_subject, application_id, resource_id FROM storage_sql_selections WHERE device_id = $1 AND selected = TRUE ORDER BY owner_subject, application_id, resource_id",
                    Some(&QueryParams::Positional(vec![Value::Uuid(device_id)])),
                )
                .await
                .map_err(error)?;
            rows[0]
                .rows
                .iter()
                .map(|row| {
                    let device_id = decode(&row.values[0], "device_id").map_err(error)?;
                    let user_id = decode::<String>(&row.values[1], "owner_subject")
                        .map_err(error)?
                        .parse()
                        .map_err(error)?;
                    let application_id = decode(&row.values[2], "application_id").map_err(error)?;
                    let resource_id = decode(&row.values[3], "resource_id").map_err(error)?;
                    Ok(SqlSelection {
                        device_id,
                        user_id,
                        application_id,
                        resource_id,
                    })
                })
                .collect::<io::Result<Vec<_>>>()
        })
    }

    pub fn set<S: StorageNamespace>(
        &self,
        device_id: Id,
        scope: &S,
        resource_id: DatabaseId,
        selected: bool,
    ) -> io::Result<bool> {
        validate(device_id, scope)?;
        let owner = scope.user_sub().to_owned();
        let application = scope.application_id();
        let client = self.client.clone();
        let changed = run(async move {
            let mut transaction = client.transaction().await.map_err(error)?;
            let rows = transaction
                .execute_sql(
                    "SELECT selected FROM storage_sql_selections WHERE device_id = $1 AND owner_subject = $2 AND application_id = $3 AND resource_id = $4",
                    Some(&QueryParams::Positional(vec![
                        Value::Uuid(device_id),
                        Value::Text(owner.clone()),
                        Value::Uuid(application),
                        Value::Uuid(resource_id),
                    ])),
                )
                .await
                .map_err(error)?;
            let current: Option<bool> = rows[0]
                .rows
                .first()
                .map(|row| decode(&row.values[0], "selected").map_err(error))
                .transpose()?;
            match current {
                Some(current) if current == selected => {
                    drop(transaction);
                    Ok(false)
                }
                Some(_) => {
                    transaction
                        .execute_sql(
                            "UPDATE storage_sql_selections SET selected = $1 WHERE device_id = $2 AND owner_subject = $3 AND application_id = $4 AND resource_id = $5",
                            Some(&QueryParams::Positional(vec![
                                Value::Bool(selected),
                                Value::Uuid(device_id),
                                Value::Text(owner),
                                Value::Uuid(application),
                                Value::Uuid(resource_id),
                            ])),
                        )
                        .await
                        .map_err(error)?;
                    transaction.commit().await.map_err(error)?;
                    Ok(true)
                }
                None if selected => {
                    transaction
                        .execute_sql(
                            "INSERT INTO storage_sql_selections (device_id, owner_subject, application_id, resource_id, selected) VALUES ($1, $2, $3, $4, TRUE)",
                            Some(&QueryParams::Positional(vec![
                                Value::Uuid(device_id),
                                Value::Text(owner),
                                Value::Uuid(application),
                                Value::Uuid(resource_id),
                            ])),
                        )
                        .await
                        .map_err(error)?;
                    transaction.commit().await.map_err(error)?;
                    Ok(true)
                }
                None => {
                    drop(transaction);
                    Ok(false)
                }
            }
        })?;
        if changed {
            self.changes.send_replace(());
        }
        Ok(changed)
    }
}

fn validate(device_id: Id, scope: &impl StorageNamespace) -> io::Result<()> {
    if device_id.is_nil()
        || scope.application_id().is_nil()
        || scope.user_sub().parse::<Id>().is_err()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid SQL Selection namespace or Device ID",
        ));
    }
    Ok(())
}
