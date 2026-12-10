use of_chain_sdk::Uuid;
use ofdb_kv::{Database, Value};

use super::{Direct, loopback, new_trust, test_keys};

#[tokio::test]
async fn approved_peer_introduces_only_an_application_supported_kv_store() {
    let root = tempfile::tempdir().expect("peer roots");
    let keys = test_keys();
    let chain = Uuid::new_v4();
    let store = Uuid::new_v4();
    let unsupported = Uuid::new_v4();
    let a = new_trust(root.path(), "a", &keys, chain);
    let b = new_trust(root.path(), "b", &keys, chain);
    let (mut a, mut b) = if a.public_key() < b.public_key() {
        (a, b)
    } else {
        (b, a)
    };
    let source = Database::open(root.path().join("source.redb")).expect("source");
    let client = source.client();
    client
        .set("item", "first", None)
        .await
        .expect("write source");
    a.register_kv(store, source).expect("register source");
    a.register_kv(
        unsupported,
        Database::open(root.path().join("other.redb")).expect("other database"),
    )
    .expect("register other ID");
    let destination = root.path().join("destination.redb");
    let path = destination.clone();
    b.allow_kv(store, move || Database::open(&path))
        .expect("allow exact introduction");
    a.approve(b.public_key()).expect("approve B");
    let a = a.bind(Direct).await.expect("bind A");
    let b = b.bind(Direct).await.expect("bind B");
    assert!(a.synchronize_kv(loopback(&b), store).await.is_err());
    assert!(!destination.exists());
    b.trust()
        .approve(a.trust().public_key())
        .expect("approve A");
    assert!(a.synchronize_kv(loopback(&b), unsupported).await.is_err());
    assert!(!destination.exists());
    assert!(b.synchronize_kv(loopback(&a), store).await.is_err());
    a.synchronize_kv(loopback(&b), store)
        .await
        .expect("introduce KV");
    let replica = b.trust().kv_database(store).expect("introduced database");
    assert_eq!(
        replica.client().get("item").await.expect("read replica"),
        Some(Value::from("first"))
    );
    a.close().await.expect("close A");
    b.close().await.expect("close B");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn overlapping_kv_sessions_fail_and_revocation_fences_introduction() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, mpsc};

    use tokio::sync::Notify;
    use tokio::time::{Duration, timeout};

    let root = tempfile::tempdir().expect("peer roots");
    let keys = test_keys();
    let chain = Uuid::new_v4();
    let store = Uuid::new_v4();
    let a = new_trust(root.path(), "a", &keys, chain);
    let b = new_trust(root.path(), "b", &keys, chain);
    let (mut a, mut b) = if a.public_key() < b.public_key() {
        (a, b)
    } else {
        (b, a)
    };
    let db = Database::open(root.path().join("source.redb")).expect("source");
    db.client()
        .set("item", "source", None)
        .await
        .expect("write source");
    a.register_kv(store, db).expect("register source");
    let path = root.path().join("destination.redb");
    let calls = Arc::new(AtomicUsize::new(0));
    let started = Arc::new(Notify::new());
    let (release, proceed) = mpsc::channel();
    let proceed = Mutex::new(proceed);
    b.allow_kv(store, {
        let (calls, started) = (Arc::clone(&calls), Arc::clone(&started));
        move || {
            if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                started.notify_one();
                proceed
                    .lock()
                    .expect("opener lock")
                    .recv_timeout(Duration::from_secs(20))
                    .expect("test releases opener");
            }
            Database::open(&path)
        }
    })
    .expect("allow introduction");
    let key = a.public_key();
    a.approve(b.public_key()).expect("approve B");
    b.approve(key).expect("approve A");
    let a = Arc::new(a.bind(Direct).await.expect("bind A"));
    let b = b.bind(Direct).await.expect("bind B");
    let address = loopback(&b);
    let in_flight = tokio::spawn({
        let a = Arc::clone(&a);
        let address = address.clone();
        async move { a.synchronize_kv(address, store).await }
    });
    let entered = timeout(Duration::from_secs(5), started.notified()).await;
    let overlap = timeout(
        Duration::from_secs(5),
        a.synchronize_kv(address.clone(), store),
    )
    .await;
    let revoke = b.trust().revoke(key);
    release.send(()).expect("release opener");
    entered.expect("first session reached the opener");
    assert!(overlap.expect("overlap must not queue").is_err());
    revoke.expect("revoke active peer");
    assert!(in_flight.await.expect("first session finished").is_err());
    assert!(b.trust().kv_database(store).is_none());
    b.trust().approve(key).expect("reapprove for fresh session");
    a.synchronize_kv(address, store)
        .await
        .expect("fresh transport retry");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    b.close().await.expect("close B");
    Arc::try_unwrap(a)
        .expect("sole owner")
        .close()
        .await
        .expect("close A");
}

#[tokio::test]
async fn a_matching_kv_id_does_not_cross_chain_or_application_boundaries() {
    use std::fs::create_dir;

    use of_chain_sdk::NativeChainTrust;

    let keys = test_keys();
    let chain = Uuid::new_v4();
    let id = Uuid::new_v4();
    for (remote_chain, remote_protocol) in
        [(Uuid::new_v4(), "example/vault"), (chain, "other/vault")]
    {
        let root = tempfile::tempdir().expect("peer roots");
        let mut a = new_trust(root.path(), "a", &keys, chain);
        let remote = root.path().join("b");
        create_dir(&remote).expect("peer directory");
        let mut b = NativeChainTrust::create(&remote, &keys, remote_chain, remote_protocol)
            .expect("remote trust");
        let left = root.path().join("left.redb");
        let right = root.path().join("right.redb");
        let left_path = left.clone();
        let right_path = right.clone();
        a.allow_kv(id, move || Database::open(&left_path))
            .expect("allow A");
        b.allow_kv(id, move || Database::open(&right_path))
            .expect("allow B");
        a.approve(b.public_key()).expect("approve B");
        b.approve(a.public_key()).expect("approve A");
        let a = a.bind(Direct).await.expect("bind A");
        let b = b.bind(Direct).await.expect("bind B");
        let (initiator, responder) = if a.trust().public_key() < b.trust().public_key() {
            (&a, &b)
        } else {
            (&b, &a)
        };
        assert!(
            initiator
                .synchronize_kv(loopback(responder), id)
                .await
                .is_err()
        );
        assert!(!left.exists() && !right.exists());
        a.close().await.expect("close A");
        b.close().await.expect("close B");
    }
}
