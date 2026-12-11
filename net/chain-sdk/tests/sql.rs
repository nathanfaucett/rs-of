use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use of_chain_sdk::{ChainError, ChainPeer, ChainTransport, EndpointKey, SyncTransport, Uuid};
use ofdb_sql::{Database, QueryResult, Row, SqlTranslator};
use tokio::sync::mpsc;
use tokio::time::timeout;

#[derive(Clone, Copy, PartialEq, Eq)]
enum LinkMode {
    Normal,
    AdmissionOnly,
    NoHistory,
    FailHistory,
}

struct Link {
    tx: mpsc::Sender<Vec<u8>>,
    rx: mpsc::Receiver<Vec<u8>>,
    binding: [u8; 32],
    mode: LinkMode,
    proof: Arc<Mutex<Option<Vec<u8>>>>,
    replay: Option<Vec<u8>>,
    attached: bool,
}

impl SyncTransport for Link {
    type Error = io::Error;

    async fn send(&mut self, mut frame: Vec<u8>) -> io::Result<()> {
        assert!(frame.len() <= 1024 * 1024);
        if self.mode == LinkMode::AdmissionOnly {
            assert!(
                frame.starts_with(b"of-chain/admission") || frame.len() == 64,
                "sent store attachment or history before mutual admission"
            );
        }
        if frame.len() == 64 && !frame.starts_with(b"of-chain/") {
            let mut proof = self.proof.lock().expect("proof capture");
            if proof.is_none() {
                if let Some(old) = self.replay.take() {
                    frame = old;
                }
                *proof = Some(frame.clone());
            }
        }
        assert!(
            !(self.mode == LinkMode::NoHistory && self.attached),
            "SQL history before attachment agreement"
        );
        if self.mode == LinkMode::FailHistory && self.attached {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.attached |= frame.starts_with(b"of-chain/sql");
        self.tx
            .send(frame)
            .await
            .map_err(|_error| io::ErrorKind::BrokenPipe.into())
    }

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        self.rx
            .recv()
            .await
            .ok_or_else(|| io::ErrorKind::UnexpectedEof.into())
    }
}

impl ChainTransport for Link {
    fn channel_binding(&self) -> [u8; 32] {
        self.binding
    }
}

fn link() -> (Link, Link) {
    let (a, b_rx) = mpsc::channel(1);
    let (b, a_rx) = mpsc::channel(1);
    let mut binding = [0; 32];
    getrandom::fill(&mut binding).expect("session binding");
    let end = |tx, rx| Link {
        tx,
        rx,
        binding,
        mode: LinkMode::Normal,
        proof: Arc::default(),
        replay: None,
        attached: false,
    };
    (end(a, a_rx), end(b, b_rx))
}

fn peer(chain: Uuid, protocol: &str) -> ChainPeer {
    ChainPeer::new(
        chain,
        protocol,
        EndpointKey::generate().expect("endpoint key"),
    )
    .expect("peer")
}

async fn execute(db: &Database, sql: &str) -> QueryResult {
    db.client()
        .translate_and_execute(sql, &SqlTranslator)
        .await
        .expect("execute SQL")
        .remove(0)
}

#[tokio::test]
async fn mutually_approved_peers_exchange_independent_offline_edits() {
    let chain = Uuid::new_v4();
    let store = Uuid::new_v4();
    let mut alice = peer(chain, "example/vault");
    let mut bob = peer(chain, "example/vault");
    alice.approve(bob.public_key()).expect("approve B");
    bob.approve(alice.public_key()).expect("approve A");
    let left = Database::in_memory();
    let right = Database::in_memory();
    execute(&left, "CREATE TABLE items (id UUID PRIMARY KEY, name TEXT)").await;
    alice
        .register_sql(store, left.clone())
        .expect("register left");
    bob.register_sql(store, right.clone())
        .expect("register right");
    let (alice_link, bob_link) = link();
    let (alice_result, bob_result) = tokio::join!(
        alice.synchronize(bob.public_key(), store, alice_link),
        bob.synchronize(alice.public_key(), store, bob_link)
    );
    alice_result.expect("establish left");
    bob_result.expect("establish right");
    execute(&left, "INSERT INTO items (name) VALUES ('left')").await;
    execute(&right, "INSERT INTO items (name) VALUES ('right')").await;
    let (mut alice_link, mut bob_link) = link();
    alice_link.mode = LinkMode::FailHistory;
    bob_link.mode = LinkMode::FailHistory;
    let (alice_result, bob_result) = tokio::join!(
        alice.synchronize(bob.public_key(), store, alice_link),
        bob.synchronize(alice.public_key(), store, bob_link)
    );
    assert_eq!(alice_result, Err(ChainError::ExchangeFailed));
    assert_eq!(bob_result, Err(ChainError::ExchangeFailed));
    let (alice_link, bob_link) = link();
    let (alice_result, bob_result) = tokio::join!(
        alice.synchronize(bob.public_key(), store, alice_link),
        bob.synchronize(alice.public_key(), store, bob_link)
    );
    alice_result.expect("reconcile left");
    bob_result.expect("reconcile right");
    for db in [&left, &right] {
        let rows = execute(db, "SELECT name FROM items ORDER BY name").await;
        assert_eq!(rows.rows, [Row::from(["left"]), Row::from(["right"])]);
    }
}

fn registered_peer(chain: Uuid, protocol: &str, id: Uuid) -> ChainPeer {
    let mut peer = peer(chain, protocol);
    peer.register_sql(id, Database::in_memory())
        .expect("register SQL store");
    peer
}

async fn denied_without_store_frames(
    a: &ChainPeer,
    b: &ChainPeer,
    id: Uuid,
    mut x: Link,
    mut y: Link,
) {
    x.mode = LinkMode::AdmissionOnly;
    y.mode = LinkMode::AdmissionOnly;
    let results = tokio::join!(
        a.synchronize(b.public_key(), id, x),
        b.synchronize(a.public_key(), id, y)
    );
    for result in <[_; 2]>::from(results) {
        let error = result.expect_err("denied before store exchange");
        assert_eq!(error, ChainError::Denied);
        assert_eq!(error.to_string(), "Chain admission denied");
    }
}

fn approve_pair(a: &ChainPeer, b: &ChainPeer) {
    a.approve(b.public_key()).expect("approve peer at A");
    b.approve(a.public_key()).expect("approve peer at B");
}

async fn exchange(a: &ChainPeer, b: &ChainPeer, store: Uuid) {
    let (x, y) = link();
    let (left, right) = tokio::join!(
        a.synchronize(b.public_key(), store, x),
        b.synchronize(a.public_key(), store, y)
    );
    left.expect("exchange at first peer");
    right.expect("exchange at second peer");
}

#[tokio::test]
async fn independent_acls_deny_direct_sessions_not_onward_history() {
    let chain = Uuid::new_v4();
    let store = Uuid::new_v4();
    let mut a = peer(chain, "example/vault");
    let mut b = peer(chain, "example/vault");
    let mut c = peer(chain, "example/vault");
    approve_pair(&a, &b);
    approve_pair(&b, &c);

    let a_db = Database::in_memory();
    let c_db = Database::in_memory();
    let query = "SELECT name FROM items ORDER BY name";
    execute(&a_db, "CREATE TABLE items (id UUID PRIMARY KEY, name TEXT)").await;
    a.register_sql(store, a_db.clone()).expect("register A");
    b.register_sql(store, Database::in_memory())
        .expect("register B");
    c.register_sql(store, c_db.clone()).expect("register C");
    exchange(&a, &b, store).await;
    exchange(&b, &c, store).await;

    execute(&a_db, "INSERT INTO items (name) VALUES ('from A')").await;
    let (x, y) = link();
    denied_without_store_frames(&a, &c, store, x, y).await;
    assert!(execute(&c_db, query).await.rows.is_empty());

    exchange(&a, &b, store).await;
    a.revoke(b.public_key());
    execute(
        &a_db,
        "INSERT INTO items (name) VALUES ('after revocation')",
    )
    .await;
    let (x, y) = link();
    denied_without_store_frames(&b, &a, store, x, y).await;
    exchange(&b, &c, store).await;
    assert_eq!(execute(&c_db, query).await.rows, [Row::from(["from A"])]);
}

#[tokio::test]
async fn separate_chains_deny_onward_history_even_with_matching_store_id() {
    let first = Uuid::new_v4();
    let second = Uuid::new_v4();
    let store = Uuid::new_v4();
    let mut a = peer(first, "example/vault");
    let mut b_first = peer(first, "example/vault");
    let mut b_second = peer(second, "example/vault");
    let mut c = peer(second, "example/vault");
    approve_pair(&a, &b_first);
    approve_pair(&b_first, &c);
    approve_pair(&b_second, &c);

    let a_db = Database::in_memory();
    let b_first_db = Database::in_memory();
    let b_second_db = Database::in_memory();
    let c_db = Database::in_memory();
    let query = "SELECT name FROM items ORDER BY name";
    for db in [&a_db, &b_second_db] {
        execute(db, "CREATE TABLE items (id UUID PRIMARY KEY, name TEXT)").await;
    }
    execute(&a_db, "INSERT INTO items (name) VALUES ('from A')").await;
    execute(
        &b_second_db,
        "INSERT INTO items (name) VALUES ('from second Chain')",
    )
    .await;
    a.register_sql(store, a_db).expect("register A");
    b_first
        .register_sql(store, b_first_db.clone())
        .expect("register B in first Chain");
    b_second
        .register_sql(store, b_second_db)
        .expect("register B in second Chain");
    c.register_sql(store, c_db.clone()).expect("register C");

    exchange(&a, &b_first, store).await;
    assert_eq!(
        execute(&b_first_db, query).await.rows,
        [Row::from(["from A"])]
    );
    let (x, y) = link();
    denied_without_store_frames(&b_first, &c, store, x, y).await;
    exchange(&b_second, &c, store).await;
    assert_eq!(
        execute(&c_db, query).await.rows,
        [Row::from(["from second Chain"])]
    );
}

#[tokio::test]
async fn each_peer_requires_its_own_active_approval() {
    let chain = Uuid::new_v4();
    let id = Uuid::new_v4();
    let a = registered_peer(chain, "example/vault", id);
    let b = registered_peer(chain, "example/vault", id);
    for (left, right) in [(&a, &b), (&b, &a)] {
        left.approve(right.public_key())
            .expect("one-sided approval");
        let (x, y) = link();
        denied_without_store_frames(left, right, id, x, y).await;
        left.revoke(right.public_key());
    }
    a.approve(b.public_key()).expect("approve B");
    a.revoke(b.public_key());
    b.approve(a.public_key()).expect("approve A");
    let (x, y) = link();
    denied_without_store_frames(&a, &b, id, x, y).await;
}

#[tokio::test]
async fn rejects_wrong_chain_protocol_transport_and_replayed_proof() {
    let chain = Uuid::new_v4();
    let id = Uuid::new_v4();
    let a = registered_peer(chain, "example/vault", id);
    for (remote_chain, protocol) in [
        (Uuid::new_v4(), "example/vault"),
        (chain, "example/other"),
        (chain, "example/vault"),
    ] {
        let b = registered_peer(remote_chain, protocol, id);
        a.approve(b.public_key()).expect("approve B");
        b.approve(a.public_key()).expect("approve A");
        let (x, mut y) = link();
        if remote_chain == chain && protocol == "example/vault" {
            y.binding[0] ^= 1;
        }
        denied_without_store_frames(&a, &b, id, x, y).await;
    }

    let b = registered_peer(chain, "example/vault", id);
    a.approve(b.public_key()).expect("approve B");
    b.approve(a.public_key()).expect("approve A");
    let (initiator, responder) = if a.public_key() < b.public_key() {
        (&a, &b)
    } else {
        (&b, &a)
    };
    let (x, y) = link();
    let proof = Arc::clone(&x.proof);
    let binding = x.binding;
    let (left, right) = tokio::join!(
        initiator.synchronize(responder.public_key(), id, x),
        responder.synchronize(initiator.public_key(), id, y)
    );
    left.expect("original initiator exchange");
    right.expect("original responder exchange");
    let (mut x, mut y) = link();
    // Keep the binding equal to isolate the nonce replay defense.
    x.binding = binding;
    y.binding = binding;
    x.replay = proof.lock().expect("proof capture").take();
    assert!(x.replay.is_some());
    denied_without_store_frames(initiator, responder, id, x, y).await;
}

#[tokio::test]
async fn lower_key_starts_and_overlapping_exchange_fails_fast() {
    let chain = Uuid::new_v4();
    let id = Uuid::new_v4();
    let a = registered_peer(chain, "example/vault", id);
    let b = registered_peer(chain, "example/vault", id);
    a.approve(b.public_key()).expect("approve B");
    b.approve(a.public_key()).expect("approve A");
    let (lower, higher) = if a.public_key() < b.public_key() {
        (&a, &b)
    } else {
        (&b, &a)
    };
    let (first, mut other_end) = link();
    let first = lower.synchronize(higher.public_key(), id, first);
    tokio::pin!(first);
    tokio::select! {
        result = &mut first => panic!("exchange completed without responder: {result:?}"),
        hello = timeout(Duration::from_secs(1), other_end.receive()) => {
            let hello = hello.expect("lower key starts").expect("first hello");
            assert!(hello.starts_with(b"of-chain/admission"));

        }
    }
    let (contender, _) = link();
    assert_eq!(
        lower.synchronize(higher.public_key(), id, contender).await,
        Err(ChainError::Busy)
    );
    lower.revoke(higher.public_key());
    lower.approve(higher.public_key()).expect("reapprove B");
    assert_eq!(first.await, Err(ChainError::Denied));
    let (x, y) = link();
    let (left, right) = tokio::join!(
        lower.synchronize(higher.public_key(), id, x),
        higher.synchronize(lower.public_key(), id, y)
    );
    left.expect("gate released on revocation");
    right.expect("fresh responder exchange");
}

#[tokio::test]
async fn independently_registered_store_ids_must_match() {
    let chain = Uuid::new_v4();
    let left_id = Uuid::new_v4();
    let right_id = Uuid::new_v4();
    let alice = registered_peer(chain, "example/vault", left_id);
    let bob = registered_peer(chain, "example/vault", right_id);
    alice.approve(bob.public_key()).expect("approve Bob");
    bob.approve(alice.public_key()).expect("approve Alice");
    let (mut left, mut right) = link();
    left.mode = LinkMode::NoHistory;
    right.mode = LinkMode::NoHistory;
    let (alice_result, bob_result) = tokio::join!(
        alice.synchronize(bob.public_key(), left_id, left),
        bob.synchronize(alice.public_key(), right_id, right),
    );
    assert_eq!(alice_result, Err(ChainError::Denied));
    assert_eq!(bob_result, Err(ChainError::Denied));
}

#[test]
fn private_key_has_no_debug_output() {
    let key = EndpointKey::generate().expect("endpoint key");
    assert_eq!(format!("{key:?}"), "EndpointKey { .. }");
}

#[tokio::test]
async fn two_different_approved_peers_cannot_exchange_the_same_sql_store_at_once() {
    let chain = Uuid::new_v4();
    let store = Uuid::new_v4();
    let mut peers = Vec::from_iter((0..3).map(|_| registered_peer(chain, "example/vault", store)));
    peers.sort_by_key(ChainPeer::public_key);
    let [local, first, second]: [ChainPeer; 3] = peers.try_into().expect("three peers");
    local.approve(first.public_key()).expect("approve first");
    local.approve(second.public_key()).expect("approve second");

    let (first_wire, mut first_remote) = link();
    let exchange = local.synchronize(first.public_key(), store, first_wire);
    tokio::pin!(exchange);
    tokio::select! {
        result = &mut exchange => panic!("first session ended early: {result:?}"),
        hello = first_remote.receive() => assert!(hello.expect("first admission hello").starts_with(b"of-chain/admission")),
    }
    let (second_wire, _second_remote) = link();
    assert_eq!(
        timeout(
            Duration::from_secs(1),
            local.synchronize(second.public_key(), store, second_wire)
        )
        .await
        .expect("competing peer is rejected without waiting"),
        Err(ChainError::Busy)
    );
}
