use std::{io, sync::Arc};

use ofdb_sql::{Database, SessionConfig, SyncError, SyncResult, SyncRole, SyncTransport};

use crate::security_sync::{IDP_TABLES, PublicSecurityTable, validate_candidate};

/// Checked exchange of `IdP` public history. This adapter does not expose its database.
#[derive(Clone, Debug)]
pub struct IdpHistory {
    database: Arc<Database>,
}

impl IdpHistory {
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
        for table in IDP_TABLES {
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

    /// Exchanges reviewed `IdP` history. `check` must recheck peer admission before apply.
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
        let tables: Vec<_> = IDP_TABLES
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
                    let public = IDP_TABLES
                        .iter()
                        .find(|entry| entry.name() == table)
                        .ok_or_else(|| format!("unknown idp table: {table}"))?;
                    if !public.columns().contains(&column) {
                        return Err(format!("unknown idp column: {table}.{column}"));
                    }
                    if !public.permits_historical_value(column, value) {
                        return Err(format!("invalid idp value: {table}.{column}"));
                    }
                    Ok(())
                },
                |view| validate_candidate(IDP_TABLES, view),
                check,
            )
            .await
    }
}
