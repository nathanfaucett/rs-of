use std::{
    future::pending,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
};

use db::{NodeConnection, open_private_storage};
use idp_service::repo::{EncryptedKeys, local_signing_database};
use ofdb_kv::Client;
use server_common::{random_capability, setup_files};
use sha2::{Digest, Sha256};
use tokio::runtime::Builder;

use crate::config::app_config::AppConfig;

pub const SIGNING_SECRET: &str = "idp-signing.secret";

/// # Errors
/// Returns an error if setup cannot persist the deployment secret.
pub fn setup_signing_secret(config: &AppConfig) -> io::Result<()> {
    let path = config.signing_secret_path()?;
    let directory = path.parent().unwrap_or_else(|| Path::new("."));
    setup_files::create_private_directory(directory, true)?;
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
    read_signing_secret(&config.signing_secret_path()?)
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
    let client = match &config.node {
        Some(node) => node_signing_database(node)?,
        None => {
            let host = open_private_storage(&Path::new(&config.data_dir).join("idp-keys.redb"))?;
            local_signing_database(&host).map_err(io::Error::other)?
        }
    };
    EncryptedKeys::open(client, secret).map_err(io::Error::other)
}

/// Connects to the encrypted issuer keys on a Node. The signing secret stays here.
///
/// # Errors
/// Returns an error if the configuration is invalid or the Node does not answer in time.
pub fn node_signing_database(node: &NodeConnection) -> io::Result<Client> {
    let node = node.clone();
    let (connected, client) = mpsc::channel();
    // Signing blocks its caller, so the connection needs a runtime that no caller can block.
    thread::Builder::new()
        .name("idp-signing-keys".into())
        .spawn(move || {
            let runtime = match Builder::new_current_thread().enable_all().build() {
                Ok(runtime) => runtime,
                Err(error) => return drop(connected.send(Err(error))),
            };
            runtime.block_on(async {
                let client = node.keys().await;
                let serve = client.is_ok();
                let _ = connected.send(client);
                if serve {
                    pending::<()>().await;
                }
            });
        })?;
    client.recv().map_err(io::Error::other)?
}

impl AppConfig {
    /// The deployment secret is never read from or written to a Node.
    ///
    /// # Errors
    /// Returns an error if a Node is configured without an explicit secret path.
    pub fn signing_secret_path(&self) -> io::Result<PathBuf> {
        match &self.signing_secret {
            Some(path) => Ok(path.clone()),
            None if self.node.is_some() => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "an IdP that uses a Node requires signing_secret, the path of its deployment secret",
            )),
            None => Ok(Path::new(&self.data_dir).join(SIGNING_SECRET)),
        }
    }
}
