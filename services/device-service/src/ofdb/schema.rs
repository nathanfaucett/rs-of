#![allow(clippy::absolute_paths, reason = "test code uses fully qualified paths")]
use core::slice;

use db::ofdb::initialize;
use ofdb_sql::Database;
use ofdb_sql::SqlTranslator;

const SCHEMA_SQL: &str = include_str!("schema.sql");

/// # Errors
///
/// Returns an error when Device schema creation or compatibility validation fails.
pub async fn up(engine: &Database) -> Result<(), ofdb_sql::QueryError> {
    initialize(&engine.client(), SCHEMA_SQL).await?;
    let devices = engine
        .client()
        .translate_and_execute("SELECT * FROM devices LIMIT 0", &SqlTranslator)
        .await?;
    if devices[0].columns.iter().any(|column| {
        matches!(
            column.name.as_str(),
            "enrollment_code_hash" | "enrollment_expires_at" | "pairing_accepting_public_key"
        )
    }) {
        return Err(ofdb_sql::QueryError::new(
            ofdb_sql::QueryErrorKind::Rejected,
            "mixed Device enrollment history is unsupported; initialize a fresh Device database",
        ));
    }
    Ok(())
}

/// # Errors
///
/// Returns an error when a required Device table or history operation is unsupported.
pub async fn validate_device(client: &ofdb_sql::Client) -> Result<(), ofdb_sql::QueryError> {
    for (table, columns) in [
        (
            "devices",
            "id, name, public_key, address, admin_allowed, state, approved_at, revoked_at, created_at, updated_at",
        ),
        (
            "local_device_pairing_requests",
            "device_id, requester, public_key, name, address, accepting_public_key",
        ),
        (
            "local_device_enrollments",
            "device_id, enrollment_code_hash, enrollment_expires_at, pairing_accepting_public_key",
        ),
    ] {
        client
            .translate_and_execute(
                &format!("SELECT {columns} FROM {table} LIMIT 0"),
                &SqlTranslator,
            )
            .await?;
    }
    let devices = client
        .translate_and_execute("SELECT * FROM devices LIMIT 0", &SqlTranslator)
        .await?;
    if devices[0].columns.iter().any(|column| {
        matches!(
            column.name.as_str(),
            "enrollment_code_hash" | "enrollment_expires_at" | "pairing_accepting_public_key"
        )
    }) {
        return Err(ofdb_sql::QueryError::new(
            ofdb_sql::QueryErrorKind::Rejected,
            "mixed Device enrollment history is unsupported",
        ));
    }
    let key = ofdb_sql::Row::new(vec![ofdb_sql::Value::Uuid(ofdb_sql::Uuid::nil())]);
    client
        .row_conflicts_batch("devices", slice::from_ref(&key))
        .await?;
    let mut transaction = client.transaction().await?;
    transaction.row_conflicts("devices", &key).await?;
    transaction.rollback().await
}

#[cfg(test)]
mod tests {

    use crate::ofdb::schema::up;

    #[tokio::test]
    async fn device_schema_does_not_initialize_identity_policy() {
        let engine = ofdb_sql::Database::in_memory();
        crate::ofdb::schema::up(&engine)
            .await
            .expect("Device schema initialization");
        crate::ofdb::schema::up(&engine)
            .await
            .expect("idempotent Device schema initialization");
        for table in ["devices", "local_device_enrollments"] {
            engine
                .client()
                .translate_and_execute(
                    &format!("SELECT * FROM {table} LIMIT 0"),
                    &ofdb_sql::SqlTranslator,
                )
                .await
                .expect("Device table");
        }
        for table in ["roles", "permissions", "users", "clients"] {
            assert!(
                engine
                    .client()
                    .translate_and_execute(
                        &format!("SELECT * FROM {table} LIMIT 0"),
                        &ofdb_sql::SqlTranslator
                    )
                    .await
                    .is_err(),
                "identity policy must stay separate"
            );
        }
        assert!(
            engine
                .client()
                .translate_and_execute(
                    "SELECT owner_subject FROM devices LIMIT 0",
                    &ofdb_sql::SqlTranslator,
                )
                .await
                .is_err(),
            "fresh Device records must not contain User ownership"
        );
    }

    #[tokio::test]
    async fn rejects_mixed_public_device_enrollment_history_without_repair() {
        let engine = ofdb_sql::Database::in_memory();
        engine.client().translate_and_execute("CREATE TABLE devices (id UUID PRIMARY KEY, owner_subject TEXT NOT NULL, name TEXT, public_key TEXT, address TEXT, state INTEGER, approved_at INTEGER, revoked_at INTEGER, created_at INTEGER, updated_at INTEGER, enrollment_code_hash BLOB)", &ofdb_sql::SqlTranslator).await.expect("unsupported retained public layout");
        engine.client().translate_and_execute("INSERT INTO devices (owner_subject, name, public_key, address, state, approved_at, revoked_at, created_at, updated_at) VALUES ('retained-owner', 'retained-device', 'retained-key', 'retained-address', 1, 1, NULL, 1, 1)", &ofdb_sql::SqlTranslator).await.expect("retained owner row");
        assert!(crate::ofdb::schema::up(&engine).await.is_err());
        let retained = engine
            .client()
            .translate_and_execute(
                "SELECT owner_subject FROM devices",
                &ofdb_sql::SqlTranslator,
            )
            .await
            .expect("retained Device row after refusal");
        assert!(matches!(
            &retained[0].rows[0].values[0],
            ofdb_sql::Value::Text(owner) if owner == "retained-owner"
        ));
        let result = engine
            .client()
            .translate_and_execute(
                "SELECT enrollment_code_hash FROM devices LIMIT 0",
                &ofdb_sql::SqlTranslator,
            )
            .await;
        assert!(
            result.is_ok(),
            "failed open must not mutate away retained history"
        );
    }

    #[tokio::test]
    async fn initializes_device_tables_without_identity_tables() {
        let engine = ofdb_sql::Database::in_memory();

        up(&engine).await.expect("initialize Device schema");

        for table in ["devices", "local_device_enrollments"] {
            engine
                .client()
                .translate_and_execute(&format!("SELECT * FROM {table}"), &ofdb_sql::SqlTranslator)
                .await
                .expect("Device-owned table exists");
        }
        for table in [
            "roles",
            "permissions",
            "role_permissions",
            "application_user_roles",
            "users",
            "applications",
            "clients",
            "keys",
        ] {
            engine
                .client()
                .translate_and_execute(
                    &format!("SELECT * FROM {table}"),
                    &ofdb_sql::SqlTranslator
                )
                .await
                .unwrap_err();
        }
    }
}
