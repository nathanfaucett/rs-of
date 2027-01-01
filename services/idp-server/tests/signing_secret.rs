#![cfg(unix)]

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use bip32::DerivationPath;
use idp_server::{
    AppConfig, SIGNING_SECRET, ensure_initial_signer, private_key_repo, read_signing_secret,
    setup_signing_secret,
};
use idp_service::{
    NodeSignerBinding,
    ofdb::{DbIssuerKeyRepo, DbKeyRepo, up},
    repo::{EncryptedKeys, KeyService, PrivateKeyRepo, local_signing_database},
};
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

fn command(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rewrap-signing-keys"))
        .args(arguments)
        .output()
        .expect("run signing key command")
}

fn rewrap(config: &AppConfig) {
    let output = command(&[&config.data_dir]);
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
    EncryptedKeys::open(
        local_signing_database(&storage).expect("signing database"),
        read_signing_secret(&secret).expect("secret"),
    )
    .expect("replacement opens the database");
    drop(storage);
    fs::remove_dir_all(root).expect("remove fixture");
}

const ISSUER: &str = "https://idp.test";

enum Identity {
    Runtime,
    Separate,
}

impl Identity {
    fn path(&self, root: &Path) -> PathBuf {
        root.join(match self {
            Self::Runtime => "idp.redb",
            Self::Separate => "identity.redb",
        })
    }

    async fn client(&self, root: &Path) -> ofdb_sql::Client {
        let path = self.path(root);
        match self {
            Self::Runtime => db::EmbeddedDatabase::open_file(path)
                .await
                .expect("runtime identity database")
                .client(),
            Self::Separate => ofdb_sql::Database::open(path)
                .expect("separate identity database")
                .client(),
        }
    }

    fn recover(&self, root: &Path) -> Output {
        let root_text = root.to_str().expect("UTF-8 fixture path");
        let path = self.path(root);
        let mut arguments = vec!["--replace-lost-secret", root_text];
        if matches!(self, Self::Separate) {
            arguments.extend(["--identity-database", path.to_str().expect("UTF-8 path")]);
        }
        command(&arguments)
    }

    /// Returns the ID of the key that the `IdP` would sign with, as its startup check does.
    async fn active_key(&self, root: &Path, config: &AppConfig) -> io::Result<String> {
        let client = self.client(root).await;
        let retired = DbIssuerKeyRepo::new(client.clone())
            .retired_key(ISSUER)
            .await
            .expect("retired key marker");
        assert_eq!(retired, None);
        KeyService::new(
            DbKeyRepo::new(client),
            private_key_repo(config)?,
            &config.key_namespace,
        )
        .load_issuer_key(ISSUER, 0)
        .await
        .map(|key| key.kid)
        .map_err(io::Error::other)
    }

    async fn setup(&self) -> (PathBuf, AppConfig, String) {
        let root = env::temp_dir().join(format!("idp-recovery-{}", Id::now_v7()));
        let config = AppConfig {
            data_dir: root.to_string_lossy().into_owned(),
            ..Default::default()
        };
        setup_signing_secret(&config).expect("setup secret");
        {
            let client = self.client(&root).await;
            up(&client).await.expect("identity schema");
            ensure_initial_signer(
                client,
                private_key_repo(&config).expect("signing database"),
                &config.key_namespace,
                ISSUER,
                &NodeSignerBinding {
                    member_id: Id::now_v7(),
                    key_id: Id::now_v7(),
                    endpoint_id: "endpoint".into(),
                },
            )
            .await
            .expect("initial issuer key");
        };
        let key = self.active_key(&root, &config).await.expect("active key");
        (root, config, key)
    }
}

fn assert_recovered(output: &Output) {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn assert_refused(output: &Output, reason: &str) {
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(error.contains(reason), "{error}");
}

#[tokio::test]
async fn lost_secret_recovery_replaces_the_issuer_key_and_finishes_an_interrupted_run() {
    for identity in [Identity::Runtime, Identity::Separate] {
        let (root, config, original) = identity.setup().await;
        let secret = root.join(SIGNING_SECRET);
        let staged = root.join("idp-signing.next");
        let signing = root.join("idp-keys.redb");
        let sql = identity.path(&root);
        let old_sql = root.join("before-recovery.sql");
        let old_signing = root.join("before-recovery.keys");

        assert_refused(&identity.recover(&root), "still works");
        assert_eq!(
            identity.active_key(&root, &config).await.expect("same key"),
            original
        );

        fs::copy(&sql, &old_sql).expect("copy identity database");
        fs::copy(&signing, &old_signing).expect("copy signing database");
        fs::remove_file(&secret).expect("lose secret");
        assert_refused(&command(&[&config.data_dir]), SIGNING_SECRET);
        // The run stopped while it wrote the replacement secret.
        fs::copy(&signing, &staged).expect("private staged file");
        fs::write(&staged, "ab").expect("incomplete staged secret");
        assert_recovered(&identity.recover(&root));
        let recovered = identity.active_key(&root, &config).await.expect("new key");
        assert_ne!(recovered, original);
        assert!(!staged.exists());
        assert_refused(&identity.recover(&root), "still works");

        // The run stopped after it published the key, before it replaced the current secret.
        fs::rename(&secret, &staged).expect("stage secret");
        assert_recovered(&identity.recover(&root));
        assert_eq!(
            identity.active_key(&root, &config).await.expect("same key"),
            recovered
        );

        // The run stopped after it stored the new key, before it published it.
        fs::rename(&secret, &staged).expect("stage secret");
        fs::copy(&old_sql, &sql).expect("restore identity database");
        assert_recovered(&identity.recover(&root));
        assert_eq!(
            identity.active_key(&root, &config).await.expect("same key"),
            recovered
        );

        // A plain rewrap replaced the current secret before recovery published the key.
        fs::copy(&old_sql, &sql).expect("restore identity database");
        identity
            .active_key(&root, &config)
            .await
            .expect_err("the new key is not published");
        assert_recovered(&identity.recover(&root));
        assert_eq!(
            identity.active_key(&root, &config).await.expect("same key"),
            recovered
        );

        // The run stopped after it staged the secret, before it changed a database.
        fs::rename(&secret, &staged).expect("stage secret");
        fs::copy(&old_sql, &sql).expect("restore identity database");
        fs::copy(&old_signing, &signing).expect("restore signing database");
        let staged_secret = fs::read(&staged).expect("staged secret");
        assert_recovered(&identity.recover(&root));
        assert_eq!(fs::read(&secret).expect("published secret"), staged_secret);
        assert_eq!(
            identity.active_key(&root, &config).await.expect("same ID"),
            recovered
        );
        fs::remove_dir_all(root).expect("remove fixture");
    }
}

#[tokio::test]
async fn lost_secret_recovery_changes_nothing_with_a_wrong_namespace_or_unreadable_secret() {
    let identity = Identity::Runtime;
    let (root, config, original) = identity.setup().await;
    let secret = root.join(SIGNING_SECRET);
    let bytes = fs::read(&secret).expect("secret");

    fs::write(&secret, "damaged").expect("damage secret");
    assert_refused(&identity.recover(&root), "invalid IdP signing secret");

    fs::remove_file(&secret).expect("lose secret");
    let output = command(&[
        "--replace-lost-secret",
        &config.data_dir,
        "--key-namespace",
        "another",
    ]);
    assert_refused(&output, "check the key namespace");

    // The staged file is owner-only, so it can hold the restored secret.
    fs::rename(root.join("idp-signing.next"), &secret).expect("private file");
    fs::write(&secret, bytes).expect("restore secret");
    assert_eq!(
        identity.active_key(&root, &config).await.expect("same key"),
        original
    );
    fs::remove_dir_all(root).expect("remove fixture");
}
