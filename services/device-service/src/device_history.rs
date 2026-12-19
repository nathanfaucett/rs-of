use std::{io, sync::Arc};

use ofdb_sql::{Database, SessionConfig, SyncError, SyncResult, SyncRole, SyncTransport};

use crate::{
    security_candidates::{self, PeerBinding},
    security_sync::{PUBLIC_DEVICE_TABLES, public_device_columns},
};

/// Checked exchange of public Device history. This adapter does not expose its database.
#[derive(Clone, Debug)]
pub struct DeviceHistory {
    database: Arc<Database>,
}

impl DeviceHistory {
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
        for table in PUBLIC_DEVICE_TABLES {
            let expected = public_device_columns(table)
                .ok_or_else(|| io::Error::other(format!("unknown device table: {table}")))?;
            if !client
                .execute_sql(&format!("SELECT * FROM {table} LIMIT 0"), None)
                .await
                .ok()
                .and_then(|mut results| results.pop())
                .is_some_and(|result| {
                    result.columns.len() == expected.len()
                        && result
                            .columns
                            .iter()
                            .all(|column| expected.contains(&column.name.as_str()))
                })
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("unreviewed security schema: {table}"),
                ));
            }
        }
        Ok(())
    }

    /// Exchanges reviewed Device history. `check` must recheck peer admission before apply.
    ///
    /// # Errors
    ///
    /// Returns an error for an unreviewed schema, rejected history, or failed exchange.
    pub async fn exchange<T, Q, U>(
        &self,
        transport: &mut T,
        role: SyncRole,
        bindings: &[PeerBinding],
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
        self.database
            .exchange_history(
                transport,
                &SessionConfig::default(),
                role,
                PUBLIC_DEVICE_TABLES,
                |table, column, value| {
                    if !PUBLIC_DEVICE_TABLES.contains(&table) {
                        return Err(format!("unknown device table: {table}"));
                    }
                    let columns = public_device_columns(table)
                        .ok_or_else(|| format!("unknown device table columns: {table}"))?;
                    if !columns.contains(&column) {
                        return Err(format!("unknown device column: {table}.{column}"));
                    }
                    if !security_candidates::permits_device_value(table, column, value) {
                        return Err(format!("invalid device value: {table}.{column}"));
                    }
                    Ok(())
                },
                |view| security_candidates::validate_device_history(view, bindings),
                check,
            )
            .await
    }
}
