use iroh::SecretKey;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tokio::time::{Duration, sleep};
use url::Url;

use super::{Direct, loopback, new_trust, test_keys};
use of_chain_sdk::Uuid;
use of_chain_sdk::rendezvous::{Rendezvous, RendezvousClient};

fn serve(listener: TcpListener, ttl: Duration) -> JoinHandle<()> {
    tokio::spawn(async move {
        axum::serve(listener, Rendezvous::new(ttl).router())
            .await
            .expect("serve rendezvous");
    })
}

#[tokio::test]
async fn signed_endpoint_presence_expires_without_heartbeat() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind HTTP");
    let base = Url::parse(&format!(
        "http://{}/",
        listener.local_addr().expect("HTTP address")
    ))
    .expect("HTTP URL");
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
        peer.heartbeat(
            &client,
            iroh::EndpointAddr::new(SecretKey::generate().public())
        )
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

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind HTTP");
    let base = format!(
        "http://{}/chain-rendezvous/v1",
        listener.local_addr().expect("HTTP address")
    );
    let _server = serve(listener, Duration::from_secs(60));
    let http = reqwest::Client::new();
    let post = |body: String| http.post(&base).body(body).send();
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
    assert_eq!(
        post(register.to_string())
            .await
            .expect("bad proof")
            .status(),
        StatusCode::FORBIDDEN
    );
    register["signature"] = json!(victim.sign(&message).to_bytes().to_vec());
    let mut wrong_key = register.clone();
    wrong_key["key"]["endpoint"] = json!(attacker.public());
    assert_eq!(
        post(wrong_key.to_string())
            .await
            .expect("wrong endpoint")
            .status(),
        StatusCode::FORBIDDEN
    );
    wrong_key = register.clone();
    wrong_key["key"]["chain"] = json!(Uuid::new_v4());
    assert_eq!(
        post(wrong_key.to_string())
            .await
            .expect("wrong Chain")
            .status(),
        StatusCode::FORBIDDEN
    );
    let mut modified = register.clone();
    modified["setup"]["ips"] = json!(["127.0.0.1:4321"]);
    assert_eq!(
        post(modified.to_string())
            .await
            .expect("tampered setup")
            .status(),
        StatusCode::FORBIDDEN
    );
    modified["setup"]["sql"] = json!("SELECT * FROM vault");
    assert_eq!(
        post(modified.to_string())
            .await
            .expect("unexpected SQL field")
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        post("{".into()).await.expect("malformed").status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        post("x".repeat(4097)).await.expect("oversize").status(),
        StatusCode::PAYLOAD_TOO_LARGE
    );
    assert_eq!(
        post(register.to_string())
            .await
            .expect("valid proof")
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        post(register.to_string()).await.expect("replay").status(),
        StatusCode::FORBIDDEN
    );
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
    use iroh::endpoint::{
        Builder,
        presets::{Minimal, Preset},
    };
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

    let url: RelayUrl = std::env::var("CHAIN_TEST_RELAY")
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
    preset: impl iroh::endpoint::presets::Preset + Clone,
    setup: impl Fn(&of_chain_sdk::NativeChainPeer) -> iroh::EndpointAddr,
) {
    use iroh::EndpointAddr;
    use ofdb_sql::Database;
    use tokio::time::timeout;

    use super::execute;

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind HTTP");
    let listen = listener.local_addr().expect("HTTP address");
    let server = serve(listener, Duration::from_secs(60));
    let client = RendezvousClient::new(Url::parse(&format!("http://{listen}/")).expect("base URL"))
        .expect("client");
    let root = tempfile::tempdir().expect("trust root");
    let keys = test_keys();
    let chain = Uuid::new_v4();
    let store = Uuid::new_v4();
    let a = new_trust(root.path(), "a", &keys, chain);
    let b = new_trust(root.path(), "b", &keys, chain);
    a.approve(b.public_key()).expect("approve B");
    b.approve(a.public_key()).expect("approve A");
    let (mut a, mut b) = if a.public_key() < b.public_key() {
        (a, b)
    } else {
        (b, a)
    };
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

    use file_system::{FILESYSTEM_SYNC_PROTOCOL_VERSION, FileSystem, RemoteOperation};
    use iroh::{EndpointAddr, EndpointId};
    use tokio::sync::Notify;
    use tokio::time::timeout;

    use of_chain_sdk::FilesystemRegistration;

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind HTTP");
    let base = Url::parse(&format!(
        "http://{}/",
        listener.local_addr().expect("HTTP address")
    ))
    .expect("HTTP URL");
    let server = serve(listener, Duration::from_secs(60));
    let client = RendezvousClient::new(base).expect("client");
    let root = tempfile::tempdir().expect("trust root");
    let keys = test_keys();
    let chain = Uuid::new_v4();
    let store = Uuid::new_v4();
    let a = new_trust(root.path(), "a", &keys, chain);
    let b = new_trust(root.path(), "b", &keys, chain);
    a.approve(b.public_key()).expect("approve B");
    b.approve(a.public_key()).expect("approve A");
    let (mut a, mut b) = if a.public_key() < b.public_key() {
        (a, b)
    } else {
        (b, a)
    };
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
        .set_residency("", file_system::Residency::Full)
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

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind HTTP");
    let base = format!(
        "http://{}/chain-rendezvous/v1",
        listener.local_addr().expect("HTTP address")
    );
    let server = serve(listener, Duration::from_secs(60));
    let http = reqwest::Client::new();
    let identity = SecretKey::generate();
    let chain = Uuid::new_v4();
    let key = json!({"chain": chain, "endpoint": identity.public()});
    let response = http
        .post(&base)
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
