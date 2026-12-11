#![allow(
    irrefutable_let_patterns,
    reason = "pattern match on enum variant that is always Keyring"
)]
use core::fmt;

use alloc::{format, sync::Arc};

use bip32::DerivationPath;

use key::derived_key::DerivedKey;

use key::create_secret_entry;

use key::init_credential_store;

use super::PrivateKeyRepo;
use super::error::{RepoError, RepoResult};

#[cfg(feature = "local-private-keys")]
#[path = "local_private_keys.rs"]
pub mod local_private_keys;

enum PrivateKeyStorage {
    Keyring(Arc<keyring_core::CredentialStore>),
    #[cfg(feature = "local-private-keys")]
    #[allow(
        dead_code,
        reason = "feature-gated variant field is intentionally unused when feature is disabled"
    )]
    Local(local_private_keys::LocalPrivateKeys),
}

pub struct PrivateKeyKeyringRepo {
    service_name: String,
    storage: PrivateKeyStorage,
}

impl fmt::Debug for PrivateKeyKeyringRepo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PrivateKeyKeyringRepo")
            .finish_non_exhaustive()
    }
}

impl PrivateKeyKeyringRepo {
    /// # Errors
    /// Returns [`RepoError`] if the process credential store cannot be initialized.
    ///
    /// # Panics
    /// Panics if successful initialization does not install a default credential store.
    pub fn new(service_name: impl Into<String>) -> RepoResult<Self> {
        init_credential_store()?;
        Ok(Self {
            service_name: service_name.into(),
            storage: PrivateKeyStorage::Keyring(
                keyring_core::get_default_store().expect("initialized credential store"),
            ),
        })
    }

    /// Retains this backend without changing the process default; reopen with the same store.
    pub fn new_with_store(
        service_name: impl Into<String>,
        store: Arc<keyring_core::CredentialStore>,
    ) -> Self {
        Self {
            service_name: service_name.into(),
            storage: PrivateKeyStorage::Keyring(store),
        }
    }

    /// Uses a private KV namespace in the local shared host, separate from every SQL catalog.
    #[cfg(feature = "local-private-keys")]
    /// # Errors
    /// Returns [`RepoError`] if the local private key namespace cannot be opened.
    pub fn new_local(storage: &ofdb_kv::SharedHost) -> RepoResult<Self> {
        Ok(Self {
            service_name: String::new(),
            storage: PrivateKeyStorage::Local(local_private_keys::LocalPrivateKeys::new(storage)?),
        })
    }
}

impl PrivateKeyRepo for PrivateKeyKeyringRepo {
    fn load(
        &self,
        namespace: &str,
        derivation_path: &DerivationPath,
    ) -> RepoResult<Option<DerivedKey>> {
        #[cfg(feature = "local-private-keys")]
        if let PrivateKeyStorage::Local(local) = &self.storage {
            return local.load(namespace, derivation_path);
        }
        let PrivateKeyStorage::Keyring(store) = &self.storage else {
            unreachable!("PrivateKeyKeyringRepo only uses Keyring storage")
        };
        let entry_name = derived_key_entry_name(namespace, &derivation_path.to_string());
        let entry = create_secret_entry(&**store, &self.service_name, &entry_name, "IdP")?;

        match entry.get_secret() {
            Ok(secret_bytes) => {
                let xprv = String::from_utf8(secret_bytes)
                    .map_err(|error| RepoError::InvalidInput(error.to_string()))?;
                Ok(Some(DerivedKey::from_xprv(xprv, derivation_path.clone())?))
            }
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn store(&self, namespace: &str, derived_key: &DerivedKey) -> RepoResult<()> {
        #[cfg(feature = "local-private-keys")]
        if let PrivateKeyStorage::Local(local) = &self.storage {
            return local.store(namespace, derived_key);
        }
        let PrivateKeyStorage::Keyring(store) = &self.storage else {
            unreachable!("PrivateKeyKeyringRepo only uses Keyring storage")
        };
        let entry_name =
            derived_key_entry_name(namespace, &derived_key.derivation_path().to_string());
        let entry = create_secret_entry(&**store, &self.service_name, &entry_name, "IdP")?;
        entry.set_secret(derived_key.to_xprv_string().as_bytes())?;
        Ok(())
    }

    fn delete(&self, namespace: &str, derivation_path: &DerivationPath) -> RepoResult<()> {
        #[cfg(feature = "local-private-keys")]
        if let PrivateKeyStorage::Local(local) = &self.storage {
            return local.delete(namespace, derivation_path);
        }
        let PrivateKeyStorage::Keyring(store) = &self.storage else {
            unreachable!("PrivateKeyKeyringRepo only uses Keyring storage")
        };
        let entry_name = derived_key_entry_name(namespace, &derivation_path.to_string());
        let entry = create_secret_entry(&**store, &self.service_name, &entry_name, "IdP")?;
        entry.delete_credential()?;
        Ok(())
    }
}
fn derived_key_entry_name(namespace: &str, derivation_path: &str) -> String {
    format!("{namespace}:{derivation_path}")
}
