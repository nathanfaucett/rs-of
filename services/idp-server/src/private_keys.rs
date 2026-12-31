use std::{
    io::{self, Write},
    path::Path,
};

use db::open_private_storage;
use idp_service::repo::EncryptedKeys;
use server_common::{random_capability, setup_files};
use sha2::{Digest, Sha256};

use crate::config::app_config::AppConfig;

pub const SIGNING_SECRET: &str = "idp-signing.secret";

/// # Errors
/// Returns an error if setup cannot persist the deployment secret.
pub fn setup_signing_secret(config: &AppConfig) -> io::Result<()> {
    let directory = Path::new(&config.data_dir);
    setup_files::create_private_directory(directory, true)?;
    let path = directory.join(SIGNING_SECRET);
    if setup_files::present(&path)? {
        signing_secret(config)?;
        return Ok(());
    }
    let mut file = setup_files::private_options(true).open(&path)?;
    file.write_all(random_capability()?.as_bytes())?;
    file.sync_all()?;
    setup_files::sync_ancestry(directory)?;
    log::warn!(
        "Back up the IdP deployment secret at {} separately from the database. Losing it requires a new issuer key and signs everyone out.",
        path.display()
    );
    Ok(())
}

/// # Errors
/// Returns an error if the deployment secret is absent, invalid or accessible to others.
pub fn signing_secret(config: &AppConfig) -> io::Result<[u8; 32]> {
    read_signing_secret(&Path::new(&config.data_dir).join(SIGNING_SECRET))
}

/// # Errors
/// Returns an error if the file cannot be used as a deployment secret.
pub fn read_signing_secret(path: &Path) -> io::Result<[u8; 32]> {
    let bytes = setup_files::read_private(path).map_err(|e| {
        io::Error::new(
            e.kind(),
            format!("IdP signing secret {} unavailable: {e}", path.display()),
        )
    })?;
    if bytes.len() != 64 || !bytes.iter().all(u8::is_ascii_hexdigit) {
        return Err(io::Error::other(
            "invalid IdP signing secret, expected 64 hex characters",
        ));
    }
    Ok(Sha256::digest(bytes).into())
}

/// # Errors
/// Returns an error if the deployment secret or signing database is unavailable.
pub fn private_key_repo(config: &AppConfig) -> io::Result<EncryptedKeys> {
    let secret = signing_secret(config)?;
    let host = Path::new(&config.data_dir).join("idp-keys.redb");
    let storage = open_private_storage(&host)?;
    EncryptedKeys::open(&storage, secret).map_err(io::Error::other)
}
