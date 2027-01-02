use core::fmt;
use std::{fmt::Display, path::Path, thread};

use aes_gcm::{
    Aes256Gcm, KeyInit,
    aead::{Aead, Payload},
};
use bip32::DerivationPath;
use db::private_file;
use key::{derived_key::DerivedKey, master_key::MasterKey};
use of_model::id::Id;
use ofdb_kv::{Client, Database, SharedHost, Value};
use tokio::runtime::Builder;

use super::{PrivateKeyRepo, RepoError, RepoResult};

#[derive(Clone)]
pub struct EncryptedKeys {
    client: Client,
    secret: [u8; 32],
}

impl fmt::Debug for EncryptedKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EncryptedKeys").finish_non_exhaustive()
    }
}

/// Opens the signing database in storage that a server shares between its databases.
///
/// # Errors
/// Returns an error if the database cannot be opened.
pub fn local_signing_database(storage: &SharedHost) -> RepoResult<Database> {
    Database::open_shared(storage, "idp-private-keys").map_err(error)
}

/// Opens the signing database that owns a private file.
///
/// # Errors
/// Returns an error if the file is not private or the database cannot be opened.
pub fn open_signing_database(path: &Path) -> RepoResult<Database> {
    private_file(path).map_err(error)?;
    Database::open(path).map_err(error)
}

impl EncryptedKeys {
    /// # Errors
    /// Returns an error if the signing database cannot be opened or authenticated.
    pub fn open(client: Client, secret: [u8; 32]) -> RepoResult<Self> {
        let repo = Self { client, secret };
        run(async {
            for (id, value) in repo.client.scan_all().await.map_err(error)? {
                repo.decrypt(&id, value)?;
            }
            Ok(())
        })?;
        Ok(repo)
    }

    #[must_use]
    pub fn in_memory(secret: [u8; 32]) -> Self {
        Self {
            client: Database::in_memory().client(),
            secret,
        }
    }

    fn decrypt(&self, id: &str, value: Value) -> RepoResult<Vec<u8>> {
        let Value::Blob(bytes) = value else {
            return Err(authentication_error());
        };
        let (nonce, msg) = bytes
            .split_first_chunk::<12>()
            .ok_or_else(authentication_error)?;
        Aes256Gcm::new((&self.secret).into())
            .decrypt(
                nonce.into(),
                Payload {
                    msg,
                    aad: id.as_bytes(),
                },
            )
            .map_err(|_| authentication_error())
    }

    fn encrypt(secret: &[u8; 32], id: &str, msg: &[u8]) -> RepoResult<Value> {
        let mut nonce = [0; 12];
        getrandom::fill(&mut nonce).map_err(error)?;
        let ciphertext = Aes256Gcm::new(secret.into())
            .encrypt(
                (&nonce).into(),
                Payload {
                    msg,
                    aad: id.as_bytes(),
                },
            )
            .map_err(|_| error("IdP key encryption failed"))?;
        let mut bytes = nonce.to_vec();
        bytes.extend(ciphertext);
        Ok(Value::Blob(bytes))
    }

    /// Rewraps the complete database while the issuer is offline.
    /// # Errors
    /// Authentication or transaction failure leaves the original database intact.
    pub fn rewrap(&mut self, replacement: [u8; 32]) -> RepoResult<()> {
        run(async {
            let mut tx = self.client.transaction().await.map_err(error)?;
            for (id, value) in tx.scan_all().await.map_err(error)? {
                let plaintext = self.decrypt(&id, value)?;
                tx.set(&id, Self::encrypt(&replacement, &id, &plaintext)?, None)
                    .await
                    .map_err(error)?;
            }
            tx.commit().await.map_err(error)
        })?;
        self.secret = replacement;
        Ok(())
    }

    /// Replaces every record with a new key in one transaction, for use after the deployment
    /// secret is lost. `lost` and `replacement` are key namespaces.
    ///
    /// # Errors
    /// Changes nothing and returns an error if the database has no key for `lost`.
    pub fn replace_lost(
        client: Client,
        secret: [u8; 32],
        lost: &str,
        replacement: &str,
    ) -> RepoResult<Self> {
        let path = DerivationPath::default();
        let key = DerivedKey::from(MasterKey::from_entropy_with_passphrase(
            MasterKey::entropy()?,
            "",
        )?);
        let id = key_id(replacement, &path);
        let value = Self::encrypt(&secret, &id, key.to_xprv_string().as_bytes())?;
        run(async {
            let mut tx = client.transaction().await.map_err(error)?;
            let records = tx.scan_all().await.map_err(error)?;
            let lost = key_id(lost, &path);
            if !records.iter().any(|(id, _)| *id == lost) {
                return Err(error(
                    "the signing database has no record for the active issuer key: check the key namespace and that the databases belong together",
                ));
            }
            for (id, _) in records {
                tx.delete(&id).await.map_err(error)?;
            }
            tx.set(&id, value, None).await.map_err(error)?;
            tx.commit().await.map_err(error)
        })?;
        Ok(Self { client, secret })
    }
}

fn authentication_error() -> RepoError {
    error("IdP signing key authentication failed: wrong deployment secret or damaged key")
}

impl PrivateKeyRepo for EncryptedKeys {
    fn load(
        &self,
        namespace: &str,
        derivation_path: &DerivationPath,
    ) -> RepoResult<Option<DerivedKey>> {
        let id = key_id(namespace, derivation_path);
        run(async {
            let Some(value) = self.client.get(&id).await.map_err(error)? else {
                return Ok(None);
            };
            let secret =
                String::from_utf8(self.decrypt(&id, value)?).map_err(|_| authentication_error())?;
            Ok(Some(DerivedKey::from_xprv(
                secret,
                derivation_path.clone(),
            )?))
        })
    }

    fn store(&self, namespace: &str, derived_key: &DerivedKey) -> RepoResult<()> {
        let id = key_id(namespace, derived_key.derivation_path());
        let value = Self::encrypt(&self.secret, &id, derived_key.to_xprv_string().as_bytes())?;
        run(async { self.client.set(&id, value, None).await.map_err(error) })
    }

    fn delete(&self, namespace: &str, derivation_path: &DerivationPath) -> RepoResult<()> {
        run(async {
            self.client
                .delete(&key_id(namespace, derivation_path))
                .await
                .map_err(error)
        })
    }
}

fn key_id(namespace: &str, derivation: &DerivationPath) -> String {
    let namespace = Id::new_v5(&Id::NAMESPACE_URL, namespace.as_bytes());
    Id::new_v5(&namespace, derivation.to_string().as_bytes()).to_string()
}

fn run<T: Send>(future: impl Future<Output = RepoResult<T>> + Send) -> RepoResult<T> {
    thread::scope(|scope| {
        scope
            .spawn(|| {
                Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(error)?
                    .block_on(future)
            })
            .join()
            .map_err(|_panic| RepoError::InvalidInput("local private key worker panicked".into()))?
    })
}

fn error(error: impl Display) -> RepoError {
    RepoError::InvalidInput(error.to_string())
}
