#![cfg(all(feature = "sql", feature = "validated-history", feature = "in-memory"))]
#![allow(
    clippy::large_futures,
    clippy::unused_async_trait_impl,
    reason = "test harness"
)]

use core::{
    convert::Infallible,
    sync::atomic::{AtomicUsize, Ordering},
};
use std::sync::{Arc, Mutex};

use ofdb_sql::{
    Database, HistoryRecord, HistoryReplicaChannel, HistoryReplicaPeer, ReplicaIntent, Value,
    history::{HistoryPublication, HistoryRevision, SyncError, SyncTransport},
};
use tokio::{
    sync::mpsc::{Receiver, Sender, channel},
    task::{JoinHandle, LocalSet, spawn_local},
};

const RECORDS: &[HistoryRecord<'_>] = &[HistoryRecord {
    table: "items",
    identity: "id",
    stable: &[],
    envelope: &["body"],
    resolve_by: &[],
}];

/// Payload bytes moved by every session, in both directions.
type Wire = Arc<AtomicUsize>;

struct Pipe(Sender<Vec<u8>>, Receiver<Vec<u8>>, Wire);

impl SyncTransport for Pipe {
    type Error = Infallible;

    async fn send(&mut self, frame: Vec<u8>) -> Result<(), Infallible> {
        self.2.fetch_add(frame.len(), Ordering::Relaxed);
        let _ = self.0.send(frame).await;
        Ok(())
    }

    async fn receive(&mut self) -> Result<Vec<u8>, Infallible> {
        Ok(self.1.recv().await.unwrap_or_default())
    }
}

type Served = JoinHandle<Result<Option<HistoryRevision>, String>>;

struct Channel(Pipe, Mutex<Option<Served>>);

impl SyncTransport for Channel {
    type Error = Infallible;

    async fn send(&mut self, frame: Vec<u8>) -> Result<(), Infallible> {
        self.0.send(frame).await
    }

    async fn receive(&mut self) -> Result<Vec<u8>, Infallible> {
        self.0.receive().await
    }
}

impl HistoryReplicaChannel for Channel {
    type PeerError = String;

    fn failure_probe(&self) -> impl Fn() -> Option<String> + Send + use<> {
        || None
    }

    fn exchange_error(&mut self, error: SyncError<Infallible>) -> String {
        error.to_string()
    }

    async fn receipt(&self) -> Result<Option<HistoryRevision>, String> {
        let served = self.1.lock().expect("served session").take();
        match served {
            Some(served) => served.await.map_err(|error| error.to_string())?,
            None => Ok(None),
        }
    }
}

struct Peer {
    remote: Database,
    wire: Wire,
}

impl HistoryReplicaPeer for Peer {
    type Error = String;
    type Channel = Channel;

    fn active(&self) -> bool {
        true
    }

    async fn locate(&self, _create: bool) -> Result<Option<String>, String> {
        Ok(Some("destination".into()))
    }

    async fn open(&self, _id: &str, intent: ReplicaIntent) -> Result<Channel, String> {
        let (request, inbound) = channel(64);
        let (outbound, reply) = channel(64);
        let mut pipe = Pipe(outbound, inbound, Wire::clone(&self.wire));
        let remote = self.remote.clone();
        let publication = match intent {
            ReplicaIntent::Pull => {
                let served = spawn_local(async move {
                    remote
                        .history_session()
                        .serve_replica_snapshot(&mut pipe, || Ok(()), |error| error.to_string())
                        .await
                        .map(Some)
                        .map_err(|error| format!("{error:?}"))
                });
                return Ok(Channel(
                    Pipe(request, reply, Wire::clone(&self.wire)),
                    Mutex::new(Some(served)),
                ));
            }
            ReplicaIntent::Upload => None,
            ReplicaIntent::Publish {
                operation,
                expected,
                candidate,
            } => Some(HistoryPublication {
                operation: operation
                    .parse()
                    .map_err(|_error| "operation".to_string())?,
                expected,
                candidate,
            }),
        };
        let served = spawn_local(async move {
            remote
                .history_session()
                .receive_replica(
                    &mut pipe,
                    publication,
                    RECORDS,
                    || Ok(()),
                    |_| async { Ok(()) },
                    |error| error.to_string(),
                )
                .await
                .map(|()| None)
                .map_err(|error| format!("{error:?}"))
        });
        Ok(Channel(
            Pipe(request, reply, Wire::clone(&self.wire)),
            Mutex::new(Some(served)),
        ))
    }

    async fn resolve(
        &self,
        _id: &str,
        _operation: &str,
        _expected: HistoryRevision,
        _candidate: HistoryRevision,
    ) -> Result<(), String> {
        Ok(())
    }
}

async fn execute(database: &Database, sql: &str) -> Vec<Vec<Value>> {
    database
        .client()
        .execute_sql(sql, None)
        .await
        .expect("execute fixture SQL")
        .pop()
        .expect("one statement result")
        .rows
        .into_iter()
        .map(|row| row.values)
        .collect()
}

async fn copy(database: &Database) -> Database {
    database
        .pin_history()
        .await
        .expect("pin history")
        .into_memory_database()
        .await
        .expect("copy database")
}

/// Two established replicas that hold `rows` rows of about one KiB each.
async fn replicas(rows: usize) -> (Database, Peer) {
    let local = Database::in_memory();
    execute(
        &local,
        "CREATE TABLE items (id TEXT PRIMARY KEY, body TEXT)",
    )
    .await;
    for row in 0..rows {
        let body = (0..32)
            .map(|_| uuid::Uuid::new_v4().simple().to_string())
            .collect::<String>();
        execute(
            &local,
            &format!("INSERT INTO items VALUES ('{row}', '{body}')"),
        )
        .await;
    }
    let peer = Peer {
        remote: copy(&local).await,
        wire: Wire::default(),
    };
    (local, peer)
}

async fn reconcile(local: &Database, peer: &Peer) -> Result<Option<String>, String> {
    local
        .history_session()
        .reconcile_replica(
            peer,
            "scope".into(),
            "user".into(),
            Some("destination".into()),
            RECORDS,
            |_| async { Ok(()) },
        )
        .await
        .map_err(|error| format!("{error:?}"))
}

#[tokio::test]
async fn an_established_replica_transfers_only_changed_rows() {
    LocalSet::new()
        .run_until(async {
            let (local, peer) = replicas(200).await;
            execute(&local, "UPDATE items SET body = 'local' WHERE id = '1'").await;
            execute(
                &peer.remote,
                "UPDATE items SET body = 'remote' WHERE id = '2'",
            )
            .await;
            execute(&peer.remote, "DELETE FROM items WHERE id = '3'").await;
            execute(&local, "INSERT INTO items VALUES ('new', 'mine')").await;

            reconcile(&local, &peer).await.expect("reconcile");

            let query = "SELECT id, body FROM items WHERE id IN ('1', '2', '3', 'new') ORDER BY id";
            let expected = [["1", "local"], ["2", "remote"], ["new", "mine"]]
                .map(|row| row.map(Value::from).to_vec());
            assert_eq!(execute(&local, query).await, expected);
            assert_eq!(execute(&peer.remote, query).await, expected);
            assert_eq!(
                local.history_revision().await.expect("local revision"),
                peer.remote
                    .history_revision()
                    .await
                    .expect("remote revision")
            );
            // The databases hold about 200 KiB of rows.
            let moved = peer.wire.load(Ordering::Relaxed);
            assert!(moved < 40_000, "moved {moved} bytes");
        })
        .await;
}

#[tokio::test]
async fn rows_inserted_twice_under_one_identity_are_rejected() {
    LocalSet::new()
        .run_until(async {
            let (local, peer) = replicas(2).await;
            execute(&local, "INSERT INTO items VALUES ('same', 'local')").await;
            execute(&peer.remote, "INSERT INTO items VALUES ('same', 'remote')").await;
            let before = local.history_revision().await.expect("revision");

            let error = reconcile(&local, &peer).await.expect_err("reject");

            assert!(error.contains("identity collision"), "{error}");
            assert_eq!(local.history_revision().await.expect("revision"), before);
        })
        .await;
}

#[tokio::test]
async fn a_pristine_restore_enforces_the_record_policy() {
    LocalSet::new()
        .run_until(async {
            let (_, peer) = replicas(1).await;
            execute(&peer.remote, "CREATE TABLE unknown (id TEXT PRIMARY KEY)").await;
            let pristine = Database::in_memory();

            let error = reconcile(&pristine, &peer).await.expect_err("reject");

            assert!(error.contains("record policy"), "{error}");
            pristine
                .client()
                .execute_sql("SELECT * FROM items", None)
                .await
                .expect_err("nothing restored");
        })
        .await;
}

#[tokio::test]
async fn a_first_upload_runs_the_validator() {
    LocalSet::new()
        .run_until(async {
            let (local, _) = replicas(1).await;
            let peer = Peer {
                remote: Database::in_memory(),
                wire: Wire::default(),
            };

            let error = local
                .history_session()
                .reconcile_replica(
                    &peer,
                    "scope".into(),
                    "user".into(),
                    Some("destination".into()),
                    RECORDS,
                    |_| async { Err("invalid candidate".to_string()) },
                )
                .await
                .expect_err("reject");

            assert!(format!("{error:?}").contains("invalid candidate"));
            assert!(
                peer.remote
                    .initial_restore_is_eligible()
                    .await
                    .expect("empty destination")
            );
        })
        .await;
}
