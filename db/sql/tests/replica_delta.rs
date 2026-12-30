#![cfg(all(feature = "sql", feature = "validated-history", feature = "in-memory"))]
#![allow(
    clippy::large_futures,
    clippy::unused_async_trait_impl,
    reason = "test harness"
)]

use core::{
    convert::Infallible,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::sync::{Arc, Mutex};

use ofdb_sql::{
    Database, HistoryRecord, HistoryReplicaChannel, HistoryReplicaPeer, ReplicaIntent,
    ReplicaReceipt, Value,
    history::{
        HistoryPublication, HistoryRevision, PROTOCOL_VERSION, PullSide, SelectionMode,
        SessionConfig, StateDigest, SyncError, SyncHello, SyncKey, SyncMessage, SyncTransport,
        encode_frame, history_revision,
    },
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

const REFERENCES: HistoryRecord<'_> = HistoryRecord {
    table: "a_refs",
    identity: "id",
    stable: &[],
    envelope: &["item"],
    resolve_by: &[],
};

const WITH_REFERENCES: &[HistoryRecord<'_>] = &[RECORDS[0], REFERENCES];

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

type Served = JoinHandle<Result<ReplicaReceipt, String>>;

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

    async fn receipt(&self) -> Result<ReplicaReceipt, String> {
        let served = self.1.lock().expect("served session").take();
        match served {
            Some(served) => served.await.map_err(|error| error.to_string())?,
            None => Ok(ReplicaReceipt::default()),
        }
    }
}

/// A server that offers one page and always pauses after it.
fn stalled_page() -> Vec<Vec<u8>> {
    let after = SyncKey::Row {
        table: "items".into(),
        row: uuid::uuid!("01900000-0000-7000-8000-000000000000"),
    };
    [
        SyncMessage::Hello(SyncHello {
            protocol_version: PROTOCOL_VERSION,
            max_frame_bytes: 1024 * 1024 - 4096,
            selection_mode: SelectionMode::All,
            resumable: true,
            pull_side: PullSide::Server,
            cursor: None,
            catalog_digest: StateDigest([0; 32]),
        }),
        SyncMessage::RangeDigestsEnd {
            page_end: Some(after),
            has_more: true,
        },
        SyncMessage::PhaseEnd,
        SyncMessage::PhaseEnd,
        SyncMessage::PhaseEnd,
        SyncMessage::RequestSnapshots {
            tables: Vec::new(),
            requests: Vec::new(),
            is_final: true,
        },
        SyncMessage::PhaseEnd,
        SyncMessage::PageContinue {
            next_after: None,
            pause: true,
        },
    ]
    .iter()
    .map(|message| encode_frame(message).expect("encode scripted frame"))
    .collect()
}

struct Peer {
    remote: Database,
    /// Serves as Storage does, from a native Replica.
    native: bool,
    wire: Wire,
    /// A replica that is written whenever the session checks its activity after a
    /// publication was sent.
    busy: Option<Database>,
    published: AtomicBool,
    writes: AtomicUsize,
    /// Edits made to the peer, one before each later pull session.
    churn: AtomicUsize,
    pulls: AtomicUsize,
    /// Serves every pull with the same unfinished page.
    stalled: bool,
    /// Also admits the reference table, and requires every reference to resolve.
    references: bool,
}

impl HistoryReplicaPeer for Peer {
    type Error = String;
    type Channel = Channel;

    fn active(&self) -> bool {
        if let Some(local) = &self.busy
            && self.published.load(Ordering::Relaxed)
        {
            let write = self.writes.fetch_add(1, Ordering::Relaxed);
            futures::executor::block_on(execute(
                local,
                &format!("INSERT INTO items VALUES ('busy-{write}', 'x')"),
            ));
        }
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
        if matches!(intent, ReplicaIntent::Publish { .. }) {
            self.published.store(true, Ordering::Relaxed);
        }
        let references = self.references;
        if matches!(intent, ReplicaIntent::Pull { .. })
            && self.pulls.fetch_add(1, Ordering::Relaxed) > 0
            && self
                .churn
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |left| {
                    left.checked_sub(1)
                })
                .is_ok()
        {
            // The first row by identity is in a page that was already pulled.
            execute(&self.remote, "UPDATE items SET body = X'00' WHERE id = '0'").await;
        }
        let publication = match intent {
            ReplicaIntent::Pull { .. } if self.stalled => {
                let (script, scripted) = channel(64);
                for frame in stalled_page() {
                    script.send(frame).await.expect("queue the script");
                }
                let served = spawn_local(async move {
                    drop(script);
                    Ok(ReplicaReceipt {
                        revision: Some(history_revision(&[])),
                        cursor: None,
                    })
                });
                let (discard, _) = channel(1);
                return Ok(Channel(
                    Pipe(discard, scripted, Wire::default()),
                    Mutex::new(Some(served)),
                ));
            }
            ReplicaIntent::Pull { since, .. } if self.native => {
                let served = spawn_local(async move {
                    remote
                        .history_session()
                        .serve_pull(&mut pipe, &SessionConfig::default(), since.as_deref())
                        .await
                        .map(|(_, revision, watermark)| ReplicaReceipt {
                            revision: Some(revision),
                            cursor: watermark,
                        })
                        .map_err(|error| format!("{error:?}"))
                });
                return Ok(Channel(
                    Pipe(request, reply, Wire::clone(&self.wire)),
                    Mutex::new(Some(served)),
                ));
            }
            ReplicaIntent::Pull { agreed, .. } => {
                let served = spawn_local(async move {
                    remote
                        .history_session()
                        .serve_replica_snapshot(
                            &mut pipe,
                            "client",
                            agreed,
                            || Ok(()),
                            |error| error.to_string(),
                        )
                        .await
                        .map(|revision| ReplicaReceipt {
                            revision: Some(revision),
                            cursor: None,
                        })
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
                    "client",
                    publication,
                    if references { WITH_REFERENCES } else { RECORDS },
                    || Ok(()),
                    |candidate| async move {
                        if references {
                            references_resolve(candidate).await
                        } else {
                            Ok(())
                        }
                    },
                    |error| error.to_string(),
                )
                .await
                .map(|()| ReplicaReceipt::default())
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
    fill(&local, rows).await;
    let peer = Peer {
        remote: copy(&local).await,
        native: false,
        wire: Wire::default(),
        references: false,
        busy: None,
        published: AtomicBool::new(false),
        writes: AtomicUsize::new(0),
        churn: AtomicUsize::new(0),
        pulls: AtomicUsize::new(0),
        stalled: false,
    };
    (local, peer)
}

async fn fill(local: &Database, rows: usize) {
    execute(local, "CREATE TABLE items (id TEXT PRIMARY KEY, body TEXT)").await;
    for row in 0..rows {
        let body = (0..32)
            .map(|_| uuid::Uuid::new_v4().simple().to_string())
            .collect::<String>();
        execute(
            local,
            &format!("INSERT INTO items VALUES ('{row}', '{body}')"),
        )
        .await;
    }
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
async fn an_established_replica_compares_only_rows_changed_since_its_checkpoint() {
    LocalSet::new()
        .run_until(async {
            let (local, peer) = replicas(2_000).await;
            reconcile(&local, &peer).await.expect("first round");

            let before = peer.wire.load(Ordering::Relaxed);
            reconcile(&local, &peer).await.expect("idle round");
            let idle = peer.wire.load(Ordering::Relaxed) - before;
            assert!(idle < 600, "idle round moved {idle} bytes");

            execute(&local, "UPDATE items SET body = 'local' WHERE id = '1'").await;
            execute(
                &peer.remote,
                "UPDATE items SET body = 'remote' WHERE id = '2'",
            )
            .await;
            execute(&local, "INSERT INTO items VALUES ('new', 'mine')").await;
            execute(&peer.remote, "DELETE FROM items WHERE id = '3'").await;
            let before = peer.wire.load(Ordering::Relaxed);
            reconcile(&local, &peer).await.expect("changed round");
            let changed = peer.wire.load(Ordering::Relaxed) - before;
            // A full compare of 2,000 row digests moves about 100 KiB.
            assert!(changed < 20_000, "four edits moved {changed} bytes");
            assert_eq!(
                local.history_revision().await.expect("local revision"),
                peer.remote
                    .history_revision()
                    .await
                    .expect("remote revision")
            );
        })
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_native_peer_compares_only_rows_changed_since_its_watermark() {
    LocalSet::new()
        .run_until(async {
            let directory = tempfile::tempdir().expect("directory");
            let native = Database::open(directory.path().join("native.redb")).expect("native");
            fill(&native, 2_000).await;
            let local = copy(&native).await;
            let peer = Peer {
                remote: native,
                native: true,
                wire: Wire::default(),
                references: false,
                busy: None,
                published: AtomicBool::new(false),
                writes: AtomicUsize::new(0),
                churn: AtomicUsize::new(0),
                pulls: AtomicUsize::new(0),
                stalled: false,
            };
            reconcile(&local, &peer).await.expect("first round");

            let before = peer.wire.load(Ordering::Relaxed);
            reconcile(&local, &peer).await.expect("idle round");
            let idle = peer.wire.load(Ordering::Relaxed) - before;
            assert!(idle < 600, "idle round moved {idle} bytes");

            execute(
                &peer.remote,
                "UPDATE items SET body = 'remote' WHERE id = '2'",
            )
            .await;
            let before = peer.wire.load(Ordering::Relaxed);
            reconcile(&local, &peer).await.expect("changed round");
            let changed = peer.wire.load(Ordering::Relaxed) - before;
            assert!(changed < 20_000, "one edit moved {changed} bytes");
            assert_eq!(
                local.history_revision().await.expect("local revision"),
                peer.remote
                    .history_revision()
                    .await
                    .expect("remote revision")
            );
        })
        .await;
}

/// A direct peer's rows are new to Storage, so they wake the upload that Storage sync watches.
#[tokio::test]
async fn rows_from_a_direct_peer_count_as_local_commits_on_both_sides() {
    LocalSet::new()
        .run_until(async {
            let (local, peer) = replicas(2).await;
            execute(&local, "UPDATE items SET body = 'local' WHERE id = '0'").await;
            execute(
                &peer.remote,
                "UPDATE items SET body = 'remote' WHERE id = '1'",
            )
            .await;
            let mut near = local.subscribe_local_commits().expect("local commits");
            let mut far = peer.remote.subscribe_local_commits().expect("peer commits");
            let _ = (near.pending(), far.pending());
            let (near_before, far_before) = (near.pending(), far.pending());
            near.acknowledge(&near_before);
            far.acknowledge(&far_before);

            local
                .history_session()
                .for_direct_peer()
                .reconcile_replica(
                    &peer,
                    "scope".into(),
                    "user".into(),
                    Some("destination".into()),
                    RECORDS,
                    |_| async { Ok(()) },
                )
                .await
                .expect("reconcile");

            assert!(!near.pending().invalidations().is_empty(), "initiator");
            assert!(!far.pending().invalidations().is_empty(), "responder");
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
                native: false,
                wire: Wire::default(),
                references: false,
                busy: None,
                published: AtomicBool::new(false),
                writes: AtomicUsize::new(0),
                churn: AtomicUsize::new(0),
                pulls: AtomicUsize::new(0),
                stalled: false,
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

/// 75 MiB of random bytes: above one session's 64 MiB budget, and incompressible.
async fn fill_large(database: &Database, rows: usize) {
    execute(
        database,
        "CREATE TABLE items (id TEXT PRIMARY KEY, body BLOB)",
    )
    .await;
    for row in 0..rows {
        let body = (0..8 * 1024)
            .map(|_| uuid::Uuid::new_v4().simple().to_string())
            .collect::<String>();
        execute(
            database,
            &format!("INSERT INTO items VALUES ('{row}', X'{body}')"),
        )
        .await;
    }
}

async fn assert_converged(local: &Database, remote: &Database) {
    assert_eq!(
        local.history_revision().await.expect("local revision"),
        remote.history_revision().await.expect("remote revision")
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "capacity: moves 75 MiB of rows; run with --ignored"]
async fn a_replica_above_one_session_budget_restores_from_storage() {
    LocalSet::new()
        .run_until(async {
            let directory = tempfile::tempdir().expect("directory");
            let native = Database::open(directory.path().join("native.redb")).expect("native");
            fill_large(&native, 600).await;
            let local = Database::in_memory();
            let peer = Peer {
                remote: native,
                native: true,
                wire: Wire::default(),
                references: false,
                busy: None,
                published: AtomicBool::new(false),
                writes: AtomicUsize::new(0),
                churn: AtomicUsize::new(0),
                pulls: AtomicUsize::new(0),
                stalled: false,
            };

            reconcile(&local, &peer).await.expect("restore");

            assert_converged(&local, &peer.remote).await;
        })
        .await;
}

#[tokio::test]
#[ignore = "capacity: moves 75 MiB of rows; run with --ignored"]
async fn a_replica_above_one_session_budget_uploads_first() {
    LocalSet::new()
        .run_until(async {
            let local = Database::in_memory();
            fill_large(&local, 600).await;
            let peer = Peer {
                remote: Database::in_memory(),
                native: false,
                wire: Wire::default(),
                references: false,
                busy: None,
                published: AtomicBool::new(false),
                writes: AtomicUsize::new(0),
                churn: AtomicUsize::new(0),
                pulls: AtomicUsize::new(0),
                stalled: false,
            };

            reconcile(&local, &peer).await.expect("upload");

            assert_converged(&local, &peer.remote).await;
        })
        .await;
}

/// A local write lands during every attempt to publish the candidate.
#[tokio::test]
async fn a_publication_that_never_lands_is_not_recorded_as_agreed() {
    LocalSet::new()
        .run_until(async {
            let (local, mut peer) = replicas(2).await;
            execute(
                &peer.remote,
                "UPDATE items SET body = 'remote' WHERE id = '1'",
            )
            .await;
            execute(&local, "UPDATE items SET body = 'local' WHERE id = '0'").await;
            peer.busy = Some(local.clone());

            let outcome = reconcile(&local, &peer).await;

            let error = outcome.expect_err("an unpublished candidate is not agreed");
            assert!(error.starts_with("Publication"), "{error}");
            peer.busy = None;
            reconcile(&local, &peer).await.expect("quiet round");
            assert_converged(&local, &peer.remote).await;
        })
        .await;
}

/// Every reference names a stored item, so no part of an upload is valid alone.
async fn references_resolve(candidate: Database) -> Result<(), String> {
    let items = execute(&candidate, "SELECT id FROM items").await;
    for reference in execute(&candidate, "SELECT item FROM a_refs").await {
        if !items.contains(&reference) {
            return Err("unresolved reference".into());
        }
    }
    Ok(())
}

#[tokio::test]
#[ignore = "capacity: moves 40 MiB of rows; run with --ignored"]
async fn a_direct_peer_validates_an_upload_above_one_part_as_a_whole() {
    LocalSet::new()
        .run_until(async {
            let local = Database::in_memory();
            execute(
                &local,
                "CREATE TABLE a_refs (id TEXT PRIMARY KEY, item TEXT)",
            )
            .await;
            fill_large(&local, 320).await;
            execute(&local, "INSERT INTO a_refs VALUES ('first', '319')").await;
            let peer = Peer {
                remote: Database::in_memory(),
                native: false,
                wire: Wire::default(),
                references: true,
                busy: None,
                published: AtomicBool::new(false),
                writes: AtomicUsize::new(0),
                churn: AtomicUsize::new(0),
                pulls: AtomicUsize::new(0),
                stalled: false,
            };

            local
                .history_session()
                .for_direct_peer()
                .reconcile_replica(
                    &peer,
                    "scope".into(),
                    "user".into(),
                    Some("destination".into()),
                    WITH_REFERENCES,
                    references_resolve,
                )
                .await
                .expect("upload");

            assert_converged(&local, &peer.remote).await;
        })
        .await;
}

#[tokio::test]
async fn a_pull_whose_position_stops_advancing_fails() {
    LocalSet::new()
        .run_until(async {
            let (local, mut peer) = replicas(1).await;
            peer.stalled = true;

            let error = tokio::time::timeout(
                core::time::Duration::from_secs(10),
                reconcile(&local, &peer),
            )
            .await
            .expect("the pull ends")
            .expect_err("a stalled pull");

            assert!(error.contains("did not advance"), "{error}");
        })
        .await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "capacity: moves 75 MiB of rows; run with --ignored"]
async fn a_paged_pull_keeps_its_pages_while_the_source_is_written() {
    LocalSet::new()
        .run_until(async {
            let directory = tempfile::tempdir().expect("directory");
            let native = Database::open(directory.path().join("native.redb")).expect("native");
            fill_large(&native, 600).await;
            let local = Database::in_memory();
            let peer = Peer {
                remote: native,
                native: true,
                churn: AtomicUsize::new(2),
                ..replicas(0).await.1
            };

            reconcile(&local, &peer).await.expect("restore");

            assert_eq!(peer.churn.load(Ordering::Relaxed), 0);
            assert_converged(&local, &peer.remote).await;
            // Restarting would move the rows once for every edit.
            let moved = peer.wire.load(Ordering::Relaxed);
            assert!(moved < 120 * 1024 * 1024, "moved {moved} bytes");
        })
        .await;
}

/// A new login takes over the checkpoint, so old logins leave nothing behind.
#[tokio::test]
async fn a_new_login_replaces_the_checkpoint_of_the_old_one() {
    LocalSet::new()
        .run_until(async {
            let (local, peer) = replicas(200).await;
            let round = async |login: &str| {
                let before = peer.wire.load(Ordering::Relaxed);
                local
                    .history_session()
                    .reconcile_replica(
                        &peer,
                        "scope".into(),
                        login.into(),
                        Some("destination".into()),
                        RECORDS,
                        |_| async { Ok(()) },
                    )
                    .await
                    .expect("reconcile");
                peer.wire.load(Ordering::Relaxed) - before
            };
            round("first").await;
            let idle = round("first").await;
            assert!(idle < 600, "idle round moved {idle} bytes");
            round("second").await;

            let returned = round("first").await;

            assert!(returned > idle, "the old entry was still there");
        })
        .await;
}
