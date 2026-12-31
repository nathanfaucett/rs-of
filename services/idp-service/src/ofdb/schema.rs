const SCHEMA_SQL: &str = include_str!("schema.sql");

use db::ofdb::initialize;

/// Initializes or validates only the Identity schema.
///
/// # Errors
/// Returns an error if the current schema is invalid or retained Identity state is incompatible.
pub async fn up(client: &ofdb_sql::Client) -> Result<(), ofdb_sql::QueryError> {
    initialize(client, SCHEMA_SQL).await
}

/// Whether a table or an index holds only authorization codes, consents and refresh tokens.
/// These change on each sign-in and token request, but no other access policy reads them.
#[must_use]
pub fn is_token_state(name: &str) -> bool {
    name.starts_with("oauth2_")
}

/// Identity-owned SQL checks for public repository reads and server connections.
pub mod validators {
    use ofdb_sql::{Client, QueryError, Row, Uuid, Value};

    /// Validates that every Identity-owned table exists and is readable.
    ///
    /// # Errors
    /// Returns `QueryError` if an Identity table cannot be queried.
    pub async fn validate_identity(client: &Client) -> Result<(), QueryError> {
        for table in [
            "users",
            "user_emails",
            "user_phone_numbers",
            "local_user_password_verifiers",
            "keys",
            "applications",
            "clients",
            "local_client_secret_verifiers",
            "oauth2_authorization_codes",
            "oauth2_user_consents",
            "oauth2_refresh_tokens",
            "issuer_keys",
        ] {
            client
                .execute_sql(&format!("SELECT * FROM {table} LIMIT 0"), None)
                .await?;
        }
        Ok(())
    }

    /// Identity tables whose rows are checked for unresolved conflicts.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum SecurityTable {
        User,
        Application,
        Client,
        Key,
        IssuerKey,
        OAuthAuthorizationCode,
        OAuthRefreshToken,
        OAuthUserConsent,
    }

    impl SecurityTable {
        #[must_use]
        pub const fn name(self) -> &'static str {
            match self {
                Self::User => "users",
                Self::Application => "applications",
                Self::Client => "clients",
                Self::Key => "keys",
                Self::IssuerKey => "issuer_keys",
                Self::OAuthAuthorizationCode => "oauth2_authorization_codes",
                Self::OAuthRefreshToken => "oauth2_refresh_tokens",
                Self::OAuthUserConsent => "oauth2_user_consents",
            }
        }
    }

    /// A reference to an Identity row whose conflict state must be checked.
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

    #[allow(
        clippy::significant_drop_tightening,
        reason = "rollback consumes each transaction on every exit path"
    )]
    async fn clear(client: &Client, rows: &[SecurityRow]) -> Result<bool, QueryError> {
        for group in rows.chunk_by(|left, right| left.table == right.table) {
            let table = group[0].table;
            if table != SecurityTable::User {
                let keys = group.iter().map(SecurityRow::key).collect::<Vec<_>>();
                if client
                    .row_conflicts_batch(table.name(), &keys)
                    .await?
                    .iter()
                    .any(|conflicts| !conflicts.is_empty())
                {
                    return Ok(false);
                }
                continue;
            }

            let mut transaction = client.transaction().await?;
            let result: Result<bool, QueryError> = async {
                for row in group {
                    let selected = transaction
                        .execute_sql(
                            &format!(
                                "SELECT created_at FROM {} WHERE id = CAST('{}' AS UUID)",
                                table.name(),
                                row.id
                            ),
                            None,
                        )
                        .await?;
                    match selected[0].rows.as_slice() {
                        [] => (),
                        [selected] => {
                            let key =
                                Row::new(vec![Value::Uuid(row.id), selected.values[0].clone()]);
                            if !transaction
                                .row_conflicts(table.name(), &key)
                                .await?
                                .is_empty()
                            {
                                return Ok(false);
                            }
                        }
                        _ => return Ok(false),
                    }
                }
                Ok(true)
            }
            .await;
            transaction.rollback().await?;
            if !result? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Checks that Identity authorization rows have no unresolved conflicts.
    ///
    /// # Errors
    /// Returns an error if conflict inspection or transaction cleanup fails.
    pub async fn allows_authorization(
        client: &Client,
        rows: &[SecurityRow],
    ) -> Result<bool, QueryError> {
        clear(client, rows).await
    }

    /// Checks that Identity token issuance rows have no unresolved conflicts.
    ///
    /// # Errors
    /// Returns an error if conflict inspection or transaction cleanup fails.
    pub async fn allows_token_issuance(
        client: &Client,
        rows: &[SecurityRow],
    ) -> Result<bool, QueryError> {
        clear(client, rows).await
    }
}

#[cfg(test)]
mod tests {
    use super::{up, validators::validate_identity};
    use ofdb_sql::Database;

    #[tokio::test]
    async fn initializes_identity_tables_only_and_is_idempotent() {
        let database = Database::in_memory();
        let client = database.client();

        up(&client).await.expect("Identity schema");
        up(&client).await.expect("idempotent Identity schema");
        validate_identity(&client)
            .await
            .expect("all Identity tables are readable");

        for other_owner_table in [
            "roles",
            "permissions",
            "devices",
            "databases",
            "kv_databases",
        ] {
            assert!(
                client
                    .execute_sql(&format!("SELECT * FROM {other_owner_table} LIMIT 0"), None)
                    .await
                    .is_err(),
                "Identity must not initialize {other_owner_table}"
            );
        }
    }

    #[tokio::test]
    async fn rejects_incompatible_identity_state_without_repair() {
        let database = Database::in_memory();
        let client = database.client();
        client
            .execute_sql(
                "CREATE TABLE users (id UUID PRIMARY KEY, legacy TEXT)",
                None,
            )
            .await
            .expect("retain unsupported Identity format");

        assert!(up(&client).await.is_err());
        client
            .execute_sql("SELECT legacy FROM users LIMIT 0", None)
            .await
            .expect("unsupported retained state remains intact");
    }
}
