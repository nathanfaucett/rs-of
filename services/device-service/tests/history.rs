#![cfg(feature = "ofdb")]

use std::{io, sync::Arc};

use device_service::{DeviceHistory, PeerBinding, ofdb::schema::up};
use of_model::id::Id;
use ofdb_sql::{Database, SyncRole, SyncTransport};
use tokio::sync::mpsc;

struct Channel {
    sender: mpsc::UnboundedSender<Vec<u8>>,
    receiver: mpsc::UnboundedReceiver<Vec<u8>>,
}

impl SyncTransport for Channel {
    type Error = io::Error;
    fn send(&mut self, frame: Vec<u8>) -> impl Future<Output = Result<(), Self::Error>> {
        let sender = self.sender.clone();
        async move {
            sender
                .send(frame)
                .map_err(|_closed| io::Error::other("closed Device history channel"))
        }
    }
    async fn receive(&mut self) -> Result<Vec<u8>, Self::Error> {
        self.receiver
            .recv()
            .await
            .ok_or_else(|| io::Error::other("closed Device history channel"))
    }
}

async fn insert_device(database: &Database, name: &str, endpoint: &str) -> Id {
    let results = database
        .client()
        .translate_and_execute(
            &format!(
                "INSERT INTO devices (name, public_key, address, admin_allowed, state, approved_at, created_at, updated_at) VALUES ('{name}', '{endpoint}', 'local', true, 1, 1, 1, 1) RETURNING id"
            ),
            &ofdb_sql::SqlTranslator,
        )
        .await
        .expect("approved Device record");
    ofdb_sql::decode(&results[0].rows[0].values[0], "id").expect("generated Device ID")
}

async fn sql(database: &Database, statement: &str) -> Vec<ofdb_sql::Row> {
    database
        .client()
        .translate_and_execute(statement, &ofdb_sql::SqlTranslator)
        .await
        .expect("Device SQL")
        .remove(0)
        .rows
}

fn bindings(own: Id, peer: Id, own_endpoint: &str, peer_endpoint: &str) -> Vec<PeerBinding> {
    vec![
        PeerBinding {
            member: own,
            endpoint: own_endpoint.to_owned(),
        },
        PeerBinding {
            member: peer,
            endpoint: peer_endpoint.to_owned(),
        },
    ]
}

#[tokio::test]
async fn device_reviews_its_schema_without_other_owner_tables() {
    let database = Arc::new(Database::in_memory());
    up(&database).await.expect("Device schema");
    let history = DeviceHistory::new(Arc::clone(&database));
    history
        .validate_schema()
        .await
        .expect("reviewed Device schema");

    database
        .client()
        .execute_sql("ALTER TABLE devices ADD COLUMN private_note TEXT", None)
        .await
        .expect("add unreviewed column");
    assert_eq!(
        history
            .validate_schema()
            .await
            .expect_err("reject unreviewed column")
            .kind(),
        io::ErrorKind::InvalidData
    );
}

#[tokio::test]
async fn device_history_exchanges_public_device_records_and_keeps_private_enrollments_local() {
    let a = Arc::new(Database::in_memory());
    let b = Arc::new(Database::in_memory());
    up(&a).await.expect("A Device schema");
    up(&b).await.expect("B Device schema");
    let endpoint_a = iroh::SecretKey::generate().public();
    let endpoint_b = iroh::SecretKey::generate().public();
    let member_a = insert_device(&a, "node-a", &endpoint_a.to_string()).await;
    let member_b = insert_device(&b, "node-b", &endpoint_b.to_string()).await;
    sql(
        &a,
        &format!(
            "INSERT INTO local_device_enrollments (device_id, pairing_accepting_public_key) VALUES ('{member_a}', 'private-enrollment-a')"
        ),
    )
    .await;
    sql(
        &b,
        &format!(
            "INSERT INTO local_device_enrollments (device_id, pairing_accepting_public_key) VALUES ('{member_b}', 'private-enrollment-b')"
        ),
    )
    .await;
    let (a_send, b_receive) = mpsc::unbounded_channel();
    let (b_send, a_receive) = mpsc::unbounded_channel();
    let mut left = Channel {
        sender: a_send,
        receiver: a_receive,
    };
    let mut right = Channel {
        sender: b_send,
        receiver: b_receive,
    };
    let bindings_a = bindings(
        member_a,
        member_b,
        &endpoint_a.to_string(),
        &endpoint_b.to_string(),
    );
    let bindings_b = bindings(
        member_b,
        member_a,
        &endpoint_b.to_string(),
        &endpoint_a.to_string(),
    );
    let history_a = DeviceHistory::new(Arc::clone(&a));
    let history_b = DeviceHistory::new(Arc::clone(&b));
    let (result_a, result_b) = tokio::join!(
        history_a.exchange(&mut left, SyncRole::Initiator, &bindings_a, || async {
            Ok(())
        }),
        history_b.exchange(&mut right, SyncRole::Responder, &bindings_b, || async {
            Ok(())
        }),
    );
    result_a.expect("initiator Device history exchange");
    result_b.expect("responder Device history exchange");
    for (database, own, other, endpoint, label) in [
        (a.as_ref(), member_a, member_b, endpoint_b.to_string(), "a"),
        (b.as_ref(), member_b, member_a, endpoint_a.to_string(), "b"),
    ] {
        assert_eq!(
            sql(
                database,
                &format!("SELECT public_key FROM devices WHERE id = CAST('{other}' AS UUID)")
            )
            .await[0]
                .values,
            vec![ofdb_sql::Value::Text(endpoint)],
            "approved Device records synchronize"
        );
        assert_eq!(
            sql(
                database,
                &format!(
                    "SELECT pairing_accepting_public_key FROM local_device_enrollments WHERE device_id = '{own}'"
                )
            )
            .await[0]
                .values,
            vec![ofdb_sql::Value::Text(format!(
                "private-enrollment-{label}"
            ))],
            "own Device enrollment stays local"
        );
        assert!(
            sql(
                database,
                &format!(
                    "SELECT device_id FROM local_device_enrollments WHERE device_id = '{other}'"
                )
            )
            .await
            .is_empty(),
            "Device history never copies a peer enrollment"
        );
    }
}

#[tokio::test]
async fn device_history_rejects_a_candidate_that_breaks_its_endpoint_binding() {
    let a = Arc::new(Database::in_memory());
    let b = Arc::new(Database::in_memory());
    up(&a).await.expect("A Device schema");
    up(&b).await.expect("B Device schema");
    let endpoint_a = iroh::SecretKey::generate().public();
    let endpoint_b = iroh::SecretKey::generate().public();
    let member_a = insert_device(&a, "node-a", &endpoint_a.to_string()).await;
    let member_b = insert_device(&b, "node-b", &endpoint_b.to_string()).await;
    sql(
        &b,
        &format!(
            "UPDATE devices SET public_key = '{}' WHERE id = CAST('{member_b}' AS UUID)",
            iroh::SecretKey::generate().public()
        ),
    )
    .await;
    let (a_send, b_receive) = mpsc::unbounded_channel();
    let (b_send, a_receive) = mpsc::unbounded_channel();
    let mut left = Channel {
        sender: a_send,
        receiver: a_receive,
    };
    let mut right = Channel {
        sender: b_send,
        receiver: b_receive,
    };
    let bindings_a = bindings(
        member_a,
        member_b,
        &endpoint_a.to_string(),
        &endpoint_b.to_string(),
    );
    let bindings_b = bindings(
        member_b,
        member_a,
        &endpoint_b.to_string(),
        &endpoint_a.to_string(),
    );
    let history_a = DeviceHistory::new(Arc::clone(&a));
    let history_b = DeviceHistory::new(Arc::clone(&b));
    let (result_a, result_b) = tokio::join!(
        history_a.exchange(&mut left, SyncRole::Initiator, &bindings_a, || async {
            Ok(())
        }),
        history_b.exchange(&mut right, SyncRole::Responder, &bindings_b, || async {
            Ok(())
        }),
    );
    let rejection = result_a
        .err()
        .or_else(|| result_b.err())
        .expect("conflicting Device binding must reject the history")
        .to_string();
    assert!(
        rejection.contains("invalid public security candidate"),
        "{rejection}"
    );
    assert!(
        sql(
            &a,
            &format!("SELECT public_key FROM devices WHERE id = CAST('{member_b}' AS UUID)")
        )
        .await
        .is_empty(),
        "rejected Device binding candidate is not applied"
    );
}
