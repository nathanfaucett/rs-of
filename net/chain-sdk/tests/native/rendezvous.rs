use std::path::Path;

use iroh::endpoint::presets::Preset;
use iroh::{EndpointAddr, SecretKey};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tokio::time::{Duration, sleep};
use url::Url;

use super::{Direct, loopback, new_trust, test_keys};
#[cfg(feature = "webrtc-native")]
use of_chain_sdk::ChainPeer;
use of_chain_sdk::rendezvous::{Rendezvous, RendezvousClient};
use of_chain_sdk::{NativeChainPeer, NativeChainTrust, Uuid};

fn pair(root: &Path, chain: Uuid) -> (NativeChainTrust, NativeChainTrust) {
    let keys = test_keys();
    let a = new_trust(root, "a", &keys, chain);
    let b = new_trust(root, "b", &keys, chain);
    a.approve(b.public_key()).expect("approve B");
    b.approve(a.public_key()).expect("approve A");
    if a.public_key() < b.public_key() {
        (a, b)
    } else {
        (b, a)
    }
}

async fn listener() -> (TcpListener, Url) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind HTTP");
    let address = listener.local_addr().expect("HTTP address");
    let url = Url::parse(&format!("http://{address}/")).expect("HTTP URL");
    (listener, url)
}

fn serve(listener: TcpListener, ttl: Duration) -> JoinHandle<()> {
    tokio::spawn(async move {
        axum::serve(listener, Rendezvous::new(ttl).router())
            .await
            .expect("serve rendezvous");
    })
}

#[tokio::test]
async fn signed_endpoint_presence_expires_without_heartbeat() {
    let (listener, base) = listener().await;
    let server = serve(listener, Duration::from_secs(1));
    let client = RendezvousClient::new(base).expect("client");
    let root = tempfile::tempdir().expect("trust root");
    let chain = Uuid::new_v4();
    let peer = new_trust(root.path(), "peer", &test_keys(), chain)
        .bind(Direct)
        .await
        .expect("bind Iroh");
    let addr = loopback(&peer);
    let endpoint = addr.id;
    assert!(
        client
            .lookup(chain, endpoint)
            .await
            .expect("lookup")
            .is_none()
    );
    peer.heartbeat(&client, addr.clone())
        .await
        .expect("signed registration");
    assert_eq!(
        client.lookup(chain, endpoint).await.expect("lookup"),
        Some(addr)
    );
    assert!(
        client
            .lookup(Uuid::new_v4(), endpoint)
            .await
            .expect("other room")
            .is_none()
    );
    assert!(
        peer.heartbeat(&client, EndpointAddr::new(SecretKey::generate().public()))
            .await
            .is_err()
    );
    sleep(Duration::from_millis(1100)).await;
    assert!(
        client
            .lookup(chain, endpoint)
            .await
            .expect("expired hint")
            .is_none()
    );
    peer.close().await.expect("close endpoint");
    server.abort();
}

#[tokio::test]
async fn wire_rejects_wrong_identity_room_signature_and_replay() {
    use reqwest::StatusCode;
    use serde_json::{Value, json};

    let (listener, base) = listener().await;
    let base = base.join("chain-rendezvous/v1").expect("control URL");
    let _server = serve(listener, Duration::from_secs(60));
    let http = reqwest::Client::new();
    let post = |body: String| http.post(base.clone()).body(body).send();
    let status = |body| async { post(body).await.expect("control response").status() };
    let victim = SecretKey::generate();
    let attacker = SecretKey::generate();
    let chain = Uuid::new_v4();
    let key = json!({"chain": chain, "endpoint": victim.public()});
    let challenge = json!({"op": "challenge", "key": key});
    let response = post(challenge.to_string())
        .await
        .expect("request challenge");
    assert_eq!(response.status(), StatusCode::OK);
    let nonce: [u8; 32] = serde_json::from_slice(&response.bytes().await.expect("challenge body"))
        .expect("challenge nonce");
    let setup = json!({"ips": ["127.0.0.1:1234"], "relays": []});
    let mut message = b"of-chain/rendezvous-registration\x01".to_vec();
    message.extend_from_slice(chain.as_bytes());
    message.extend_from_slice(victim.public().as_bytes());
    message.extend_from_slice(&nonce);
    message.extend_from_slice(setup.to_string().as_bytes());
    let mut register = json!({"op": "register", "key": key, "nonce": nonce, "setup": setup,
        "signature": attacker.sign(&message).to_bytes().to_vec()});
    assert_eq!(status(register.to_string()).await, StatusCode::FORBIDDEN);
    register["signature"] = json!(victim.sign(&message).to_bytes().to_vec());
    let mut wrong_key = register.clone();
    wrong_key["key"]["endpoint"] = json!(attacker.public());
    assert_eq!(status(wrong_key.to_string()).await, StatusCode::FORBIDDEN);
    wrong_key = register.clone();
    wrong_key["key"]["chain"] = json!(Uuid::new_v4());
    assert_eq!(status(wrong_key.to_string()).await, StatusCode::FORBIDDEN);
    let mut modified = register.clone();
    modified["setup"]["ips"] = json!(["127.0.0.1:4321"]);
    assert_eq!(status(modified.to_string()).await, StatusCode::FORBIDDEN);
    modified["setup"]["sql"] = json!("SELECT * FROM vault");
    assert_eq!(status(modified.to_string()).await, StatusCode::BAD_REQUEST);
    assert_eq!(status("{".into()).await, StatusCode::BAD_REQUEST);
    assert_eq!(
        status("x".repeat(4097)).await,
        StatusCode::PAYLOAD_TOO_LARGE
    );
    assert_eq!(status(register.to_string()).await, StatusCode::NO_CONTENT);
    assert_eq!(status(register.to_string()).await, StatusCode::FORBIDDEN);
    let lookup = json!({"op": "lookup", "key": key});
    let hint: Value = serde_json::from_slice(
        &post(lookup.to_string())
            .await
            .expect("lookup")
            .bytes()
            .await
            .expect("hint"),
    )
    .expect("read setup");
    assert_eq!(hint, setup);
}

#[tokio::test]
async fn discovery_and_recovery_reconcile_sql_over_loopback() {
    discovery_and_recovery(Direct, loopback).await;
}

#[tokio::test]
#[ignore = "requires a running Iroh relay at CHAIN_TEST_RELAY"]
async fn discovery_and_recovery_reconcile_sql_over_relay_only() {
    use std::env::var;

    use iroh::endpoint::{Builder, presets::Minimal};
    use iroh::{RelayMode, RelayUrl};

    #[derive(Clone)]
    struct RelayOnly(RelayUrl);
    impl Preset for RelayOnly {
        fn apply(self, builder: Builder) -> Builder {
            Minimal
                .apply(builder)
                .clear_ip_transports()
                .relay_mode(RelayMode::Custom(self.0.into()))
        }
    }

    let url: RelayUrl = var("CHAIN_TEST_RELAY")
        .expect("relay URL configured")
        .parse()
        .expect("valid relay URL");
    discovery_and_recovery(RelayOnly(url), |peer| {
        let addr = peer.addr();
        assert_eq!(addr.ip_addrs().count(), 0, "no direct IP transports");
        addr
    })
    .await;
}

async fn discovery_and_recovery(
    preset: impl Preset + Clone + Send,
    setup: fn(&NativeChainPeer) -> EndpointAddr,
) {
    use ofdb_sql::Database;
    use tokio::time::timeout;

    use super::execute;

    let (listener, base) = listener().await;
    let listen = listener.local_addr().expect("HTTP address");
    let server = serve(listener, Duration::from_secs(60));
    let client = RendezvousClient::new(base).expect("client");
    let root = tempfile::tempdir().expect("trust root");
    let chain = Uuid::new_v4();
    let store = Uuid::new_v4();
    let (mut a, mut b) = pair(root.path(), chain);
    let left = Database::in_memory();
    let right = Database::in_memory();
    a.register_sql(store, left.clone()).expect("register left");
    b.register_sql(store, right.clone())
        .expect("register right");
    let a = a.bind(preset.clone()).await.expect("bind A");
    let b = b.bind(preset).await.expect("bind B");
    for peer in [&a, &b] {
        timeout(Duration::from_secs(10), async {
            while setup(peer).addrs.is_empty() {
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("Endpoint has an advertised transport");
    }
    let remote = EndpointAddr::new(b.addr().id);
    execute(&left, "CREATE TABLE items (id UUID PRIMARY KEY, name TEXT)").await;
    assert!(
        client
            .lookup(chain, remote.id)
            .await
            .expect("lookup")
            .is_none()
    );
    b.heartbeat(&client, setup(&b))
        .await
        .expect("publish connection setup");
    execute(&left, "INSERT INTO items (name) VALUES ('via discovery')").await;
    a.synchronize_with_rendezvous(&client, remote.clone(), store)
        .await
        .expect("discover and dial advertised address");
    assert_eq!(
        execute(&right, "SELECT name FROM items ORDER BY name")
            .await
            .rows
            .len(),
        1
    );

    server.abort();
    let _ = server.await;
    execute(&right, "INSERT INTO items (name) VALUES ('during outage')").await;
    let listener = TcpListener::bind(listen)
        .await
        .expect("restart rendezvous at same address");
    let server = serve(listener, Duration::from_secs(60));
    assert!(
        client
            .lookup(chain, remote.id)
            .await
            .expect("lookup after recovery")
            .is_none()
    );
    a.synchronize_with_rendezvous(&client, setup(&b), store)
        .await
        .expect("known address without presence");
    execute(&right, "INSERT INTO items (name) VALUES ('after recovery')").await;
    b.heartbeat(&client, setup(&b))
        .await
        .expect("new heartbeat after recovery");
    a.synchronize_with_rendezvous(&client, remote, store)
        .await
        .expect("fresh Chain session after recovery");
    assert_eq!(
        execute(&left, "SELECT name FROM items ORDER BY name")
            .await
            .rows,
        execute(&right, "SELECT name FROM items ORDER BY name")
            .await
            .rows
    );
    assert_eq!(
        execute(&left, "SELECT name FROM items ORDER BY name")
            .await
            .rows
            .len(),
        3
    );
    a.close().await.expect("close A");
    b.close().await.expect("close B");
    server.abort();
}

#[tokio::test]
async fn admitted_filesystem_session_finishes_after_rendezvous_stops() {
    use std::sync::Arc;

    use file_system::{FILESYSTEM_SYNC_PROTOCOL_VERSION, FileSystem, RemoteOperation, Residency};
    use iroh::EndpointId;
    use tokio::sync::Notify;
    use tokio::time::timeout;

    use of_chain_sdk::FilesystemRegistration;

    let (listener, base) = listener().await;
    let server = serve(listener, Duration::from_secs(60));
    let client = RendezvousClient::new(base).expect("client");
    let root = tempfile::tempdir().expect("trust root");
    let chain = Uuid::new_v4();
    let store = Uuid::new_v4();
    let (mut a, mut b) = pair(root.path(), chain);
    let claim = FilesystemRegistration {
        chain,
        store,
        protocol: "example/vault".into(),
        version: FILESYSTEM_SYNC_PROTOCOL_VERSION,
    };
    let source_path = root.path().join("source");
    let source = FileSystem::open_replica(
        &source_path,
        EndpointId::from_bytes(&a.public_key()).expect("key"),
    )
    .await
    .expect("open source");
    source
        .set_residency("", Residency::Full)
        .await
        .expect("Full source");
    source.write("note", b"present").await.expect("write note");
    a.register_filesystem(&claim, &source_path)
        .expect("register source");
    let admitted = Arc::new(Notify::new());
    let resume = Arc::new(Notify::new());
    b.register_filesystem_with_policy(&claim, &root.path().join("replica"), {
        let admitted = Arc::clone(&admitted);
        let resume = Arc::clone(&resume);
        move |_, operation| {
            let admitted = Arc::clone(&admitted);
            let resume = Arc::clone(&resume);
            Box::pin(async move {
                if matches!(operation, RemoteOperation::ImportSnapshots) {
                    admitted.notify_one();
                    resume.notified().await;
                }
                true
            })
        }
    })
    .expect("register replica with admission checkpoint");
    let a = a.bind(Direct).await.expect("bind A");
    let b = b.bind(Direct).await.expect("bind B");
    b.heartbeat(&client, loopback(&b))
        .await
        .expect("advertise B");
    let remote = a
        .resolve_rendezvous(&client, EndpointAddr::new(b.addr().id))
        .await
        .expect("resolve B");
    let (exchange, ()) = tokio::join!(a.synchronize_filesystem(remote, store), async {
        timeout(Duration::from_secs(5), admitted.notified())
            .await
            .expect("admitted Iroh session");
        server.abort();
        let _ = server.await;
        assert!(
            client.lookup(chain, b.addr().id).await.is_err(),
            "HTTP service stopped"
        );
        resume.notify_one();
    });
    exchange.expect("complete admitted sync without rendezvous");
    let replica = b.filesystem(store).await.expect("open replica");
    assert_eq!(
        replica
            .entry("note")
            .await
            .expect("replicated note")
            .meta
            .file_id,
        source
            .entry("note")
            .await
            .expect("source note")
            .meta
            .file_id
    );
    a.close().await.expect("close A");
    b.close().await.expect("close B");
}

#[tokio::test]
async fn a_valid_proof_cannot_use_an_expired_challenge() {
    use reqwest::StatusCode;
    use serde_json::json;

    let (listener, base) = listener().await;
    let base = base.join("chain-rendezvous/v1").expect("control URL");
    let server = serve(listener, Duration::from_secs(60));
    let http = reqwest::Client::new();
    let identity = SecretKey::generate();
    let chain = Uuid::new_v4();
    let key = json!({"chain": chain, "endpoint": identity.public()});
    let response = http
        .post(base.clone())
        .body(json!({"op": "challenge", "key": key}).to_string())
        .send()
        .await
        .expect("request challenge");
    assert_eq!(response.status(), StatusCode::OK);
    let nonce: [u8; 32] = serde_json::from_slice(&response.bytes().await.expect("challenge body"))
        .expect("challenge nonce");
    let setup = json!({"ips": [], "relays": []});
    let mut transcript = b"of-chain/rendezvous-registration\x01".to_vec();
    transcript.extend_from_slice(chain.as_bytes());
    transcript.extend_from_slice(identity.public().as_bytes());
    transcript.extend_from_slice(&nonce);
    transcript.extend_from_slice(setup.to_string().as_bytes());
    let body = json!({"op": "register", "key": key, "nonce": nonce, "setup": setup,
        "signature": identity.sign(&transcript).to_bytes().to_vec()});
    sleep(Duration::from_secs(15)).await;
    let response = http
        .post(base)
        .body(body.to_string())
        .send()
        .await
        .expect("expired proof");
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    server.abort();
}

async fn signaling_nonce(response: reqwest::Response) -> [u8; 32] {
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    serde_json::from_slice(&response.bytes().await.expect("challenge body")).expect("nonce")
}

#[tokio::test]
async fn webrtc_signaling_pairs_only_signed_descriptions_in_key_order() {
    use reqwest::StatusCode;
    use serde_json::{Value, json};

    let (listener, base) = listener().await;
    let _server = serve(listener, Duration::from_secs(2));
    let http = reqwest::Client::new();
    let (a, b) = (SecretKey::generate(), SecretKey::generate());
    let (low, high) = if a.public().as_bytes() < b.public().as_bytes() {
        (&a, &b)
    } else {
        (&b, &a)
    };
    let chain = Uuid::new_v4();
    let attempt = Uuid::new_v4();
    let post = |path, body: Value| {
        http.post(base.join(path).expect("control URL"))
            .body(body.to_string())
            .send()
    };
    let publish = |sender: &SecretKey,
                   recipient: &SecretKey,
                   signing_key: &SecretKey,
                   kind: &str,
                   attempt: Uuid| {
        let key = json!({"chain": chain, "endpoint": sender.public()});
        let sdp = format!("v=0\r\ns={kind}\r\na=candidate:1 1 udp 1 127.0.0.1 9000 typ host\r\n");
        let endpoints = (sender.public(), recipient.public());
        let signing_key = signing_key.clone();
        let kind = kind.to_owned();
        let challenge = post("chain-rendezvous/v1", json!({"op":"challenge", "key":key}));
        async move {
            let nonce = signaling_nonce(challenge.await.expect("challenge")).await;
            let (sender, recipient) = endpoints;
            let mut transcript = b"of-chain/webrtc-signal\x01".to_vec();
            transcript.extend_from_slice(chain.as_bytes());
            transcript.extend_from_slice(sender.as_bytes());
            transcript.extend_from_slice(recipient.as_bytes());
            transcript.extend_from_slice(&nonce);
            transcript.extend_from_slice(attempt.as_bytes());
            transcript.push(u8::from(kind == "answer"));
            transcript.extend_from_slice(sdp.as_bytes());
            json!({"op":"publish", "key":key, "recipient":recipient, "nonce":nonce,
                "attempt":attempt, "kind":kind, "sdp":sdp,
                "signature": signing_key.sign(&transcript).to_bytes().to_vec()})
        }
    };
    let exchange = |body| post("chain-rendezvous/webrtc/v1", body);
    let status = |body| async { exchange(body).await.expect("signal response").status() };
    let offer = publish(low, high, low, "offer", attempt).await;
    let answer = publish(high, low, high, "answer", attempt).await;
    let lookup = |chain| {
        json!({"op":"lookup", "chain":chain, "offerer":low.public(),
        "answerer":high.public()})
    };
    assert_eq!(status(answer.clone()).await, StatusCode::CONFLICT);
    assert_eq!(
        status(publish(high, low, high, "offer", attempt).await).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        status(publish(low, high, high, "offer", attempt).await).await,
        StatusCode::FORBIDDEN
    );
    let mut changed = offer.clone();
    changed["sdp"] = json!("v=0\r\ns=changed\r\n");
    assert_eq!(status(changed).await, StatusCode::FORBIDDEN);
    changed = offer.clone();
    changed["sdp"] = json!("x".repeat(16_385));
    assert_eq!(status(changed).await, StatusCode::BAD_REQUEST);
    assert_eq!(status(offer.clone()).await, StatusCode::NO_CONTENT);
    assert_eq!(status(offer.clone()).await, StatusCode::FORBIDDEN);
    assert_eq!(
        status(publish(low, high, low, "offer", Uuid::new_v4()).await).await,
        StatusCode::CONFLICT
    );
    assert_eq!(
        status(publish(high, low, high, "answer", Uuid::new_v4()).await).await,
        StatusCode::CONFLICT
    );
    assert_eq!(status(answer.clone()).await, StatusCode::NO_CONTENT);
    for (room, expected) in [
        (
            chain,
            json!({"attempt":attempt, "offer":offer["sdp"],
        "answer":answer["sdp"]}),
        ),
        (Uuid::new_v4(), Value::Null),
    ] {
        let response = exchange(lookup(room)).await.expect("lookup");
        assert_eq!(response.status(), StatusCode::OK);
        let description: Value = serde_json::from_slice(&response.bytes().await.expect("body"))
            .expect("description pair");
        assert_eq!(description, expected);
    }
    sleep(Duration::from_millis(2100)).await;
    let response = exchange(lookup(chain)).await.expect("lookup after expiry");
    assert_eq!(response.text().await.expect("expired response"), "null");
    assert_eq!(
        status(publish(low, high, low, "offer", Uuid::new_v4()).await).await,
        StatusCode::NO_CONTENT
    );
}

#[cfg(feature = "webrtc-native")]
fn webrtc_peers() -> (ChainPeer, ChainPeer) {
    use of_chain_sdk::EndpointKey;

    let chain = Uuid::new_v4();
    let peer = || {
        ChainPeer::new(
            chain,
            "test/webrtc-rendezvous",
            EndpointKey::generate().expect("key"),
        )
        .expect("peer")
    };
    let (first, second) = (peer(), peer());
    if first.public_key() < second.public_key() {
        (first, second)
    } else {
        (second, first)
    }
}

#[cfg(feature = "webrtc-native")]
#[tokio::test]
async fn native_webrtc_polls_for_approved_sql_and_excludes_duplicate_attempts() {
    use of_chain_sdk::ChainError;
    use of_chain_sdk::rendezvous::RendezvousError;
    use of_chain_sdk::webrtc::IceConfig;
    use ofdb_sql::{Database, Row};
    use tokio::time::timeout;

    let (listener, base) = listener().await;
    let _server = serve(listener, Duration::from_secs(5));
    let client = RendezvousClient::new(base.clone()).expect("client");
    let duplicate = RendezvousClient::new(base).expect("independent client");
    let store = Uuid::new_v4();
    let (mut lower, mut upper) = webrtc_peers();
    let lower_key = lower.public_key();
    let upper_key = upper.public_key();
    let source = Database::in_memory();
    let target = Database::in_memory();
    lower
        .register_sql(store, source.clone())
        .expect("register lower store");
    upper
        .register_sql(store, target.clone())
        .expect("register upper store");
    assert_eq!(
        lower
            .synchronize_webrtc_sql(&client, upper_key, store, IceConfig::default())
            .await,
        Err(ChainError::Denied)
    );
    lower.approve(upper_key).expect("approve upper");
    upper.approve(lower_key).expect("approve lower");
    super::execute(
        &source,
        "CREATE TABLE items (id UUID PRIMARY KEY, name TEXT)",
    )
    .await;
    super::execute(&source, "INSERT INTO items (name) VALUES ('first')").await;

    let first = lower.synchronize_webrtc_sql(&client, upper_key, store, IceConfig::default());
    tokio::pin!(first);
    let offer = tokio::select! {
        result = &mut first => panic!("offerer finished before answerer started: {result:?}"),
        hint = timeout(Duration::from_secs(5), async {
            loop {
                if let Some(hint) = client.lookup_webrtc(&lower, upper_key).await.expect("read hint") { break hint; }
                sleep(Duration::from_millis(20)).await;
            }
        }) => hint.expect("published offer"),
    };
    assert!(offer.answer.is_none());
    assert_eq!(
        lower
            .synchronize_webrtc_sql(&duplicate, upper_key, store, IceConfig::default())
            .await,
        Err(ChainError::Busy)
    );
    assert_eq!(
        duplicate
            .publish_webrtc(&lower, upper_key, Uuid::new_v4(), offer.offer)
            .await,
        Err(RendezvousError::Conflict)
    );
    let second = upper.synchronize_webrtc_sql(&client, lower_key, store, IceConfig::default());
    let (left, right) = tokio::join!(&mut first, second);
    left.expect("lower completed");
    right.expect("upper completed");
    assert_eq!(
        super::execute(&target, "SELECT name FROM items").await.rows,
        [Row::from(["first"])]
    );

    timeout(Duration::from_secs(7), async {
        while client
            .lookup_webrtc(&lower, upper_key)
            .await
            .expect("read hint")
            .is_some()
        {
            sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("previous attempt expired");
    super::execute(&target, "INSERT INTO items (name) VALUES ('second')").await;
    let (left, right) = tokio::join!(
        lower.synchronize_webrtc_sql(&client, upper_key, store, IceConfig::default()),
        upper.synchronize_webrtc_sql(&client, lower_key, store, IceConfig::default()),
    );
    left.expect("lower reconnected");
    right.expect("upper reconnected");
    assert_eq!(
        super::execute(&source, "SELECT name FROM items ORDER BY name")
            .await
            .rows,
        [Row::from(["first"]), Row::from(["second"])]
    );
}

#[cfg(feature = "webrtc-native")]
#[tokio::test]
async fn native_webrtc_revocation_cancels_polling_releases_attempt() {
    use std::future::ready;

    use of_chain_sdk::ChainError;
    use of_chain_sdk::webrtc::IceConfig;
    use ofdb_sql::Database;
    use tokio::time::timeout;

    let root = tempfile::tempdir().expect("trust root");
    let (initiator, mut responder) = pair(root.path(), Uuid::new_v4());
    let (server_listener, base) = listener().await;
    let _server = serve(server_listener, Duration::from_secs(5));
    let client = RendezvousClient::new(base).expect("rendezvous client");
    let store = Uuid::new_v4();
    responder
        .register_sql(store, Database::in_memory())
        .expect("register store");
    let remote = initiator.public_key();
    let attempt = || responder.synchronize_webrtc_sql(&client, remote, store, IceConfig::default());
    let first = attempt();
    tokio::pin!(first);
    tokio::select! {
        biased;
        result = &mut first => panic!("polling ended before revocation: {result:?}"),
        () = ready(()) => (),
    }
    responder.revoke(remote).expect("revoke while polling");
    assert_eq!(
        timeout(Duration::from_secs(1), &mut first)
            .await
            .expect("canceled"),
        Err(ChainError::Denied)
    );
    responder.approve(remote).expect("reapprove remote");
    tokio::select! {
        biased;
        result = attempt() => panic!("fresh polling ended instead of waiting: {result:?}"),
        () = ready(()) => (),
    }
}
