use std::io;
#[cfg(feature = "native")]
use std::{fs, path::Path};

use ofdb_sql::{Client, QueryError, QueryErrorKind};
#[cfg(feature = "native")]
use ofdb_sql::{Database as SqlDatabase, SharedHost};
use thiserror::Error;

#[cfg(feature = "native")]
use crate::local::open_private_storage;
#[cfg(feature = "remote")]
use crate::remote::RemoteDatabaseConfig;

/// Error type for adapter operations.
#[derive(Debug, Error)]
pub enum AdapterError {
    #[error("storage error: {0}")]
    Storage(#[from] io::Error),
    #[error("SQL error: {0}")]
    Sql(#[from] QueryError),
}

impl AdapterError {
    #[must_use]
    pub const fn storage_error(error: io::Error) -> Self {
        Self::Storage(error)
    }

    #[must_use]
    pub fn sql_error(kind: QueryErrorKind, message: String) -> Self {
        Self::Sql(QueryError::new(kind, message))
    }
}

/// File-backed embedded database (redb).
#[cfg(feature = "native")]
#[derive(Clone, Debug)]
pub struct EmbeddedDatabase {
    pub database: SqlDatabase,
    pub storage: SharedHost,
}

#[cfg(feature = "native")]
impl EmbeddedDatabase {
    /// Opens `<data_dir>/unified.redb` without initializing owner schemas.
    ///
    /// # Errors
    ///
    /// Returns `AdapterError` if directory creation or database opening fails.
    pub async fn open(data_dir: impl AsRef<Path>) -> Result<Self, AdapterError> {
        fs::create_dir_all(data_dir.as_ref())?;
        Self::open_file(data_dir.as_ref().join("unified.redb")).await
    }

    /// Opens a specific database file without initializing owner schemas.
    ///
    /// # Errors
    ///
    /// Returns `AdapterError` if storage validation or database opening fails.
    #[allow(
        clippy::unused_async,
        clippy::unused_async_trait_impl,
        reason = "preserve the async adapter API after schema initialization moved to owners"
    )]
    pub async fn open_file(path: impl AsRef<Path>) -> Result<Self, AdapterError> {
        let storage = open_private_storage(path.as_ref())?;
        Ok(Self {
            database: SqlDatabase::open_shared(&storage, "control")?,
            storage,
        })
    }

    /// Returns the SQL client for query access.
    #[must_use]
    pub fn client(&self) -> Client {
        self.database.client()
    }

    /// Returns the opaque shared host for filesystem runtime.
    #[must_use]
    pub fn storage(&self) -> SharedHost {
        self.storage.clone()
    }
}

/// In-memory database (redb in-memory).
#[cfg(feature = "native")]
#[derive(Clone, Debug)]
pub struct MemoryDatabase {
    database: SqlDatabase,
    storage: SharedHost,
}

#[cfg(feature = "native")]
impl MemoryDatabase {
    /// Creates a new in-memory database without initializing owner schemas.
    ///
    /// # Errors
    ///
    /// Returns `AdapterError` if storage or database opening fails.
    #[allow(
        clippy::unused_async,
        clippy::unused_async_trait_impl,
        reason = "preserve the async adapter API after schema initialization moved to owners"
    )]
    pub async fn new() -> Result<Self, AdapterError> {
        let storage = SharedHost::in_memory()?;
        Ok(Self {
            database: SqlDatabase::open_shared(&storage, "control")?,
            storage,
        })
    }

    /// Returns the SQL client for query access.
    #[must_use]
    pub fn client(&self) -> Client {
        self.database.client()
    }

    /// Returns the opaque shared host.
    #[must_use]
    pub fn storage(&self) -> SharedHost {
        self.storage.clone()
    }

    /// Returns the underlying SQL database.
    #[must_use]
    pub fn database(&self) -> SqlDatabase {
        self.database.clone()
    }
}

/// Remote ofdb SQL service database (network transport).
#[cfg(feature = "remote")]
#[derive(Clone, Debug)]
pub struct RemoteDatabase {
    client: Client,
}

#[cfg(feature = "remote")]
impl RemoteDatabase {
    /// Connects to the existing ofdb SQL service without initializing owner schemas.
    ///
    /// # Errors
    ///
    /// Returns `AdapterError` if configuration validation, certificate loading, or connection fails.
    pub async fn connect(config: &RemoteDatabaseConfig) -> Result<Self, AdapterError> {
        let client = config.connect().await.map_err(|error| {
            let kind = match error.kind() {
                io::ErrorKind::InvalidInput => QueryErrorKind::Validation,
                io::ErrorKind::TimedOut => QueryErrorKind::Timeout,
                _ => QueryErrorKind::Transport,
            };
            AdapterError::sql_error(kind, error.to_string())
        })?;
        Ok(Self { client })
    }

    /// Returns the SQL client for query access.
    #[must_use]
    pub fn client(&self) -> Client {
        self.client.clone()
    }
}

/// PostgreSQL network database.
#[cfg(feature = "postgres")]
#[derive(Clone, Debug)]
pub struct NetworkDatabase {
    client: Client,
}

#[cfg(feature = "postgres")]
impl NetworkDatabase {
    /// Connects to PostgreSQL without initializing owner schemas.
    ///
    /// Requires explicit `sslmode=disable`; use a Unix socket or trusted TLS tunnel.
    ///
    /// # Errors
    ///
    /// Returns `AdapterError` if the connection fails.
    pub async fn connect(config: &str) -> Result<Self, AdapterError> {
        let client = Client::connect_postgres(config).await?;
        Ok(Self { client })
    }

    /// Returns the SQL client for query access.
    #[must_use]
    pub fn client(&self) -> Client {
        self.client.clone()
    }
}
