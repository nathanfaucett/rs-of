use std::{
    fs::{self, OpenOptions},
    io,
    path::Path,
    sync::Arc,
};

use ofdb_sql::Client;
use ofdb_sql::Database as SqlDatabase;
use ofdb_sql::SharedHost;

use crate::adapters::EmbeddedDatabase;

/// Creates an empty private file (0o600 on Unix), or checks the one that exists.
///
/// # Errors
///
/// Returns an error if the file is not regular or its permissions are too broad.
pub fn private_file(path: &Path) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600)
    };
    match options.open(path) {
        Ok(file) => file.sync_all()?,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "local database must be a regular file",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "local database must deny group and other access",
            ));
        }
    }
    Ok(())
}

/// Opens storage in a private file, and creates the file if it is absent.
///
/// # Errors
///
/// Returns an error if the file is not private or the storage cannot be opened.
pub fn open_private_storage(path: &Path) -> io::Result<SharedHost> {
    private_file(path)?;
    SharedHost::create(path)
}

/// Opens the local unified database and returns its SQL client. Owner services manage their schemas.
///
/// # Errors
///
/// Returns an error if storage setup or database opening fails.
pub async fn local_client(
    data_dir: &Path,
    injected: Option<Arc<SqlDatabase>>,
) -> io::Result<Client> {
    let db = local_database(data_dir, injected).await?;
    Ok(db.client())
}

/// Opens the local unified database.
///
/// The database file is `<data_dir>/unified.redb`. Owner services initialize their own schemas.
/// If `injected` is provided, the adapter wraps it with an in-memory shared host.
///
/// # Errors
///
/// Returns an error if storage setup or database opening fails.
pub async fn local_database(
    data_dir: &Path,
    injected: Option<Arc<SqlDatabase>>,
) -> Result<Arc<EmbeddedDatabase>, io::Error> {
    if let Some(database) = injected {
        // Shared database provided by unified server — no storage access.
        // Clone the SqlDatabase from the Arc (SqlDatabase is cheap to clone).
        let database = (*database).clone();
        let adapter = EmbeddedDatabase {
            database,
            storage: SharedHost::in_memory()
                .map_err(|error| io::Error::other(error.to_string()))?,
        };
        return Ok(Arc::new(adapter));
    }
    fs::create_dir_all(data_dir)?;
    let path = data_dir.join("unified.redb");
    let storage = open_private_storage(&path)?;
    let database = SqlDatabase::open_shared(&storage, "control")
        .map_err(|error| io::Error::other(error.to_string()))?;
    Ok(Arc::new(EmbeddedDatabase { database, storage }))
}
