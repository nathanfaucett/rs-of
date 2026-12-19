#![cfg(feature = "ofdb")]

use std::{io::ErrorKind, sync::Arc};

use management_service::{ManagementHistory, ofdb::up};
use ofdb_sql::Database;

#[tokio::test]
async fn management_reviews_its_schema_without_idp_or_device_tables() {
    let database = Arc::new(Database::in_memory());
    up(&database.client()).await.expect("Management schema");
    let history = ManagementHistory::new(Arc::clone(&database));
    history.validate_schema().await.expect("reviewed schema");

    database
        .client()
        .execute_sql(
            "ALTER TABLE role_permissions ADD COLUMN private_note TEXT",
            None,
        )
        .await
        .expect("add unreviewed column");
    assert_eq!(
        history
            .validate_schema()
            .await
            .expect_err("reject unreviewed column")
            .kind(),
        ErrorKind::InvalidData
    );
}
