use std::{io, sync::Arc};

use of_model::id::Id;
use ofdb_sql::{
    Database, SessionConfig, SyncCandidateView, SyncError, SyncResult, SyncRole, SyncTransport,
    Value,
};

/// Checked exchange of Management policy history. This adapter does not expose its database.
#[derive(Clone, Debug)]
pub struct ManagementHistory {
    database: Arc<Database>,
}

impl ManagementHistory {
    #[must_use]
    pub const fn new(database: Arc<Database>) -> Self {
        Self { database }
    }

    /// Checks the public schema before admitting a peer.
    ///
    /// # Errors
    ///
    /// Returns an error if a reviewed table is missing or has unreviewed columns.
    pub async fn validate_schema(&self) -> io::Result<()> {
        let client = self.database.client();
        for table in TABLES {
            let name = table.name();
            let columns = table.columns();
            if !client
                .execute_sql(&format!("SELECT * FROM {name} LIMIT 0"), None)
                .await
                .ok()
                .and_then(|mut results| results.pop())
                .is_some_and(|result| {
                    result.columns.len() == columns.len()
                        && result
                            .columns
                            .iter()
                            .all(|column| columns.contains(&column.name.as_str()))
                })
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("unreviewed security schema: {name}"),
                ));
            }
        }
        Ok(())
    }

    /// Exchanges reviewed Management policy history. `check` must recheck peer admission before apply.
    ///
    /// # Errors
    ///
    /// Returns an error for an unreviewed schema, rejected history, or failed exchange.
    pub async fn exchange<T, Q, U>(
        &self,
        transport: &mut T,
        role: SyncRole,
        check: Q,
    ) -> Result<SyncResult, SyncError<io::Error>>
    where
        T: SyncTransport<Error = io::Error> + Send,
        Q: FnMut() -> U + Send,
        U: Future<Output = Result<(), String>> + Send,
    {
        self.validate_schema()
            .await
            .map_err(|error| SyncError::Protocol(error.to_string()))?;
        let tables: Vec<_> = TABLES
            .iter()
            .copied()
            .map(PublicSecurityTable::name)
            .collect();
        self.database
            .exchange_history(
                transport,
                &SessionConfig::default(),
                role,
                &tables,
                |table, column, value| {
                    let public = TABLES
                        .iter()
                        .find(|entry| entry.name() == table)
                        .ok_or_else(|| format!("unknown Management policy table: {table}"))?;
                    if !public.columns().contains(&column) {
                        return Err(format!(
                            "unknown Management policy column: {table}.{column}"
                        ));
                    }
                    if !public.permits_historical_value(column, value) {
                        return Err(format!("invalid Management policy value: {table}.{column}"));
                    }
                    Ok(())
                },
                validate_candidate,
                check,
            )
            .await
    }
}

#[derive(Clone, Copy)]
enum PublicSecurityTable {
    Roles,
    Permissions,
    RolePermissions,
    ApplicationUserRoles,
    AdministratorProvisioning,
}

const TABLES: &[PublicSecurityTable] = &[
    PublicSecurityTable::Roles,
    PublicSecurityTable::Permissions,
    PublicSecurityTable::RolePermissions,
    PublicSecurityTable::ApplicationUserRoles,
    PublicSecurityTable::AdministratorProvisioning,
];

impl PublicSecurityTable {
    const fn name(self) -> &'static str {
        match self {
            Self::Roles => "roles",
            Self::Permissions => "permissions",
            Self::RolePermissions => "role_permissions",
            Self::ApplicationUserRoles => "application_user_roles",
            Self::AdministratorProvisioning => "administrator_provisioning",
        }
    }

    const fn columns(self) -> &'static [&'static str] {
        match self {
            Self::Roles | Self::Permissions => &[
                "id",
                "application_id",
                "name",
                "description",
                "created_at",
                "updated_at",
            ],
            Self::AdministratorProvisioning => &["name", "user_id", "actions"],
            Self::RolePermissions => &[
                "id",
                "role_id",
                "permission_id",
                "revoked_at",
                "created_at",
                "updated_at",
            ],
            Self::ApplicationUserRoles => &[
                "id",
                "user_id",
                "application_id",
                "role_id",
                "revoked_at",
                "created_at",
                "updated_at",
            ],
        }
    }

    fn permits_historical_value(self, column: &str, value: &Value) -> bool {
        if !self.columns().contains(&column) {
            return false;
        }
        if matches!(value, Value::Null) {
            return true;
        }
        match column {
            "id" | "application_id" | "user_id" | "role_id" | "permission_id" => {
                let id = match value {
                    Value::Uuid(id) => *id,
                    Value::Text(text) => {
                        let Ok(id) = Id::parse_str(text) else {
                            return false;
                        };
                        id
                    }
                    _ => return false,
                };
                (column == "application_id" || !id.is_nil())
                    && (!matches!(column, "id" | "role_id" | "permission_id")
                        || id.get_version_num() == 7)
            }
            "created_at" | "updated_at" | "revoked_at" => matches!(value, Value::Integer(_)),
            _ => matches!(value, Value::Text(_) | Value::Uuid(_)),
        }
    }
}

fn validate_candidate(view: &SyncCandidateView) -> Result<(), String> {
    for table in &view.tables {
        let public = TABLES
            .iter()
            .find(|public| public.name() == table.name)
            .ok_or_else(invalid)?;
        if table.columns.len() != public.columns().len()
            || table
                .columns
                .iter()
                .any(|column| !public.columns().contains(&column.as_str()))
        {
            return Err(invalid());
        }
        for row in &table.rows {
            if row.deleted {
                continue;
            }
            if row.row.values.len() != table.columns.len() {
                return Err(invalid());
            }
            for (column, value) in table.columns.iter().zip(&row.row.values) {
                if !public.permits_historical_value(column, value) {
                    return Err(format!(
                        "invalid public security historical value: {}.{column}",
                        table.name
                    ));
                }
            }
            for (column, values) in &row.conflicts {
                if values
                    .iter()
                    .any(|value| !public.permits_historical_value(column, value))
                {
                    return Err("invalid public security historical value".into());
                }
            }
        }
    }
    Ok(())
}

fn invalid() -> String {
    "invalid public security candidate".into()
}
