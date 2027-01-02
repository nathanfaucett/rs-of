use std::{collections::BTreeSet, io, sync::Arc};

use ofdb_kv::history::{Message, SyncRole, decode_frame};
use ofdb_kv::{Database, SyncConfig};
use tokio::sync::mpsc;

use super::{DatabaseSessions, Key};
use crate::database_protocol::{DatabaseKind, DatabaseResourceDescriptor};
use crate::load_log_test_support::{record_loads, take_loads};

const UNRELATED_KEYS: usize = 100;

struct Link {
    send: mpsc::Sender<Vec<u8>>,
    receive: mpsc::Receiver<Vec<u8>>,
    sent: Vec<Message>,
    frames_left: usize,
}

impl ofdb_sql::SyncTransport for Link {
    type Error = io::Error;

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        self.receive
            .recv()
            .await
            .ok_or_else(|| io::ErrorKind::UnexpectedEof.into())
    }

    async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        self.frames_left = self
            .frames_left
            .checked_sub(1)
            .ok_or(io::ErrorKind::BrokenPipe)?;
        if let Ok(message) = decode_frame::<io::Error>(&frame, SyncConfig::default()) {
            self.sent.push(message);
        }
        self.send
            .send(frame)
            .await
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
    }
}

fn open() -> Arc<Database> {
    let path = std::env::temp_dir().join(format!("kv-checkpoint-{}", uuid::Uuid::now_v7()));
    let database = Database::open(&path).expect("open Replica");
    std::fs::remove_file(path).expect("unlink the open Replica");
    Arc::new(database)
}

struct Node {
    sessions: DatabaseSessions,
    key: Key,
    database: Arc<Database>,
}

impl Node {
    fn new() -> Self {
        Self::for_application("app")
    }

    fn for_application(application_id: &str) -> Self {
        let resource = DatabaseResourceDescriptor {
            kind: DatabaseKind::Kv,
            owner_subject: "owner".into(),
            application_id: application_id.into(),
            database_id: "db".into(),
        };
        Self {
            sessions: DatabaseSessions::default(),
            key: DatabaseSessions::key(iroh::SecretKey::generate().public(), &resource),
            database: open(),
        }
    }

    async fn set(&self, key: &str, value: i64) {
        self.database
            .client()
            .set(key, value, None)
            .await
            .expect("local edit");
    }
}

struct Round {
    result: io::Result<()>,
    /// Whether each side asked for a broad comparison.
    broad: [bool; 2],
    /// Keys that either side named for comparison.
    keys: Vec<String>,
    /// Stored documents that either side described, as printable IDs.
    documents: Vec<String>,
}

async fn round(left: &Node, right: &Node, generation: u64, frames_left: usize) -> Round {
    let (a, c) = mpsc::channel(1);
    let (b, d) = mpsc::channel(1);
    let link = |send, receive| Link {
        send,
        receive,
        sent: Vec::new(),
        frames_left,
    };
    let run = |node: &Node, mut link: Link, role| {
        let checkpoint = node
            .sessions
            .kv_checkpoint(&node.key, generation, &node.database)
            .expect("checkpoint");
        let database = Arc::clone(&node.database);
        async move {
            let config = SyncConfig {
                max_inventory_entries: 8,
                ..SyncConfig::default()
            };
            let result = checkpoint
                .exchange(&database, &mut link, role, config, || async { Ok(()) })
                .await
                .map_err(|error| io::Error::other(error.to_string()));
            (result, link.sent)
        }
    };
    let ((first, sent), (second, other)) = tokio::join!(
        run(left, link(a, d), SyncRole::Initiator),
        run(right, link(b, c), SyncRole::Responder)
    );
    let broad =
        |sent: &[Message]| matches!(sent.first(), Some(Message::Selection { all: true, .. }));
    let broad = [broad(&sent), broad(&other)];
    let (mut keys, mut documents) = (BTreeSet::new(), BTreeSet::new());
    for message in sent.into_iter().chain(other) {
        match message {
            Message::Keys { keys: named, .. } => keys.extend(named),
            Message::Manifest { entries, .. } => documents.extend(
                entries
                    .iter()
                    .map(|entry| String::from_utf8_lossy(&entry.id).into_owned()),
            ),
            _ => {}
        }
    }
    Round {
        result: first.and(second),
        broad,
        keys: keys.into_iter().collect(),
        documents: documents.into_iter().collect(),
    }
}

#[tokio::test]
async fn established_checkpoints_visit_only_edited_keys_on_both_roles() {
    let (left, right) = (Node::new(), Node::new());
    for index in 0..UNRELATED_KEYS {
        left.set(&format!("unrelated-{index:03}"), 0).await;
    }
    let first = round(&left, &right, 0, usize::MAX).await;
    first.result.expect("first exchange");
    assert_eq!(first.documents.len(), UNRELATED_KEYS);
    // Applying the first exchange is a local commit on the receiver.
    round(&left, &right, 0, usize::MAX)
        .await
        .result
        .expect("settle");

    let idle = round(&left, &right, 0, usize::MAX).await;
    idle.result.expect("idle exchange");
    assert_eq!(idle.broad, [false, false]);
    assert!(idle.keys.is_empty() && idle.documents.is_empty());

    for (node, key) in [(&left, "from-initiator"), (&right, "from-responder")] {
        node.set(key, 1).await;
        let edit = round(&left, &right, 0, usize::MAX).await;
        edit.result.expect("single edit exchange");
        assert_eq!(edit.broad, [false, false]);
        assert_eq!(edit.keys, [key]);
        assert_eq!(edit.documents.len(), 1);
        assert!(edit.documents[0].contains(key));
        round(&left, &right, 0, usize::MAX)
            .await
            .result
            .expect("settle");
    }
}

#[tokio::test]
async fn idle_rounds_read_no_stored_documents_in_any_application() {
    record_loads();
    let applications = ["first", "second", "third"]
        .map(|id| (Node::for_application(id), Node::for_application(id)));
    for (left, right) in &applications {
        for index in 0..UNRELATED_KEYS {
            left.set(&format!("unrelated-{index:03}"), 0).await;
        }
        for _ in 0..2 {
            round(left, right, 0, usize::MAX)
                .await
                .result
                .expect("settle");
        }
    }
    assert!(!take_loads().is_empty(), "the load log records exchanges");

    for (left, right) in &applications {
        round(left, right, 0, usize::MAX)
            .await
            .result
            .expect("idle exchange");
    }
    assert_eq!(take_loads(), Vec::<String>::new());
}

#[tokio::test]
async fn admission_replica_endpoint_and_discard_invalidate_a_checkpoint() {
    let mut node = Node::new();
    let get = |node: &Node, key: &Key, generation| {
        node.sessions
            .kv_checkpoint(key, generation, &node.database)
            .expect("checkpoint")
    };
    let first = get(&node, &node.key, 0);
    assert!(Arc::ptr_eq(&first, &get(&node, &node.key, 0)));

    let admitted = get(&node, &node.key, 1);
    assert!(!Arc::ptr_eq(&first, &admitted), "admission changed");

    let mut endpoint = node.key.clone();
    endpoint.0 = iroh::SecretKey::generate().public();
    assert!(!Arc::ptr_eq(&admitted, &get(&node, &endpoint, 1)));

    node.database = open();
    let reopened = get(&node, &node.key, 1);
    assert!(!Arc::ptr_eq(&admitted, &reopened), "Replica reopened");

    node.sessions.discard_checkpoint(&node.key);
    assert!(!Arc::ptr_eq(&reopened, &get(&node, &node.key, 1)));
}

#[tokio::test]
async fn interrupted_broad_exchange_resumes_after_completed_ranges() {
    let (left, right) = (Node::new(), Node::new());
    for index in 0..UNRELATED_KEYS {
        left.set(&format!("unrelated-{index:03}"), 0).await;
    }
    let interrupted = round(&left, &right, 0, 40).await;
    interrupted.result.expect_err("link drops mid exchange");

    let resumed = round(&left, &right, 0, usize::MAX).await;
    resumed.result.expect("resumed exchange");
    assert_eq!(resumed.broad, [true, true]);
    assert!(
        resumed.documents.len() < UNRELATED_KEYS
            && !resumed
                .documents
                .iter()
                .any(|id| id.contains("unrelated-000")),
        "a completed range is not compared again"
    );
    for index in 0..UNRELATED_KEYS {
        assert!(
            right
                .database
                .client()
                .get(&format!("unrelated-{index:03}"))
                .await
                .expect("replicated read")
                .is_some()
        );
    }
}
