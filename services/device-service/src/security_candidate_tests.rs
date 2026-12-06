#[cfg(feature = "ofdb")]
use std::{sync::Arc, time::Duration};

#[cfg(feature = "ofdb")]
use ofdb_sql::Database;

use ofdb_sql::Row;

use of_model::id::Id;
use ofdb_sql::Value;
use super::Pair;
use crate::{
    device_repo::DeviceRepo,
    ofdb::DbDeviceRepo,
    security_policy::SecurityContext,
    security_protocol::test_fixtures::{insert_device, sql},
};

async fn seed_device(database: &Database) -> Id {
    let endpoint = iroh::SecretKey::generate().public();
    let Value::Text(owner) =
        &sql(database, "SELECT owner_subject FROM devices LIMIT 1").await[0].rows[0].values[0]
    else {
        panic!("fixture owner")
    };
    insert_device(database, owner, endpoint, "extra").await
}

#[tokio::test]
async fn approved_endpoints_without_idp_signers_exchange_and_device_revocation_denies() {
    tokio::time::timeout(Duration::from_secs(180), async {
        let mut pair = Pair::new().await;
        pair.serve(true);
        let connection = pair.connect().await;
        pair.protocol_a
            .synchronize(&connection, SecurityContext::Idp)
            .await
            .expect("approved endpoints with exact policy need no IdP signer or membership");
        sql(
            &pair.management_b,
            &format!(
                "UPDATE devices SET revoked_at = 2 WHERE id = CAST('{}' AS UUID)",
                pair.member_a
            ),
        )
        .await;
        let before = pair
            .idp_b
            .history_manifest()
            .await
            .expect("revoked receiver manifest");
        pair.protocol_a
            .synchronize(&connection, SecurityContext::Idp)
            .await
            .expect_err("Device revocation denies on existing connection");
        assert_eq!(
            pair.idp_b
                .history_manifest()
                .await
                .expect("unchanged receiver"),
            before
        );
        pair.close().await;
    })
    .await
    .expect("bounded signer-independent transport admission");
}

#[tokio::test]
async fn approved_devices_reject_conflicted_public_device_bindings() {
    tokio::time::timeout(Duration::from_secs(180), async {
        let pair = Pair::new().await;
        let mut bindings = Vec::new();
        for column in ["owner_subject", "name", "address"] {
            bindings.push((column, seed_device(&pair.management_a).await));
        }
        let fork = Database::open(pair.root.join("device-binding-fork.redb"))
            .expect("independent Device contender");
        crate::ofdb::schema::up(&fork).await.expect("public schema");
        super::sync_fixture_context(&pair.management_a, &fork, SecurityContext::Device).await;
        for (column, member) in &bindings {
            for database in [pair.management_a.as_ref(), &fork] {
                let value = Id::now_v7();
                sql(database, &format!("UPDATE devices SET {column} = '{value}' WHERE id = CAST('{member}' AS UUID)")).await;
            }
        }
        super::sync_fixture_context(&pair.management_a, &fork, SecurityContext::Device).await;
        for database in [pair.management_a.as_ref(), &fork] {
            for (column, member) in &bindings {
                assert!(database.client().row_conflicts("devices", &Row::new(vec![Value::Uuid(*member)])).await.expect("actual public Device conflict").contains(&column.to_string()));
            }
            let devices = DbDeviceRepo::new(Arc::new(database.clone()).client());
            assert!(devices.find_approved_by_public_key(&pair.a.endpoint().id().to_string()).await.expect("unrelated conflict-clear Device").is_some());
            for (_, member) in &bindings {
                let Value::Text(endpoint) = &sql(database, &format!("SELECT public_key FROM devices WHERE id = CAST('{member}' AS UUID)")).await[0].rows[0].values[0] else {
                    panic!("fixture endpoint")
                };
                assert!(devices.find_approved_by_public_key(endpoint).await.is_err(), "conflicted public Device binding cannot grant transport trust");
            }
        }
        drop(fork);
        pair.close().await;
    }).await.expect("bounded Device binding conflict regression");
}
