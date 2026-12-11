#![cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]

use std::any::Any;
use std::collections::HashMap;
use std::fs::create_dir;
use std::path::Path;
use std::sync::Arc;

use iroh::endpoint::{
    Builder,
    presets::{Minimal, Preset},
};
use iroh::{Endpoint, EndpointAddr, RelayMode, SecretKey};
use keyring_core::{Entry, api::CredentialStoreApi, mock};
use ofdb_sql::{Database, QueryResult, SqlTranslator};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use tokio::time::{Duration, timeout};

use of_chain_sdk::{
    EndpointKey, NativeChainError, NativeChainPeer, NativeChainTrust, SecretStore, Uuid,
};

#[test]
fn trust_reopens_with_same_identity_and_independent_acl() {
    let root = tempfile::tempdir().expect("trust root");
    let keys = test_keys();
    let chain = Uuid::new_v4();
    let active = EndpointKey::generate().expect("peer key").public_key();
    let revoked = EndpointKey::generate().expect("peer key").public_key();
    let trust =
        NativeChainTrust::create(root.path(), &keys, chain, "example/vault").expect("create trust");
    let identity = trust.public_key();
    trust.approve(active).expect("approve peer");
    trust.approve(revoked).expect("approve second peer");
    trust.revoke(revoked).expect("revoke second peer");
    assert_eq!(
        NativeChainTrust::open(root.path(), &keys).expect_err("single owner"),
        NativeChainError::TrustUnavailable
    );
    drop(trust);

    NativeChainTrust::open(root.path(), &test_keys()).expect_err("no silent key replacement");
    let reopened = NativeChainTrust::open(root.path(), &keys).expect("reopen trust");
    assert_eq!(reopened.chain(), chain);
    assert_eq!(reopened.public_key(), identity);
    assert_eq!(reopened.peer_state(active), Some(true));
    assert_eq!(reopened.peer_state(revoked), Some(false));
    assert_eq!(reopened.peer_state(identity), None);
}

fn test_keys() -> SecretStore {
    SecretStore::with_store(
        "chain-test",
        "ChainTrust",
        Arc::new(TestStore(mock::Store::new().expect("isolated keyring"))),
    )
}

struct TestStore(Arc<mock::Store>);

impl CredentialStoreApi for TestStore {
    fn vendor(&self) -> String {
        self.0.vendor()
    }

    fn id(&self) -> String {
        self.0.id()
    }

    fn build(
        &self,
        service: &str,
        user: &str,
        _modifiers: Option<&HashMap<&str, &str>>,
    ) -> keyring_core::Result<Entry> {
        self.0.build(service, user, None)
    }

    fn search(&self, spec: &HashMap<&str, &str>) -> keyring_core::Result<Vec<Entry>> {
        self.0.search(spec)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[tokio::test]
async fn iroh_exchanges_sql_only_after_mutual_approval() {
    let root = tempfile::tempdir().expect("trust root");
    let keys = test_keys();
    let chain = Uuid::new_v4();
    let store = Uuid::new_v4();
    let left = Database::in_memory();
    let right = Database::in_memory();
    let mut a = new_trust(root.path(), "a", &keys, chain);
    let mut b = new_trust(root.path(), "b", &keys, chain);
    a.register_sql(store, left.clone()).expect("register left");
    b.register_sql(store, right.clone())
        .expect("register right");
    let invitation = b
        .invite(None, Duration::from_secs(60))
        .expect("public invitation");
    assert_eq!(a.peer_state(b.public_key()), None);
    a.approve_invitation(&invitation).expect("approve B");
    b.approve(a.public_key()).expect("approve A");
    let a = a.bind(Direct).await.expect("bind A");
    let b = b.bind(Direct).await.expect("bind B");
    let (initiator, responder) = if a.trust().public_key() < b.trust().public_key() {
        (&a, &b)
    } else {
        (&b, &a)
    };
    let key = initiator.trust().public_key();
    responder.trust().revoke(key).expect("revoke initiator");
    let address = loopback(responder);
    execute(&left, "CREATE TABLE items (id UUID PRIMARY KEY, name TEXT)").await;
    assert!(initiator.synchronize(address.clone(), store).await.is_err());
    right
        .client()
        .translate_and_execute("SELECT * FROM items", &SqlTranslator)
        .await
        .expect_err("no table without mutual approval");
    responder.trust().approve(key).expect("approve initiator");
    initiator
        .synchronize(address, store)
        .await
        .expect("Iroh exchange");
    execute(&right, "SELECT * FROM items").await;
    a.close().await.expect("close A");
    b.close().await.expect("close B");
}

#[derive(Clone)]
struct Direct;

impl Preset for Direct {
    fn apply(self, builder: Builder) -> Builder {
        Minimal.apply(builder).relay_mode(RelayMode::Disabled)
    }
}

fn loopback(peer: &NativeChainPeer) -> EndpointAddr {
    let address = peer.addr();
    let ip = address
        .ip_addrs()
        .find(|addr| addr.is_ipv4())
        .expect("IPv4 address");
    EndpointAddr::new(address.id).with_ip_addr(([127, 0, 0, 1], ip.port()).into())
}

fn new_trust(root: &Path, name: &str, keys: &SecretStore, chain: Uuid) -> NativeChainTrust {
    let path = root.join(name);
    create_dir(&path).expect("peer directory");
    NativeChainTrust::create(&path, keys, chain, "example/vault").expect("create trust")
}

async fn execute(db: &Database, sql: &str) -> QueryResult {
    db.client()
        .translate_and_execute(sql, &SqlTranslator)
        .await
        .expect("execute SQL")
        .remove(0)
}

#[cfg(target_os = "linux")]
#[path = "native/process.rs"]
mod process;

#[tokio::test]
async fn revocation_closes_an_open_iroh_session_before_admission() {
    let root = tempfile::tempdir().expect("trust root");
    let trust = new_trust(root.path(), "responder", &test_keys(), Uuid::new_v4());
    let remote = loop {
        let remote = SecretKey::generate();
        if *remote.public().as_bytes() < trust.public_key() {
            break remote;
        }
    };
    let key = *remote.public().as_bytes();
    trust.approve(key).expect("approve remote endpoint");
    let peer = trust.bind(Direct).await.expect("bind responder");
    let remote = Endpoint::builder(Direct)
        .secret_key(remote)
        .bind()
        .await
        .expect("bind raw endpoint");
    let connection = remote
        .connect(loopback(&peer), b"of-chain/direct-sql/1")
        .await
        .expect("allowed QUIC connection");
    let (mut send, _recv) = connection.open_bi().await.expect("open Chain stream");
    send.write_all(&[0])
        .await
        .expect("start frame on live stream");
    peer.trust().revoke(key).expect("revoke on open connection");
    timeout(Duration::from_secs(2), connection.closed())
        .await
        .expect("connection closed on revocation");
    remote.close().await;
    peer.close().await.expect("close responder");
}

#[path = "native/filesystem.rs"]
mod filesystem;

#[path = "native/kv.rs"]
mod kv;

#[path = "native/rendezvous.rs"]
mod rendezvous;

#[test]
fn backup_restores_one_client_with_rotation_and_a_retained_revision_floor() {
    let root = tempfile::tempdir().expect("trust root");
    let keys = test_keys();
    let chain = Uuid::new_v4();
    let recovery_key = [19; 32];
    let a = new_trust(root.path(), "backup-a", &keys, chain);
    let b = new_trust(root.path(), "backup-b", &keys, chain);
    a.approve(b.public_key()).expect("approve B");
    b.approve(a.public_key()).expect("approve A");
    let (client, floor) = a.backup_checkpoint();
    let old = a.seal_backup(&recovery_key).expect("seal A");
    let (nonce, ciphertext) = old.split_first_chunk::<NONCE_LEN>().expect("backup nonce");
    let mut decoded = ciphertext.to_vec();
    let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &recovery_key).expect("recovery key"));
    let payload = key
        .open_in_place(
            Nonce::assume_unique_for_key(*nonce),
            Aad::from(b"of-chain/trust-backup/1"),
            &mut decoded,
        )
        .expect("authenticate sealed snapshot");
    let snapshot: serde_json::Value = serde_json::from_slice(payload).expect("decode snapshot");
    let public_a = iroh::EndpointId::from_bytes(&a.public_key()).expect("A public key");
    let public_b = iroh::EndpointId::from_bytes(&b.public_key()).expect("B public key");
    assert_eq!(
        snapshot,
        serde_json::json!({
            "client": client, "revision": floor, "chain": chain, "protocol": "example/vault",
            "endpoint": public_a, "acl": { (public_b.to_string()): true },
        })
    );
    a.revoke(b.public_key()).expect("revoke B");
    let (_, latest) = a.backup_checkpoint();
    let current = a.seal_backup(&recovery_key).expect("seal current A");
    let other = b.seal_backup(&recovery_key).expect("seal B");
    let destination = tempfile::tempdir().expect("restore root");
    let restore = |bytes: &[u8], minimum| {
        NativeChainTrust::restore_backup(
            destination.path(),
            &keys,
            &recovery_key,
            client,
            minimum,
            bytes,
        )
    };
    let mut tampered = current.clone();
    tampered[20] ^= 1;
    restore(&tampered, latest).expect_err("authenticate before restore");
    restore(&other, floor).expect_err("reject another client");
    restore(&old, latest).expect_err("reject older revision");
    let restored = restore(&current, latest).expect("restore current A");
    assert_eq!(restored.chain(), chain);
    assert_ne!(restored.public_key(), a.public_key());
    assert_eq!(restored.peer_state(b.public_key()), Some(false));
    assert_eq!(restored.peer_state(a.public_key()), None);
    assert_eq!(b.peer_state(restored.public_key()), None);
    let checkpoint = restored.backup_checkpoint();
    assert_eq!(checkpoint, (client, latest + 1));
    drop(restored);
    restore(&current, 0).expect_err("do not overwrite existing trust");
    let reopened = NativeChainTrust::open(destination.path(), &keys).expect("restart restored A");
    assert_eq!(reopened.backup_checkpoint(), checkpoint);
    assert_eq!(reopened.peer_state(b.public_key()), Some(false));

    let second = tempfile::tempdir().expect("empty restore root");
    let withheld =
        NativeChainTrust::restore_backup(second.path(), &keys, &recovery_key, client, floor, &old)
            .expect("cannot detect withholding without the latest checkpoint");
    assert_eq!(withheld.peer_state(b.public_key()), Some(true));
    assert_eq!(b.peer_state(withheld.public_key()), None);
}

#[tokio::test]
async fn restored_endpoint_cannot_sync_until_the_other_peer_approves_it() {
    let root = tempfile::tempdir().expect("trust root");
    let keys = test_keys();
    let chain = Uuid::new_v4();
    let store = Uuid::new_v4();
    let recovery_key = [29; 32];
    let previous = new_trust(root.path(), "previous", &keys, chain);
    let mut peer = new_trust(root.path(), "peer", &keys, chain);
    peer.approve(previous.public_key())
        .expect("approve old key");
    previous.approve(peer.public_key()).expect("approve peer");
    let (client, revision) = previous.backup_checkpoint();
    let sealed = previous.seal_backup(&recovery_key).expect("seal backup");
    let destination = tempfile::tempdir().expect("empty restore root");
    let mut restored = NativeChainTrust::restore_backup(
        destination.path(),
        &keys,
        &recovery_key,
        client,
        revision,
        &sealed,
    )
    .expect("restore offline");
    let source = Database::in_memory();
    let target = Database::in_memory();
    execute(&source, "CREATE TABLE items (id UUID PRIMARY KEY)").await;
    peer.register_sql(store, source).expect("register source");
    restored
        .register_sql(store, target.clone())
        .expect("register target");
    let peer = peer.bind(Direct).await.expect("bind peer");
    let restored = restored.bind(Direct).await.expect("bind restored client");
    let key = restored.trust().public_key();
    let (initiator, responder) = if key < peer.trust().public_key() {
        (&restored, &peer)
    } else {
        (&peer, &restored)
    };
    let address = loopback(responder);
    assert!(initiator.synchronize(address.clone(), store).await.is_err());
    target
        .client()
        .translate_and_execute("SELECT * FROM items", &SqlTranslator)
        .await
        .expect_err("no history before approval");
    peer.trust().approve(key).expect("approve new key");
    initiator
        .synchronize(address, store)
        .await
        .expect("sync without Storage");
    execute(&target, "SELECT * FROM items").await;
    peer.close().await.expect("close peer");
    restored.close().await.expect("close restored client");
}

#[cfg(feature = "native")]
#[path = "native/browser_candidate.rs"]
mod browser_candidate;

#[cfg(feature = "webrtc-native")]
#[path = "native/filesystem_webrtc.rs"]
mod filesystem_webrtc;
