#![cfg(feature = "local-private-keys")]
#![allow(
    clippy::absolute_paths,
    reason = "test code uses fully qualified paths"
)]

use bip32::DerivationPath;
use idp_service::repo::{
    private_key_keyring_repo::PrivateKeyKeyringRepo, private_key_repo::PrivateKeyRepo,
};

#[test]
fn local_private_keys_persist_without_an_os_credential_store() {
    let root = std::env::temp_dir().join(format!("local-private-{}", of_model::id::Id::now_v7()));
    std::fs::create_dir(&root).expect("database directory");
    let database = ofdb_kv::SharedHost::create(root.join("unified.redb")).expect("database");
    let repo = PrivateKeyKeyringRepo::new_local(&database).expect("database-backed local keys");
    let key = repo.ensure_master_key("local").expect("create local key");
    drop(repo);
    drop(database);
    let restored = root.with_extension("restored");
    std::fs::create_dir(&restored).expect("restore directory");
    std::fs::rename(root.join("unified.redb"), restored.join("unified.redb"))
        .expect("restore private keys with the database only");
    std::fs::remove_dir(root).expect("remove original path");
    let root = restored;
    let database = ofdb_kv::SharedHost::create(root.join("unified.redb")).expect("reopen database");
    let reopened = PrivateKeyKeyringRepo::new_local(&database).expect("reopen local keys");
    assert_eq!(
        reopened
            .load("local", &DerivationPath::default())
            .expect("read key")
            .expect("retained key")
            .to_xprv_string(),
        key.to_xprv_string()
    );
    assert!(
        reopened
            .load("other", &DerivationPath::default())
            .expect("separate namespace")
            .is_none()
    );
    reopened
        .delete("local", &DerivationPath::default())
        .expect("delete local key");
    assert!(
        reopened
            .load("local", &DerivationPath::default())
            .expect("deleted key")
            .is_none()
    );
    drop(reopened);
    drop(database);
    let database =
        ofdb_kv::SharedHost::create(root.join("unified.redb")).expect("reopen after delete");
    let reopened = PrivateKeyKeyringRepo::new_local(&database).expect("retained key deletion");
    assert!(
        reopened
            .load("local", &DerivationPath::default())
            .expect("deleted after restart")
            .is_none()
    );
    let replacement = reopened
        .ensure_master_key("local")
        .expect("replace deleted key");
    assert_ne!(replacement.to_xprv_string(), key.to_xprv_string());
    assert_eq!(
        std::fs::read_dir(&root).expect("local disk layout").count(),
        1
    );
    drop(reopened);
    drop(database);
    std::fs::remove_dir_all(root).expect("remove local keys");
}
