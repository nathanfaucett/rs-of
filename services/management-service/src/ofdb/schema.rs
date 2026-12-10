use db::ofdb::initialize;

const SCHEMA_SQL: &str = include_str!("schema.sql");

/// Initializes or validates only the Management schema.
///
/// # Errors
/// Returns an error if the current schema is invalid or retained Management state is incompatible.
pub async fn up(client: &ofdb_sql::Client) -> Result<(), ofdb_sql::QueryError> {
    initialize(client, SCHEMA_SQL).await
}

/// Management-owned conflict checks for policy repositories.
pub mod validators {
    use ofdb_sql::{Client, QueryError, Row, Uuid, Value};

    /// Management tables whose rows can affect policy decisions.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum SecurityTable {
        Permission,
        Role,
        RolePermission,
        UserRole,
    }

    impl SecurityTable {
        #[must_use]
        pub const fn name(self) -> &'static str {
            match self {
                Self::Permission => "permissions",
                Self::Role => "roles",
                Self::RolePermission => "role_permissions",
                Self::UserRole => "application_user_roles",
            }
        }
    }

    /// A reference to a Management row whose conflict state must be checked.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct SecurityRow {
        pub table: SecurityTable,
        pub id: Uuid,
    }

    impl SecurityRow {
        #[must_use]
        pub const fn new(table: SecurityTable, id: Uuid) -> Self {
            Self { table, id }
        }

        #[must_use]
        pub fn key(&self) -> Row {
            Row::new(vec![Value::Uuid(self.id)])
        }
    }

    /// Checks that the given Management rows have no unresolved conflicts.
    ///
    /// # Errors
    /// Returns `QueryError` if conflict inspection fails.
    pub async fn allows_authorization(
        client: &Client,
        rows: &[SecurityRow],
    ) -> Result<bool, QueryError> {
        for group in rows.chunk_by(|left, right| left.table == right.table) {
            let table = group[0].table;
            let keys = group.iter().map(SecurityRow::key).collect::<Vec<_>>();
            if client
                .row_conflicts_batch(table.name(), &keys)
                .await?
                .iter()
                .any(|conflicts| !conflicts.is_empty())
            {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::up;
    use ofdb_sql::Database;

    #[tokio::test]
    async fn initializes_management_tables_only_and_is_idempotent() {
        let database = Database::in_memory();
        let client = database.client();

        up(&client).await.expect("Management schema");
        up(&client).await.expect("idempotent Management schema");

        for table in [
            "roles",
            "permissions",
            "administrator_provisioning",
            "role_permissions",
            "application_user_roles",
        ] {
            client
                .execute_sql(&format!("SELECT * FROM {table} LIMIT 0"), None)
                .await
                .expect("Management-owned table");
        }
        for other_owner_table in ["users", "clients", "devices", "databases", "kv_databases"] {
            assert!(
                client
                    .execute_sql(&format!("SELECT * FROM {other_owner_table} LIMIT 0"), None)
                    .await
                    .is_err(),
                "Management must not initialize {other_owner_table}"
            );
        }
    }

    #[tokio::test]
    async fn rejects_incompatible_management_state_without_repair() {
        let database = Database::in_memory();
        let client = database.client();
        client
            .execute_sql(
                "CREATE TABLE roles (id UUID PRIMARY KEY, legacy TEXT)",
                None,
            )
            .await
            .expect("retain unsupported Management format");

        assert!(up(&client).await.is_err());
        client
            .execute_sql("SELECT legacy FROM roles LIMIT 0", None)
            .await
            .expect("unsupported retained state remains intact");
    }
}
