use std::future::ready;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

use ofdb_sql::history::{HistoryPublication, SyncError};
use ofdb_sql::{Database, HistoryRecord, Migration, Row, Value};
use tokio::sync::mpsc;

use crate::{ChainError, ChainPeer, ChainTransport, EndpointKey, SyncTransport, Uuid};

const POLICY: &[HistoryRecord<'_>] = &[HistoryRecord {
    table: "items",
    identity: "id",
    stable: &[],
    envelope: &["envelope"],
    resolve_by: &[],
}];

const MIGRATED: &[HistoryRecord<'_>] = &[
    POLICY[0],
    HistoryRecord {
        table: "_ofdb_migrations",
        identity: "id",
        stable: &[],
        envelope: &["version", "description", "fingerprint", "execution_time"],
        resolve_by: &[],
    },
];

// Version 2 control frame kinds at the public transport seam.
const RESOLVED: u8 = 2;
const PINNED: u8 = 4;
const PUBLISH: u8 = 6;
const COMMIT: u8 = 8;
const PUBLISHED: u8 = 9;

fn control(frame: &[u8], kind: u8) -> bool {
    frame
        .strip_prefix(b"of-chain/sql-replica\x02")
        .and_then(|body| body.first())
        == Some(&kind)
}

type Hook<'a> = Box<dyn FnMut(&mut [u8]) -> io::Result<()> + Send + 'a>;

struct Link<'a> {
    tx: mpsc::Sender<Vec<u8>>,
    rx: mpsc::Receiver<Vec<u8>>,
    binding: [u8; 32],
    on_send: Option<Hook<'a>>,
    on_receive: Option<Hook<'a>>,
}

impl SyncTransport for Link<'_> {
    type Error = io::Error;

    async fn send(&mut self, mut frame: Vec<u8>) -> io::Result<()> {
        if let Some(hook) = self.on_send.as_mut() {
            hook(&mut frame)?;
        }
        self.tx
            .send(frame)
            .await
            .map_err(|_error| io::ErrorKind::BrokenPipe.into())
    }

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        let mut frame = self.rx.recv().await.ok_or(io::ErrorKind::UnexpectedEof)?;
        if let Some(hook) = self.on_receive.as_mut() {
            hook(&mut frame)?;
        }
        Ok(frame)
    }
}

impl ChainTransport for Link<'_> {
    fn channel_binding(&self) -> [u8; 32] {
        self.binding
    }
}

fn link<'a>() -> (Link<'a>, Link<'a>) {
    let (a, b_rx) = mpsc::channel(1);
    let (b, a_rx) = mpsc::channel(1);
    let mut binding = [0; 32];
    getrandom::fill(&mut binding).expect("channel binding");
    (
        Link {
            tx: a,
            rx: a_rx,
            binding,
            on_send: None,
            on_receive: None,
        },
        Link {
            tx: b,
            rx: b_rx,
            binding,
            on_send: None,
            on_receive: None,
        },
    )
}

fn peers() -> (ChainPeer, ChainPeer) {
    let chain = Uuid::new_v4();
    let peer = || {
        ChainPeer::new(
            chain,
            "example/encrypted-items/v1",
            EndpointKey::generate().expect("endpoint key"),
        )
        .expect("peer")
    };
    let (a, b) = (peer(), peer());
    a.approve(b.public_key()).expect("approve B");
    b.approve(a.public_key()).expect("approve A");
    if a.public_key() < b.public_key() {
        (a, b)
    } else {
        (b, a)
    }
}

async fn exchange(
    a: &ChainPeer,
    b: &ChainPeer,
    store: Uuid,
) -> (Result<(), ChainError>, Result<(), ChainError>) {
    let (x, y) = link();
    tokio::join!(
        a.synchronize(b.public_key(), store, x),
        b.synchronize(a.public_key(), store, y)
    )
}

async fn execute(db: &Database, sql: &str) -> Vec<Row> {
    db.client()
        .execute_sql(sql, None)
        .await
        .expect("fixture SQL")
        .pop()
        .expect("one result")
        .rows
}

async fn seed(db: &Database) {
    execute(
        db,
        "CREATE TABLE items (id TEXT PRIMARY KEY, envelope TEXT)",
    )
    .await;
    execute(db, "INSERT INTO items VALUES ('initial', 'encrypted')").await;
}

#[tokio::test]
async fn restores_missing_history_and_then_exchanges_trusted_edits() {
    let (mut a, mut b) = peers();
    let dir = tempfile::tempdir().expect("database directory");
    let left = Database::open(dir.path().join("left.redb")).expect("left database");
    let right = Database::open(dir.path().join("right.redb")).expect("right database");
    seed(&right).await;
    let store = Uuid::new_v4();
    a.register_validated_sql(store, left.clone(), POLICY, |db| async move {
        let rows = execute(&db, "SELECT envelope FROM items").await;
        (rows == [Row::new(vec![Value::from("encrypted")])])
            .then_some(())
            .ok_or_else(|| "invalid envelope".into())
    })
    .expect("register pristine database");
    b.register_validated_sql(store, right.clone(), POLICY, |_| ready(Ok(())))
        .expect("register source database");
    assert_eq!(exchange(&a, &b, store).await, (Ok(()), Ok(())));
    assert_eq!(
        execute(&left, "SELECT id FROM items").await,
        [Row::new(vec![Value::from("initial")])]
    );
    execute(
        &left,
        "INSERT INTO items VALUES ('offline', 'encrypted edit')",
    )
    .await;
    assert_eq!(exchange(&a, &b, store).await, (Ok(()), Ok(())));
    assert_eq!(
        execute(&right, "SELECT id FROM items ORDER BY id").await,
        [
            Row::new(vec![Value::from("initial")]),
            Row::new(vec![Value::from("offline")])
        ]
    );
}

struct Pair {
    dir: tempfile::TempDir,
    a: ChainPeer,
    b: ChainPeer,
    left: Database,
    right: Database,
    store: Uuid,
}

impl Pair {
    fn new() -> Self {
        let (a, b) = peers();
        let dir = tempfile::tempdir().expect("database directory");
        let left = Database::open(dir.path().join("left.redb")).expect("left database");
        let right = Database::open(dir.path().join("right.redb")).expect("right database");
        Self {
            dir,
            a,
            b,
            left,
            right,
            store: Uuid::new_v4(),
        }
    }

    async fn independent(&self) {
        for (db, sql) in [
            (
                &self.left,
                "INSERT INTO items VALUES ('left', 'encrypted left')",
            ),
            (
                &self.right,
                "INSERT INTO items VALUES ('right', 'encrypted right')",
            ),
        ] {
            db.client()
                .migrate(&[Migration::new(
                    1,
                    "items migration",
                    "CREATE TABLE items (id TEXT PRIMARY KEY, envelope TEXT)",
                )])
                .await
                .expect("migrate independently");
            execute(db, sql).await;
        }
    }
}

fn reopen(pair: Pair) -> Pair {
    let Pair {
        dir,
        a,
        b,
        left,
        right,
        store,
    } = pair;
    // Stand in for ChainTrust: retain only the identities, not Peer state or database handles.
    let retain_identity = |peer: ChainPeer| (peer.chain, peer.protocol, peer.key);
    let (chain, protocol, left_key) = retain_identity(a);
    let (_, _, right_key) = retain_identity(b);
    drop(left);
    drop(right);
    let a = ChainPeer::new(chain, &protocol, left_key).expect("recreate left peer");
    let b = ChainPeer::new(chain, &protocol, right_key).expect("recreate right peer");
    a.approve(b.public_key()).expect("restore left approval");
    b.approve(a.public_key()).expect("restore right approval");
    let left = Database::open_existing(dir.path().join("left.redb")).expect("reopen left");
    let right = Database::open_existing(dir.path().join("right.redb")).expect("reopen right");
    Pair {
        dir,
        a,
        b,
        left,
        right,
        store,
    }
}

async fn assert_ids(db: &Database, ids: &[&str]) {
    let expected = ids
        .iter()
        .map(|id| Row::new(vec![Value::from(*id)]))
        .collect::<Vec<_>>();
    assert_eq!(
        execute(db, "SELECT id FROM items ORDER BY id").await,
        expected
    );
}

#[tokio::test]
async fn merges_independently_applied_migrations_under_the_record_policy() {
    let mut pair = Pair::new();
    pair.independent().await;
    let approved = |db: Database| async move {
        let rows = execute(&db, "SELECT envelope FROM items ORDER BY id").await;
        let acceptable = [
            Row::new(vec![Value::from("encrypted left")]),
            Row::new(vec![Value::from("encrypted right")]),
        ];
        rows.iter()
            .all(|row| acceptable.contains(row))
            .then_some(())
            .ok_or_else(|| "invalid encrypted record".into())
    };
    pair.a
        .register_validated_sql(pair.store, pair.left.clone(), MIGRATED, approved)
        .expect("register left");
    pair.b
        .register_validated_sql(pair.store, pair.right.clone(), MIGRATED, approved)
        .expect("register right");
    assert_eq!(
        exchange(&pair.a, &pair.b, pair.store).await,
        (Ok(()), Ok(()))
    );
    assert_ids(&pair.left, &["left", "right"]).await;
    assert_ids(&pair.right, &["left", "right"]).await;
    for db in [&pair.left, &pair.right] {
        assert_eq!(
            execute(db, "SELECT version FROM _ofdb_migrations").await,
            [Row::new(vec![Value::from(1_i64)])]
        );
    }
}

#[tokio::test]
async fn responder_validation_rejects_without_either_peer_publishing() {
    let mut pair = Pair::new();
    pair.independent().await;
    pair.a
        .register_validated_sql(pair.store, pair.left.clone(), MIGRATED, |_| ready(Ok(())))
        .expect("register left");
    pair.b
        .register_validated_sql(pair.store, pair.right.clone(), MIGRATED, |db| async move {
            (execute(&db, "SELECT id FROM items").await.len() < 2)
                .then_some(())
                .ok_or_else(|| "reject merged candidate".into())
        })
        .expect("register right");
    let (a, b) = exchange(&pair.a, &pair.b, pair.store).await;
    assert!(a.is_err() && b.is_err());
    assert_ids(&pair.left, &["left"]).await;
    assert_ids(&pair.right, &["right"]).await;
}

#[tokio::test]
async fn stale_destination_stops_publication_and_retry_uses_fresh_history() {
    let mut pair = Pair::new();
    pair.independent().await;
    pair.a
        .register_validated_sql(pair.store, pair.left.clone(), MIGRATED, |_| ready(Ok(())))
        .expect("register left");
    let first = AtomicBool::new(true);
    let right = pair.right.clone();
    pair.b
        .register_validated_sql(pair.store, pair.right.clone(), MIGRATED, move |_| {
            let first = first.swap(false, Ordering::Relaxed);
            let right = right.clone();
            async move {
                if first {
                    execute(
                        &right,
                        "INSERT INTO items VALUES ('changed', 'local edit after pin')",
                    )
                    .await;
                }
                Ok(())
            }
        })
        .expect("register right");
    let (a, b) = exchange(&pair.a, &pair.b, pair.store).await;
    assert!(a.is_err() && b.is_err());
    assert_ids(&pair.left, &["left"]).await;
    assert_ids(&pair.right, &["changed", "right"]).await;

    let mut resolved = None;
    let (x, mut y) = link();
    y.on_send = Some(Box::new(|frame| {
        if control(frame, RESOLVED) {
            resolved = frame.last().copied();
        }
        Ok(())
    }));
    let (a, b) = tokio::join!(
        pair.a.synchronize(pair.b.public_key(), pair.store, x),
        pair.b.synchronize(pair.a.public_key(), pair.store, y)
    );
    assert_eq!((a, b), (Ok(()), Ok(())));
    assert_eq!(resolved, Some(0), "the abandoned operation never committed");
    assert_ids(&pair.left, &["changed", "left", "right"]).await;
}

#[tokio::test]
async fn restart_after_lost_receipt_resolves_real_commit_and_restages() {
    let mut pair = Pair::new();
    pair.independent().await;
    pair.a
        .register_validated_sql(pair.store, pair.left.clone(), MIGRATED, |_| ready(Ok(())))
        .expect("register left");
    pair.b
        .register_validated_sql(pair.store, pair.right.clone(), MIGRATED, |_| ready(Ok(())))
        .expect("register right");
    let (x, mut y) = link();
    y.on_send = Some(Box::new(|frame| {
        if control(frame, PUBLISHED) {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        Ok(())
    }));
    let (a, b) = tokio::join!(
        pair.a.synchronize(pair.b.public_key(), pair.store, x),
        pair.b.synchronize(pair.a.public_key(), pair.store, y)
    );
    assert!(a.is_err() && b.is_err());
    assert_ids(&pair.left, &["left"]).await;
    assert_ids(&pair.right, &["left", "right"]).await;
    let mut pair = reopen(pair);
    pair.a
        .register_validated_sql(pair.store, pair.left.clone(), MIGRATED, |_| ready(Ok(())))
        .expect("restore left registration");
    pair.b
        .register_validated_sql(pair.store, pair.right.clone(), MIGRATED, |_| ready(Ok(())))
        .expect("restore right registration");
    execute(
        &pair.left,
        "INSERT INTO items VALUES ('fresh', 'after lost receipt')",
    )
    .await;

    let mut resolved = None;
    let (x, mut y) = link();
    y.on_send = Some(Box::new(|frame| {
        if control(frame, RESOLVED) {
            resolved = frame.last().copied();
        }
        Ok(())
    }));
    let (a, b) = tokio::join!(
        pair.a.synchronize(pair.b.public_key(), pair.store, x),
        pair.b.synchronize(pair.a.public_key(), pair.store, y)
    );
    assert_eq!((a, b), (Ok(()), Ok(())));
    assert_eq!(
        resolved,
        Some(1),
        "retry looked up the exact persisted success"
    );
    assert_ids(&pair.left, &["fresh", "left", "right"]).await;
    assert_ids(&pair.right, &["fresh", "left", "right"]).await;
}

#[tokio::test]
async fn rejects_a_snapshot_that_does_not_match_the_pinned_revision() {
    let mut pair = Pair::new();
    seed(&pair.left).await;
    pair.a
        .register_validated_sql(pair.store, pair.left.clone(), POLICY, |_| ready(Ok(())))
        .expect("register source");
    pair.b
        .register_validated_sql(pair.store, pair.right.clone(), POLICY, |_| ready(Ok(())))
        .expect("register pristine destination");
    let (x, mut y) = link();
    y.on_send = Some(Box::new(|frame| {
        if control(frame, PINNED) {
            *frame.last_mut().expect("revision byte") ^= 1;
        }
        Ok(())
    }));
    let (a, b) = tokio::join!(
        pair.a.synchronize(pair.b.public_key(), pair.store, x),
        pair.b.synchronize(pair.a.public_key(), pair.store, y)
    );
    assert!(a.is_err() && b.is_err());
    assert!(
        pair.right
            .pin_native_replica()
            .await
            .expect("pin destination")
            .0
            .initial_restore_is_eligible()
            .await
            .expect("pristine history")
    );
    assert_eq!(
        exchange(&pair.a, &pair.b, pair.store).await,
        (Ok(()), Ok(()))
    );
    assert_ids(&pair.right, &["initial"]).await;
}

#[tokio::test]
async fn revocation_fences_a_prepared_publication_even_after_reapproval() {
    let mut pair = Pair::new();
    pair.independent().await;
    pair.a
        .register_validated_sql(pair.store, pair.left.clone(), MIGRATED, |_| ready(Ok(())))
        .expect("register left");
    pair.b
        .register_validated_sql(pair.store, pair.right.clone(), MIGRATED, |_| ready(Ok(())))
        .expect("register right");
    let (x, mut y) = link();
    y.on_receive = Some(Box::new(|frame| {
        if control(frame, COMMIT) {
            pair.b.revoke(pair.a.public_key());
            pair.b.approve(pair.a.public_key()).expect("reapprove peer");
        }
        Ok(())
    }));
    let (a, b) = tokio::join!(
        pair.a.synchronize(pair.b.public_key(), pair.store, x),
        pair.b.synchronize(pair.a.public_key(), pair.store, y)
    );
    assert!(a.is_err() && b.is_err());
    assert_ids(&pair.left, &["left"]).await;
    assert_ids(&pair.right, &["right"]).await;
    assert_eq!(
        exchange(&pair.a, &pair.b, pair.store).await,
        (Ok(()), Ok(()))
    );
}

#[tokio::test]
async fn reopened_destination_retains_exact_receipts_and_cancelled_operations() {
    let pair = Pair::new();
    seed(&pair.left).await;
    let (stage, candidate) = pair.left.pin_native_replica().await.expect("pin source");
    let expected = pair.right.history_revision().await.expect("empty revision");
    let published = HistoryPublication {
        operation: Uuid::new_v4(),
        expected,
        candidate,
    };
    let cancelled = HistoryPublication {
        operation: Uuid::new_v4(),
        expected: candidate,
        candidate,
    };
    pair.right
        .publish_native_replica(
            &stage,
            expected,
            candidate,
            Some(published.operation),
            || Ok(()),
        )
        .await
        .expect("guarded publication");
    assert!(
        !pair
            .right
            .resolve_history_publication(cancelled, || ready(Ok(())))
            .await
            .expect("cancel absent operation")
    );
    drop(pair.right);
    let reopened =
        Database::open_existing(pair.dir.path().join("right.redb")).expect("reopen destination");
    assert!(
        reopened
            .check_history_publication(published)
            .await
            .expect("read real receipt")
    );
    assert!(
        reopened
            .resolve_history_publication(published, || ready(Ok(())))
            .await
            .expect("resolve to the durable receipt")
    );
    let reused = HistoryPublication {
        expected: candidate,
        ..published
    };
    assert!(matches!(
        reopened.check_history_publication(reused).await,
        Err(SyncError::PublicationAlreadyUsed)
    ));
    for operation in [published.operation, cancelled.operation] {
        assert!(matches!(
            reopened
                .publish_native_replica(&stage, candidate, candidate, Some(operation), || Ok(()))
                .await,
            Err(SyncError::PublicationAlreadyUsed)
        ));
    }
    assert_ids(&reopened, &["initial"]).await;
}

#[tokio::test]
async fn identical_histories_do_not_start_a_publication() {
    let mut pair = Pair::new();
    seed(&pair.left).await;
    let (stage, revision) = pair.left.pin_native_replica().await.expect("pin source");
    let expected = pair.right.history_revision().await.expect("empty revision");
    pair.right
        .publish_native_replica(&stage, expected, revision, None, || Ok(()))
        .await
        .expect("copy identical history");
    pair.a
        .register_validated_sql(pair.store, pair.left.clone(), MIGRATED, |_| ready(Ok(())))
        .expect("register left");
    pair.b
        .register_validated_sql(pair.store, pair.right.clone(), MIGRATED, |_| ready(Ok(())))
        .expect("register right");
    let (mut x, mut right) = link();
    let reject_publish = |frame: &mut [u8]| {
        if control(frame, PUBLISH) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(())
    };
    x.on_send = Some(Box::new(reject_publish));
    right.on_send = Some(Box::new(reject_publish));
    assert_eq!(
        tokio::join!(
            pair.a.synchronize(pair.b.public_key(), pair.store, x),
            pair.b.synchronize(pair.a.public_key(), pair.store, right),
        ),
        (Ok(()), Ok(()))
    );
}

#[tokio::test]
async fn a_new_session_rejects_an_abandoned_operation_even_with_the_same_history() {
    use crate::replica_wire::Control;

    let mut pair = Pair::new();
    pair.independent().await;
    pair.a
        .register_validated_sql(pair.store, pair.left.clone(), MIGRATED, |_| ready(Ok(())))
        .expect("register left");
    pair.b
        .register_validated_sql(pair.store, pair.right.clone(), MIGRATED, |_| ready(Ok(())))
        .expect("register right");
    let prefix = b"of-chain/sql-replica\x02";
    let mut abandoned = None;
    let (mut x, y) = link();
    x.on_send = Some(Box::new(|frame| {
        if control(frame, PUBLISH) {
            let Control::Publish(publication) =
                postcard::from_bytes(&frame[prefix.len()..]).expect("decode publication")
            else {
                panic!("expected publication");
            };
            abandoned = Some(publication.operation);
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        Ok(())
    }));
    let (a, b) = tokio::join!(
        pair.a.synchronize(pair.b.public_key(), pair.store, x),
        pair.b.synchronize(pair.a.public_key(), pair.store, y),
    );
    assert!(a.is_err() && b.is_err());

    let abandoned = abandoned.expect("captured operation");
    let (mut x, y) = link();
    x.on_receive = Some(Box::new(|frame| {
        if control(frame, PINNED) {
            let Control::Pinned(operation, revision) =
                postcard::from_bytes(&frame[prefix.len()..]).expect("decode pin")
            else {
                panic!("expected pin");
            };
            assert_ne!(operation, abandoned);
            postcard::to_slice(
                &Control::Pinned(abandoned, revision),
                &mut frame[prefix.len()..],
            )
            .expect("replace operation in pin");
        }
        Ok(())
    }));
    let (a, b) = tokio::join!(
        pair.a.synchronize(pair.b.public_key(), pair.store, x),
        pair.b.synchronize(pair.a.public_key(), pair.store, y),
    );
    assert!(a.is_err());
    assert_eq!(b, Err(ChainError::Denied));
    assert_ids(&pair.right, &["right"]).await;
    assert_eq!(
        exchange(&pair.a, &pair.b, pair.store).await,
        (Ok(()), Ok(()))
    );
}
