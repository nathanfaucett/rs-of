#![cfg(feature = "ofdb")]
#![allow(
    clippy::absolute_paths,
    reason = "test code uses fully qualified paths"
)]

use bip32::DerivationPath;
use idp_service::repo::{EncryptedKeys, local_signing_database, private_key_repo::PrivateKeyRepo};

fn signing(host: &ofdb_kv::SharedHost) -> ofdb_kv::Client {
    local_signing_database(host)
        .expect("signing database")
        .client()
}

#[test]
fn encrypted_keys_persist_without_revealing_or_losing_key_material() {
    let root = std::env::temp_dir().join(format!("local-private-{}", of_model::id::Id::now_v7()));
    std::fs::create_dir(&root).expect("database directory");
    let database = ofdb_kv::SharedHost::create(root.join("unified.redb")).expect("database");
    let repo =
        EncryptedKeys::open(signing(&database), [1; 32]).expect("database-backed local keys");
    let key = repo.ensure_master_key("local").expect("create local key");
    drop(repo);
    drop(database);
    let bytes = std::fs::read(root.join("unified.redb")).expect("read database");
    let secret = key.to_xprv_string();
    assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()));
    let restored = root.with_extension("restored");
    std::fs::create_dir(&restored).expect("restore directory");
    std::fs::rename(root.join("unified.redb"), restored.join("unified.redb"))
        .expect("restore private keys with the database only");
    std::fs::remove_dir(root).expect("remove original path");
    let root = restored;
    let database = ofdb_kv::SharedHost::create(root.join("unified.redb")).expect("reopen database");
    EncryptedKeys::open(signing(&database), [2; 32]).unwrap_err();
    let mut reopened = EncryptedKeys::open(signing(&database), [1; 32]).expect("reopen local keys");
    reopened.rewrap([2; 32]).expect("change deployment secret");
    drop(reopened);
    EncryptedKeys::open(signing(&database), [1; 32]).unwrap_err();
    let reopened = EncryptedKeys::open(signing(&database), [2; 32]).expect("reopen rewrapped keys");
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
    let reopened = EncryptedKeys::open(signing(&database), [2; 32]).expect("retained key deletion");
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

#[tokio::test]
async fn signing_record_authentication_rejects_swaps_and_bit_changes() {
    use ofdb_kv::{Database, SharedHost, Value};

    let host = SharedHost::in_memory().expect("shared database");
    let keys = EncryptedKeys::open(signing(&host), [9; 32]).expect("open signing keys");
    keys.ensure_master_key("first").expect("first");
    keys.ensure_master_key("second").expect("second");
    let kv = Database::open_shared(&host, "idp-private-keys")
        .expect("KV")
        .client();
    let rows = kv.scan_all().await.expect("stored envelopes");
    assert_eq!(rows.len(), 2);
    let (id, Value::Blob(bytes)) = &rows[0] else {
        panic!("expected ciphertext")
    };
    kv.set(id, rows[1].1.clone(), None)
        .await
        .expect("swap ciphertext");
    EncryptedKeys::open(signing(&host), [9; 32]).unwrap_err();
    let mut changed = bytes.clone();
    changed[0] ^= 1;
    kv.set(id, Value::Blob(changed), None)
        .await
        .expect("change nonce");
    EncryptedKeys::open(signing(&host), [9; 32]).unwrap_err();
}
