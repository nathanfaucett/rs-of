#![cfg(unix)]

use std::{env, fs, path::PathBuf, process::Command};

use bip32::DerivationPath;
use idp_server::{
    AppConfig, SIGNING_SECRET, private_key_repo, read_signing_secret, setup_signing_secret,
};
use idp_service::repo::{EncryptedKeys, PrivateKeyRepo};
use of_model::id::Id;

fn setup() -> (PathBuf, AppConfig, String) {
    let root = env::temp_dir().join(format!("idp-signing-{}", Id::now_v7()));
    let config = AppConfig {
        data_dir: root.to_string_lossy().into_owned(),
        ..Default::default()
    };
    setup_signing_secret(&config).expect("setup secret");
    let key = private_key_repo(&config)
        .expect("signing database")
        .ensure_master_key("issuer")
        .expect("issuer key")
        .to_xprv_string()
        .to_string();
    (root, config, key)
}

fn stored(config: &AppConfig) -> String {
    private_key_repo(config)
        .expect("signing database")
        .load("issuer", &DerivationPath::default())
        .expect("readable issuer key")
        .expect("retained issuer key")
        .to_xprv_string()
        .to_string()
}

fn rewrap(config: &AppConfig) {
    let output = Command::new(env!("CARGO_BIN_EXE_rewrap-signing-keys"))
        .arg(&config.data_dir)
        .output()
        .expect("run rewrap command");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn missing_or_wrong_secret_fails_without_creating_or_changing_a_key() {
    let (root, config, key) = setup();
    let secret = root.join(SIGNING_SECRET);
    let database = root.join("idp-keys.redb");
    let original = fs::read(&secret).expect("secret");

    fs::write(&secret, "0".repeat(64)).expect("wrong secret");
    let error = private_key_repo(&config).expect_err("wrong secret");
    assert!(
        error.to_string().contains("wrong deployment secret"),
        "{error}"
    );

    fs::remove_file(&secret).expect("remove secret");
    let error = private_key_repo(&config).expect_err("missing secret");
    assert!(error.to_string().contains(SIGNING_SECRET), "{error}");
    assert!(!secret.exists());

    fs::rename(&database, root.join("saved")).expect("move database");
    private_key_repo(&config).expect_err("missing secret without a database");
    assert!(!database.exists());
    fs::rename(root.join("saved"), &database).expect("restore database");

    setup_signing_secret(&config).expect("unrelated secret");
    fs::write(&secret, original).expect("restore secret");
    assert_eq!(stored(&config), key);
    fs::remove_dir_all(root).expect("remove fixture");
}

#[test]
fn rewrap_command_replaces_the_secret_and_finishes_an_interrupted_run() {
    let (root, config, key) = setup();
    let secret = root.join(SIGNING_SECRET);
    let staged = root.join("idp-signing.next");
    let first = fs::read(&secret).expect("secret");

    rewrap(&config);
    let second = fs::read(&secret).expect("replacement secret");
    assert_ne!(first, second);
    assert!(!staged.exists());
    assert_eq!(stored(&config), key);

    // The database holds the staged secret, but the current secret was not replaced.
    fs::copy(&secret, &staged).expect("stage secret");
    fs::write(&secret, &first).expect("earlier secret");
    private_key_repo(&config).expect_err("superseded secret");
    rewrap(&config);
    assert_eq!(fs::read(&secret).expect("finished secret"), second);
    assert_eq!(stored(&config), key);

    // The replacement is staged, but the database still holds the current secret.
    fs::copy(&secret, &staged).expect("private staged file");
    fs::write(&staged, "a".repeat(64)).expect("stage another secret");
    rewrap(&config);
    assert_eq!(fs::read(&secret).expect("finished secret"), [b'a'; 64]);
    assert_eq!(stored(&config), key);

    let storage = db::open_private_storage(&root.join("idp-keys.redb")).expect("database");
    EncryptedKeys::open(&storage, read_signing_secret(&secret).expect("secret"))
        .expect("replacement opens the database");
    drop(storage);
    fs::remove_dir_all(root).expect("remove fixture");
}
