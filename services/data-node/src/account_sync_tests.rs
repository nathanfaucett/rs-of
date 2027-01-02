use std::{
    io,
    sync::{Arc, Mutex},
};

use idp_service::repo::{EncryptedKeys, PrivateKeyRepo};
use ofdb_kv::Database as KvDatabase;
use ofdb_sql::{Database, SyncRole, SyncTransport};
use tokio::sync::mpsc::{Receiver, Sender, channel};
use tokio_util::sync::CancellationToken;

use super::exchange_store;
use crate::{account_stores::AccountStore, replica_access::Access};

const SECRET: [u8; 32] = [0x5a; 32];

/// Records each frame that one Node sends.
struct Recorder {
    send: Sender<Vec<u8>>,
    receive: Receiver<Vec<u8>>,
    sent: Arc<Mutex<Vec<u8>>>,
}

impl SyncTransport for Recorder {
    type Error = io::Error;

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        let frame = self.receive.recv().await;
        frame.ok_or_else(|| io::ErrorKind::UnexpectedEof.into())
    }

    async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        self.sent
            .lock()
            .expect("recorded frames")
            .extend_from_slice(&frame);
        self.send
            .send(frame)
            .await
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
    }
}

/// Syncs one store of a full Node to an empty store. Returns the results and the bytes that the
/// full Node sent.
async fn sync(from: &AccountStore, to: &AccountStore, access: Access) -> ([bool; 2], Vec<u8>) {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let (to_peer, from_node) = channel(64);
    let (to_node, from_peer) = channel(64);
    let node = Recorder {
        send: to_peer,
        receive: from_peer,
        sent: Arc::clone(&sent),
    };
    let peer = Recorder {
        send: to_node,
        receive: from_node,
        sent: Arc::default(),
    };
    let run = |store, transport, role, access| {
        exchange_store(
            store,
            transport,
            role,
            Arc::new(move || Box::pin(async move { access })),
            CancellationToken::new(),
        )
    };
    let (node, peer) = tokio::join!(
        Box::pin(run(from, node, SyncRole::Responder, access)),
        // The other Node ignores the rules.
        Box::pin(run(to, peer, SyncRole::Initiator, Access::Granted)),
    );
    let sent = sent.lock().expect("recorded frames").clone();
    ([node.is_ok(), peer.is_ok()], sent)
}

fn contains(bytes: &[u8], text: &[u8]) -> bool {
    bytes.windows(text.len()).any(|window| window == text)
}

fn kv() -> (AccountStore, EncryptedKeys) {
    let database = KvDatabase::in_memory();
    let keys = EncryptedKeys::open(database.client(), SECRET).expect("signing keys");
    (AccountStore::Kv(Arc::new(database)), keys)
}

async fn identity() -> AccountStore {
    let database = Database::in_memory();
    idp_service::ofdb::up(&database.client())
        .await
        .expect("IdP schema");
    database
        .client()
        .execute_sql(
            "INSERT INTO local_user_password_verifiers VALUES ('user', 'hash of user')",
            None,
        )
        .await
        .expect("account");
    AccountStore::Sql(database)
}

#[tokio::test]
async fn frames_hold_encrypted_keys_and_no_readable_private_key() {
    let (full, full_keys) = kv();
    let key = full_keys.ensure_master_key("issuer").expect("issuer key");
    let (new, new_keys) = kv();
    let (complete, frames) = sync(&full, &new, Access::Granted).await;
    assert_eq!(complete, [true; 2]);
    let received = new_keys.ensure_master_key("issuer").expect("issuer key");
    let text = key.to_xprv_string();
    assert_eq!(received.to_xprv_string(), text);
    let AccountStore::Kv(new) = new else {
        unreachable!("the store holds keys");
    };
    // A frame can be compressed, so the received records are checked too.
    let records = new.client().scan_all().await.expect("records");
    assert_eq!(records.len(), 1);
    let records = postcard::to_allocvec(&records).expect("record bytes");
    let scalar = key.to_xyd().expect("private scalar").2;
    assert_ne!(frames.len(), 0);
    for bytes in [&frames, &records] {
        for private in [text.as_bytes(), &scalar, &SECRET] {
            assert!(!contains(bytes, private));
        }
    }
    EncryptedKeys::open(new.client(), [1; 32]).expect_err("another secret");
}

#[tokio::test]
async fn a_refused_node_gets_no_frame_of_any_store() {
    let (keys, full_keys) = kv();
    full_keys.ensure_master_key("issuer").expect("issuer key");
    for (full, empty) in [
        (keys, AccountStore::Kv(Arc::new(KvDatabase::in_memory()))),
        (identity().await, AccountStore::Sql(Database::in_memory())),
    ] {
        for access in [Access::Denied, Access::Unavailable] {
            let (complete, frames) = sync(&full, &empty, access).await;
            assert_eq!(complete, [false; 2], "{access:?}");
            assert!(frames.is_empty(), "{access:?}");
        }
        let (complete, frames) = sync(&full, &empty, Access::Granted).await;
        assert_eq!(complete, [true; 2]);
        assert_ne!(frames.len(), 0);
    }
}
