#![cfg(feature = "ofdb")]

use std::fs;

use futures::executor::block_on;
use of_model::ofdb::{up, up_device, up_storage_catalog};
use ofdb_sql::{Client, Database, Row, SqlTranslator, Value};

const EXPECTED_TABLES: [&str; 22] = [
    "administrator_provisioning",
    "application_user_roles",
    "applications",
    "clients",
    "databases",
    "devices",
    "issuer_keys",
    "keys",
    "kv_databases",
    "local_client_secret_verifiers",
    "local_device_enrollments",
    "local_device_pairing_requests",
    "local_user_password_verifiers",
    "oauth2_authorization_codes",
    "oauth2_refresh_tokens",
    "oauth2_user_consents",
    "permissions",
    "role_permissions",
    "roles",
    "user_emails",
    "user_phone_numbers",
    "users",
];

const EXPECTED_INDEXES: [(&str, &str, bool); 21] = [
    ("users_id", "users", true),
    ("users_handle", "users", true),
    ("user_emails_user_email", "user_emails", true),
    ("user_phone_numbers_user_phone", "user_phone_numbers", true),
    ("keys_derivation_path", "keys", true),
    ("keys_parent_derivation_index", "keys", true),
    ("applications_uri", "applications", true),
    ("clients_client_id", "clients", true),
    (
        "local_client_secret_verifiers_client_id",
        "local_client_secret_verifiers",
        true,
    ),
    (
        "oauth2_authorization_codes_code_hash",
        "oauth2_authorization_codes",
        true,
    ),
    (
        "oauth2_user_consents_user_client_redirect_scope",
        "oauth2_user_consents",
        true,
    ),
    (
        "oauth2_refresh_tokens_token_hash",
        "oauth2_refresh_tokens",
        true,
    ),
    ("issuer_keys_key_id", "issuer_keys", true),
    ("issuer_keys_active", "issuer_keys", true),
    ("roles_application_name", "roles", true),
    ("permissions_application_name", "permissions", true),
    ("role_permissions_role_permission", "role_permissions", true),
    (
        "application_user_roles_user_application_role",
        "application_user_roles",
        true,
    ),
    ("devices_public_key", "devices", true),
    ("databases_scope", "databases", false),
    ("kv_databases_scope", "kv_databases", false),
];

async fn rows(client: &Client, sql: &str) -> Vec<Row> {
    client
        .execute_sql(sql, None)
        .await
        .expect("catalog query")
        .pop()
        .expect("one catalog result")
        .rows
}

async fn catalog(client: &Client) -> Vec<Vec<Row>> {
    let mut snapshot = Vec::new();
    for query in [
        "SELECT name FROM tables ORDER BY name",
        "SELECT table, name, type, default, position, primary_key FROM table_fields ORDER BY table, position, name",
        "SELECT name, table, unique FROM indices ORDER BY name, table",
        "SELECT index_id, position, column, column_id FROM index_fields ORDER BY index_id, position, column_id",
    ] {
        snapshot.push(rows(client, query).await);
    }
    snapshot
}

async fn table_names(client: &Client) -> Vec<String> {
    rows(client, "SELECT name FROM tables ORDER BY name")
        .await
        .into_iter()
        .map(|row| match row.values.as_slice() {
            [Value::Text(name)] => name.clone(),
            values => panic!("invalid table catalog row: {values:?}"),
        })
        .collect()
}

#[test]
fn current_store_reopens_without_schema_changes() {
    block_on(async {
        let directory = tempfile::tempdir().expect("temporary database directory");
        let path = directory.path().join("service.redb");
        let database = Database::open(&path).expect("create persistent store");
        up(&database.client())
            .await
            .expect("initialize fresh store");
        drop(database);
        let database = Database::open(&path).expect("reopen current store");
        let client = database.client();
        let before = catalog(&client).await;
        let bytes = fs::read(&path).expect("read current store");

        up(&client).await.expect("reopen current schema");
        up(&client).await.expect("repeat current initialization");

        assert_eq!(catalog(&client).await, before);
        assert_eq!(fs::read(&path).expect("read reopened store"), bytes);
    });
}

#[test]
fn standalone_initialization_preserves_owner_boundaries() {
    block_on(async {
        let device = Database::in_memory();
        up_device(&device.client()).await.expect("Device schema");
        assert_eq!(
            table_names(&device.client()).await,
            [
                "devices",
                "local_device_enrollments",
                "local_device_pairing_requests",
            ]
        );

        let storage = Database::in_memory();
        up_storage_catalog(&storage.client())
            .await
            .expect("Storage catalog schema");
        assert_eq!(
            table_names(&storage.client()).await,
            ["databases", "kv_databases"]
        );
    });
}

#[test]
fn incompatible_retained_schema_is_rejected_without_modification() {
    block_on(async {
        let directory = tempfile::tempdir().expect("temporary database directory");
        let path = directory.path().join("service.redb");
        let database = Database::open(&path).expect("create persistent store");
        up_device(&database.client())
            .await
            .expect("initialize retained store");
        database
            .client()
            .execute_sql("DROP TABLE local_device_pairing_requests", None)
            .await
            .expect("remove required current table");
        drop(database);
        let database = Database::open(&path).expect("reopen incompatible store");
        let client = database.client();
        let before = catalog(&client).await;
        let bytes = fs::read(&path).expect("read incompatible store");

        up_device(&client)
            .await
            .expect_err("incompatible retained schema must be rejected");

        assert_eq!(catalog(&client).await, before);
        assert_eq!(fs::read(&path).expect("read retained store"), bytes);
    });
}

#[test]
fn retained_user_owned_device_schema_is_rejected_without_modification() {
    block_on(async {
        let directory = tempfile::tempdir().expect("temporary database directory");
        let path = directory.path().join("service.redb");
        let database = Database::open(&path).expect("create persistent store");
        up_device(&database.client())
            .await
            .expect("initialize current Device schema");
        database
            .client()
            .execute_sql("DROP TABLE devices", None)
            .await
            .expect("replace Device table with retained legacy layout");
        database
            .client()
            .execute_sql(
                "CREATE TABLE devices (id UUID PRIMARY KEY, owner_subject TEXT NOT NULL, name TEXT, public_key TEXT, address TEXT, state INTEGER, approved_at INTEGER, revoked_at INTEGER, created_at INTEGER, updated_at INTEGER)",
                None,
            )
            .await
            .expect("create retained owner-bound Device table");
        database
            .client()
            .execute_sql(
                "CREATE UNIQUE INDEX devices_public_key ON devices (public_key)",
                None,
            )
            .await
            .expect("restore Device endpoint index");
        database
            .client()
            .execute_sql(
                "INSERT INTO devices (owner_subject, name, public_key, address, state, created_at, updated_at) VALUES ('legacy-owner', 'legacy', 'endpoint', '', 1, 1, 1)",
                None,
            )
            .await
            .expect("retain legacy Device record");
        drop(database);

        let database = Database::open(&path).expect("reopen retained Device store");
        let client = database.client();
        let before = catalog(&client).await;
        let bytes = fs::read(&path).expect("read retained store");

        up_device(&client)
            .await
            .expect_err("owner-bound Device state must fail closed");

        assert_eq!(catalog(&client).await, before);
        assert_eq!(fs::read(&path).expect("read retained store"), bytes);
        let retained = rows(&client, "SELECT owner_subject FROM devices").await;
        assert_eq!(retained[0].values, [Value::Text("legacy-owner".into())]);
    });
}

#[test]
fn incorrect_index_definitions_are_rejected_without_modification() {
    block_on(async {
        for statements in [
            [
                "DROP INDEX keys_derivation_path",
                "DROP INDEX keys_parent_derivation_index",
                "CREATE UNIQUE INDEX keys_derivation_path ON keys (parent_id)",
                "CREATE UNIQUE INDEX keys_parent_derivation_index ON keys (derivation_path, derivation_index)",
            ],
            [
                "DROP INDEX keys_derivation_path",
                "DROP INDEX keys_parent_derivation_index",
                "CREATE UNIQUE INDEX keys_derivation_path ON keys (parent_id, derivation_index)",
                "CREATE UNIQUE INDEX keys_parent_derivation_index ON keys (derivation_path)",
            ],
        ] {
            let directory = tempfile::tempdir().expect("temporary database directory");
            let path = directory.path().join("service.redb");
            let database = Database::open(&path).expect("create persistent store");
            let client = database.client();
            up(&client).await.expect("initialize retained store");
            for sql in statements {
                client
                    .translate_and_execute(sql, &SqlTranslator)
                    .await
                    .expect("change retained index definitions");
            }
            drop(client);
            drop(database);
            let database = Database::open(&path).expect("reopen incompatible store");
            let client = database.client();
            let before = catalog(&client).await;
            let bytes = fs::read(&path).expect("read incompatible store");

            up(&client)
                .await
                .expect_err("incorrect index definitions must be rejected");

            assert_eq!(catalog(&client).await, before);
            assert_eq!(fs::read(&path).expect("read retained store"), bytes);
        }
    });
}

#[test]
fn fresh_initialization_creates_complete_current_schema() {
    block_on(async {
        let database = Database::in_memory();
        let client = database.client();

        up(&client).await.expect("initialize fresh store");

        let snapshot = catalog(&client).await;
        let tables = snapshot[0]
            .iter()
            .map(|row| match row.values.as_slice() {
                [Value::Text(name)] => name.clone(),
                values => panic!("invalid table catalog row: {values:?}"),
            })
            .collect::<Vec<_>>();
        assert_eq!(tables, EXPECTED_TABLES);
        for (name, table, unique) in EXPECTED_INDEXES {
            let expected = Row::new(vec![
                Value::from(name),
                Value::from(table),
                Value::Bool(unique),
            ]);
            assert!(
                snapshot[2].contains(&expected),
                "missing current index: {expected:?}"
            );
        }
    });
}
