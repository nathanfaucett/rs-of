#![allow(
    clippy::missing_errors_doc,
    reason = "errors are propagated via Result"
)]
#![allow(
    clippy::absolute_paths,
    reason = "fully qualified paths in database client"
)]
use std::{io, path::Path, sync::Arc};

use ofdb_sql::{Client, Database};

use crate::AppConfig;

pub async fn identity_client(config: &AppConfig) -> io::Result<Client> {
    if let Some(remote) = &config.identity_database {
        if config.identity_database_path.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "identity_database and identity_database_path are mutually exclusive",
            ));
        }
        let client = remote.connect().await?;
        idp_service::ofdb::validators::validate_identity(&client)
            .await
            .map_err(io::Error::other)?;
        Ok(client)
    } else {
        let owner = open_identity_database(config)?;
        idp_service::ofdb::validators::validate_identity(&owner.client())
            .await
            .map_err(io::Error::other)?;
        Ok(owner.client())
    }
}

fn open_identity_database(config: &AppConfig) -> io::Result<Arc<Database>> {
    let path = config.identity_database_path.as_deref().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "identity_database_path is required for local Device startup",
        )
    })?;
    if !Path::new(path).is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "identity database must already exist",
        ));
    }
    Database::open(path).map(Arc::new).map_err(io::Error::other)
}
