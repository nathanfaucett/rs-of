use std::{fs, io, path::Path};

use db::open_private_storage;
use idp_service::repo::PrivateKeyKeyringRepo;

use crate::config::app_config::AppConfig;

/// Opens the issuer private-key provider.
///
/// The process credential store is the default. When `local_private_keys` is set, keys live in
/// the private KV host at `<data_dir>/idp-keys.redb` instead, which lets a headless container
/// run without a platform credential store.
///
/// # Errors
///
/// Returns an error if the local key host cannot be created, if local keys combine with a
/// remote identity database, or if the credential store cannot be initialized.
pub fn private_key_repo(config: &AppConfig) -> io::Result<PrivateKeyKeyringRepo> {
    if !config.local_private_keys {
        return PrivateKeyKeyringRepo::new(&config.oauth2.issuer).map_err(io::Error::other);
    }
    if config.identity_database.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "local private keys are not compatible with a remote identity database",
        ));
    }
    let host = Path::new(&config.data_dir).join("idp-keys.redb");
    fs::create_dir_all(&config.data_dir)?;
    let storage = open_private_storage(&host)?;
    PrivateKeyKeyringRepo::new_local(&storage).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use bip32::DerivationPath;
    use idp_service::repo::PrivateKeyRepo;

    use super::*;

    #[test]
    fn local_private_keys_persist_across_reopens_without_the_credential_store() {
        let root =
            std::env::temp_dir().join(format!("idp-local-keys-{}", of_model::id::Id::now_v7()));
        let config = AppConfig {
            data_dir: root.to_string_lossy().into_owned(),
            local_private_keys: true,
            ..Default::default()
        };
        let key = private_key_repo(&config)
            .expect("local key host")
            .ensure_master_key("issuer")
            .expect("create issuer key");
        let reopened = private_key_repo(&config).expect("reopen local keys");
        assert_eq!(
            reopened
                .load("issuer", &DerivationPath::default())
                .expect("read key")
                .expect("retained key")
                .to_xprv_string(),
            key.to_xprv_string()
        );
        std::fs::remove_dir_all(&root).expect("remove local keys");
    }

    #[test]
    fn local_private_keys_reject_a_remote_identity_database() {
        let root =
            std::env::temp_dir().join(format!("idp-remote-keys-{}", of_model::id::Id::now_v7()));
        let config = AppConfig {
            data_dir: root.to_string_lossy().into_owned(),
            identity_database: Some(db::remote::RemoteDatabaseConfig {
                endpoint: "http://sql.example:50051".to_string(),
                ca_certificate: None,
                client_certificate: None,
                client_key: None,
                deadline_ms: 100,
            }),
            local_private_keys: true,
            ..Default::default()
        };
        let error = private_key_repo(&config).expect_err("remote identity rejects local keys");
        assert_eq!(
            error.to_string(),
            "local private keys are not compatible with a remote identity database"
        );
    }
}
