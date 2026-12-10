use std::{fmt, fs, io, path::PathBuf};

use of_model::{
    id::Id,
    server::storage::selection::Selection,
    storage::{namespace::StorageNamespace, resource_catalog::ResourceKind},
};
use db::ofdb::initialize;
use ofdb_sql::{Client, Database, QueryParams, Value, decode};
use tokio::sync::watch;

use crate::persistence::{error, run};

const SCHEMA_SQL: &str = include_str!("selection_catalog_schema.sql");
const SELECTABLE_KINDS: [ResourceKind; 3] = [
    ResourceKind::Sql,
    ResourceKind::Kv,
    ResourceKind::FileSystem,
];

pub struct SelectionCatalog {
    client: Client,
    changes: watch::Sender<()>,
}

impl fmt::Debug for SelectionCatalog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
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
            initialize(&client, SCHEMA_SQL)
                .await
                .map_err(error)
        })?;
        Ok(Self {
            client,
            changes: watch::channel(()).0,
        })
    }

    #[must_use]
    pub fn changes(&self) -> watch::Receiver<()> {
        self.changes.subscribe()
    }

    /// Returns all selections for a device and scope.
    ///
    /// # Errors
    /// Returns an error if validation fails or the underlying storage fails.
    pub fn list<S: StorageNamespace>(
        &self,
        device_id: Id,
        scope: &S,
    ) -> io::Result<Vec<Selection>> {
        validate(device_id, scope)?;
        let mut selections = Vec::new();
        for kind in SELECTABLE_KINDS {
            selections.extend(self.list_kind(device_id, scope, kind)?);
        }
        Ok(selections)
    }

    /// Returns all selections for a device.
    ///
    /// # Errors
    /// Returns an error if the device ID is nil or the underlying storage fails.
    pub fn list_device(&self, device_id: Id) -> io::Result<Vec<Selection>> {
        if device_id.is_nil() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid Device ID",
            ));
        }
        let mut selections = Vec::new();
        for kind in SELECTABLE_KINDS {
            selections.extend(self.list_device_kind(device_id, kind)?);
        }
        Ok(selections)
    }

    /// Sets or unsets a selection for a device.
    ///
    /// # Errors
    /// Returns an error if validation fails, the resource ID is nil, or the underlying storage fails.
    pub fn set<S: StorageNamespace>(
        &self,
        device_id: Id,
        scope: &S,
        resource_kind: ResourceKind,
        resource_id: Id,
        selected: bool,
    ) -> io::Result<bool> {
        validate(device_id, scope)?;
        if resource_id.is_nil() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid Selection Resource ID",
            ));
        }
        let table = selection_table(resource_kind);
        let owner = scope.user_sub().to_owned();
        let application = scope.application_id();
        let client = self.client.clone();
        let changed = run(async move {
            let mut transaction = client.transaction().await.map_err(error)?;
            let rows = transaction
                .execute_sql(
                    &format!("SELECT selected FROM {table} WHERE device_id = $1 AND owner_subject = $2 AND application_id = $3 AND resource_id = $4"),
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
                            &format!("UPDATE {table} SET selected = $1 WHERE device_id = $2 AND owner_subject = $3 AND application_id = $4 AND resource_id = $5"),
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
                            &format!("INSERT INTO {table} (device_id, owner_subject, application_id, resource_id, selected) VALUES ($1, $2, $3, $4, TRUE)"),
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

    fn list_kind<S: StorageNamespace>(
        &self,
        device_id: Id,
        scope: &S,
        resource_kind: ResourceKind,
    ) -> io::Result<Vec<Selection>> {
        let table = selection_table(resource_kind);
        let client = self.client.clone();
        let owner = scope.user_sub().to_owned();
        let application = scope.application_id();
        run(async move {
            let rows = client
                .execute_sql(
                    &format!("SELECT device_id, owner_subject, application_id, resource_id FROM {table} WHERE device_id = $1 AND owner_subject = $2 AND application_id = $3 AND selected = TRUE ORDER BY resource_id"),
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
                .map(|row| decode_selection(&row.values, resource_kind))
                .collect()
        })
    }

    fn list_device_kind(
        &self,
        device_id: Id,
        resource_kind: ResourceKind,
    ) -> io::Result<Vec<Selection>> {
        let table = selection_table(resource_kind);
        let client = self.client.clone();
        run(async move {
            let rows = client
                .execute_sql(
                    &format!("SELECT device_id, owner_subject, application_id, resource_id FROM {table} WHERE device_id = $1 AND selected = TRUE ORDER BY owner_subject, application_id, resource_id"),
                    Some(&QueryParams::Positional(vec![Value::Uuid(device_id)])),
                )
                .await
                .map_err(error)?;
            rows[0]
                .rows
                .iter()
                .map(|row| decode_selection(&row.values, resource_kind))
                .collect()
        })
    }
}

fn decode_selection(values: &[Value], resource_kind: ResourceKind) -> io::Result<Selection> {
    let device_id = decode(&values[0], "device_id").map_err(error)?;
    let user_id = decode::<String>(&values[1], "owner_subject")
        .map_err(error)?
        .parse()
        .map_err(error)?;
    let application_id = decode(&values[2], "application_id").map_err(error)?;
    let resource_id = decode(&values[3], "resource_id").map_err(error)?;
    Ok(Selection {
        device_id,
        user_id,
        application_id,
        resource_kind,
        resource_id,
    })
}

const fn selection_table(resource_kind: ResourceKind) -> &'static str {
    match resource_kind {
        ResourceKind::Sql => "storage_sql_selections",
        ResourceKind::Kv => "storage_kv_selections",
        ResourceKind::FileSystem => "storage_filesystem_selections",
    }
}

fn validate(device_id: Id, scope: &impl StorageNamespace) -> io::Result<()> {
    if device_id.is_nil()
        || scope.application_id().is_nil()
        || scope.user_sub().parse::<Id>().is_err()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid Selection namespace or Device ID",
        ));
    }
    Ok(())
}
