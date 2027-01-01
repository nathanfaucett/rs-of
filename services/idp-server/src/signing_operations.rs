use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use bip32::DerivationPath;
use db::{Store, open_private_storage};
use idp_service::{
    oauth2::node_signer::replacement_issuer_key,
    ofdb::{DbIssuerKeyRepo, DbKeyRepo},
    repo::{EncryptedKeys, KeyService, PrivateKeyRepo, local_signing_database},
};
use of_model::id::Id;
use ofdb_kv::Client as KvClient;
use ofdb_sql::{Client, Database, SharedHost};
use server_common::{random_capability, setup_files};

use crate::{
    config::app_config::AppConfig,
    private_keys::{SIGNING_SECRET, node_signing_database, read_signing_secret},
};

const STAGED_SECRET: &str = "idp-signing.next";

/// The signing state of one stopped `IdP`.
#[derive(Debug)]
pub struct SigningDeployment {
    secret: PathBuf,
    signing: KvClient,
    identity: Option<Client>,
}

impl SigningDeployment {
    /// Opens the data directory of a deployment without a Node. `identity` is the path of an
    /// identity database outside that directory.
    ///
    /// # Errors
    /// Returns an error if the directory does not hold exactly one signing database.
    pub fn local(directory: &Path, identity: Option<&Path>) -> io::Result<Self> {
        let path = signing_database(directory)?;
        let host = open_private_storage(&path)?;
        Ok(Self {
            secret: directory.join(SIGNING_SECRET),
            identity: identity_database(directory, &path, &host, identity)?
                .map(|database| database.client()),
            signing: local_signing_database(&host).map_err(io::Error::other)?,
        })
    }

    /// Connects to the Node in the `IdP` configuration.
    ///
    /// # Errors
    /// Returns an error if the configuration has no Node or the Node refuses the `IdP`.
    pub async fn on_node(config: &AppConfig) -> io::Result<Self> {
        let node = config.node.as_ref().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "the IdP configuration has no node",
            )
        })?;
        Ok(Self {
            secret: config.signing_secret_path()?,
            signing: node_signing_database(node)?,
            identity: Some(node.sql(Store::Identity).await?),
        })
    }

    fn staged(&self) -> PathBuf {
        self.secret.with_file_name(STAGED_SECRET)
    }

    fn stage_secret(&self) -> io::Result<[u8; 32]> {
        let staged = self.staged();
        if setup_files::present(&staged)? && interrupted_stage(&staged)? {
            fs::remove_file(&staged)?;
        }
        if !setup_files::present(&staged)? {
            let mut file = setup_files::private_options(true).open(&staged)?;
            file.write_all(random_capability()?.as_bytes())?;
            file.sync_all()?;
            setup_files::sync_ancestry(parent(&staged))?;
        }
        read_signing_secret(&staged)
    }

    fn publish_secret(&self) -> io::Result<()> {
        fs::rename(self.staged(), &self.secret)?;
        setup_files::sync_ancestry(parent(&self.secret))
    }

    /// Returns `None` if the secret is absent or does not open the signing database. An unreadable
    /// secret file is an error, because its secret may still work.
    fn open_with(&self, path: &Path) -> io::Result<Option<EncryptedKeys>> {
        if !setup_files::present(path)? || interrupted_stage(path)? {
            return Ok(None);
        }
        Ok(EncryptedKeys::open(self.signing.clone(), read_signing_secret(path)?).ok())
    }
}

fn parent(path: &Path) -> &Path {
    path.parent().unwrap_or_else(|| Path::new("."))
}

/// Replaces the deployment secret of a stopped `IdP`. The issuer key does not change.
///
/// # Errors
/// Returns an error if neither the current nor the staged secret opens the signing database.
pub fn rewrap_signing_keys(deployment: &SigningDeployment) -> io::Result<()> {
    let staged = deployment.staged();
    let old = read_signing_secret(&deployment.secret)?;
    match EncryptedKeys::open(deployment.signing.clone(), old) {
        Ok(mut keys) => keys.rewrap(deployment.stage_secret()?),
        Err(error) if !setup_files::present(&staged)? => Err(error),
        Err(_) => {
            EncryptedKeys::open(deployment.signing.clone(), read_signing_secret(&staged)?).map(drop)
        }
    }
    .map_err(io::Error::other)?;
    deployment.publish_secret()
}

/// Creates a new deployment secret and issuer key for a stopped `IdP` whose secret is lost.
/// Everyone must sign in again. Accounts, Clients and grants do not change.
///
/// # Errors
/// Returns an error if the current secret still works or the databases do not belong together.
pub async fn replace_lost_signing_secret(
    deployment: &SigningDeployment,
    key_namespace: &str,
) -> io::Result<()> {
    let client = deployment.identity.clone().ok_or_else(|| {
        io::Error::other("no identity database, pass its path for a separate deployment")
    })?;
    let issuers = DbIssuerKeyRepo::new(client.clone());
    let issuer = issuers.active_issuer().await.map_err(io::Error::other)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs()
        .try_into()
        .map_err(io::Error::other)?;
    let prior: Id = issuers
        .keys(&issuer, now)
        .await
        .map_err(io::Error::other)?
        .into_iter()
        .find_map(|(key, active)| active.then_some(key.kid))
        .ok_or_else(|| io::Error::other("the active issuer key is not valid"))?
        .parse()
        .map_err(io::Error::other)?;
    let next = replacement_issuer_key(prior);
    let service = |keys| {
        KeyService::new(
            DbKeyRepo::new(client.clone()),
            keys,
            key_namespace.to_owned(),
        )
    };

    let current = deployment.open_with(&deployment.secret)?;
    if let Some(keys) = &current
        && service(keys.clone())
            .load_issuer_key(&issuer, now)
            .await
            .is_ok()
    {
        return Err(io::Error::other(
            "the current IdP signing secret still works, nothing was changed",
        ));
    }
    let current_opens = current.is_some();
    let opened = match current {
        Some(keys) => Some(keys),
        None => deployment.open_with(&deployment.staged())?,
    };
    let keys = if let Some(keys) = opened {
        service(keys)
    } else {
        let names = service(EncryptedKeys::in_memory([0; 32]));
        let secret = deployment.stage_secret()?;
        service(
            EncryptedKeys::replace_lost(
                deployment.signing.clone(),
                secret,
                &names.issuer_namespace(prior),
                &names.issuer_namespace(next),
            )
            .map_err(io::Error::other)?,
        )
    };
    if keys.load_issuer_key(&issuer, now).await.is_err() {
        if keys
            .private_key_repo()
            .load(&keys.issuer_namespace(next), &DerivationPath::default())
            .map_err(io::Error::other)?
            .is_none()
        {
            return Err(io::Error::other(
                "the signing database has no usable issuer key: check the key namespace and that the databases belong together",
            ));
        }
        let public = keys.prepare_issuer_key(next).map_err(io::Error::other)?;
        finish_rotation(&issuers, &keys, &issuer).await?;
        issuers
            .rotate(&issuer, &public, &prior.to_string())
            .await
            .map_err(io::Error::other)?;
    }
    finish_rotation(&issuers, &keys, &issuer).await?;
    if current_opens {
        return Ok(());
    }
    deployment.publish_secret()
}

async fn finish_rotation(
    issuers: &DbIssuerKeyRepo,
    keys: &KeyService<DbKeyRepo, EncryptedKeys>,
    issuer: &str,
) -> io::Result<()> {
    if let Some(retired) = issuers
        .retired_key(issuer)
        .await
        .map_err(io::Error::other)?
    {
        keys.private_key_repo()
            .delete(&keys.issuer_namespace(retired), &DerivationPath::default())
            .map_err(io::Error::other)?;
        issuers
            .finish_rotation(issuer, retired)
            .await
            .map_err(io::Error::other)?;
    }
    Ok(())
}

fn signing_database(directory: &Path) -> io::Result<PathBuf> {
    let unified = directory.join("unified.redb");
    let standalone = directory.join("idp-keys.redb");
    match (unified.is_file(), standalone.is_file()) {
        (true, false) => Ok(unified),
        (false, true) => Ok(standalone),
        _ => Err(io::Error::other("expected exactly one signing database")),
    }
}

fn identity_database(
    directory: &Path,
    signing: &Path,
    host: &SharedHost,
    identity: Option<&Path>,
) -> io::Result<Option<Database>> {
    if signing.ends_with("unified.redb") {
        if identity.is_some() {
            return Err(io::Error::other(
                "a unified deployment keeps identity data in unified.redb",
            ));
        }
        return Database::open_shared_existing(host, "control").map_err(io::Error::other);
    }
    let path = identity.map_or_else(|| directory.join("idp.redb"), Path::to_path_buf);
    if !path.is_file() {
        return Ok(None);
    }
    // The standalone runtime shares its file. The SQL server and setup own the whole file.
    let shared = SharedHost::create(&path)?;
    if let Some(database) =
        Database::open_shared_existing(&shared, "control").map_err(io::Error::other)?
    {
        return Ok(Some(database));
    }
    drop(shared);
    Database::open_existing(&path)
        .map(Some)
        .map_err(io::Error::other)
}

/// The staged secret is complete before any record uses it, so a short file protects nothing.
fn interrupted_stage(path: &Path) -> io::Result<bool> {
    Ok(path.ends_with(STAGED_SECRET) && fs::symlink_metadata(path)?.len() < 64)
}
