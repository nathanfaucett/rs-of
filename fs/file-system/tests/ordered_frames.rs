mod common;

use common::allow_all;
use std::{env, fmt, fs, sync::Arc, time::Duration};

use serde::{Deserialize, Serialize, Serializer, ser::Error as _};
use tokio::{
    sync::{Mutex, mpsc},
    time::timeout,
};
use uuid::Uuid;

use file_system::{
    Error, FileSystem, OperationControl, OrderedFrames, RemoteOperation, Residency,
    exchange_ordered_metadata, fetch_ordered_file, serve_ordered_file,
};

const SOURCE: &str = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
const NATIVE: &str = "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c";
const CLEAN: &str = "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025";
const PATH: &str = "images/attachment.bin";

// Match EndpointId's JSON form but reject binary serialization: the file wire uses strings.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
struct NativePeer(String);

impl fmt::Display for NativePeer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for NativePeer {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if serializer.is_human_readable() {
            self.0.serialize(serializer)
        } else {
            Err(S::Error::custom("native peer on the browser wire"))
        }
    }
}

#[derive(Clone)]
struct MemoryFrames {
    outgoing: mpsc::Sender<Vec<u8>>,
    incoming: Arc<Mutex<mpsc::Receiver<Vec<u8>>>>,
}

impl MemoryFrames {
    fn pair() -> (Self, Self) {
        let (left, to_left) = mpsc::channel(1);
        let (right, to_right) = mpsc::channel(1);
        (
            Self {
                outgoing: right,
                incoming: Arc::new(Mutex::new(to_left)),
            },
            Self {
                outgoing: left,
                incoming: Arc::new(Mutex::new(to_right)),
            },
        )
    }
}

impl OrderedFrames for MemoryFrames {
    async fn send(&self, frame: Vec<u8>) -> Result<(), Error> {
        self.outgoing
            .send(frame)
            .await
            .map_err(|_error| Error::Offline)
    }

    async fn receive(&self) -> Result<Vec<u8>, Error> {
        self.incoming
            .lock()
            .await
            .recv()
            .await
            .ok_or(Error::Offline)
    }

    fn check(&self) -> Result<(), Error> {
        Ok(())
    }
}

async fn upload(source: &FileSystem<String>, native: &FileSystem<NativePeer>, revision: Uuid) {
    let (left, right) = MemoryFrames::pair();
    tokio::try_join!(
        exchange_ordered_metadata(
            source,
            NATIVE.to_owned(),
            left,
            allow_all(),
            ofdb_kv::SyncRole::Initiator,
            Default::default()
        ),
        exchange_ordered_metadata(
            native,
            NativePeer(SOURCE.to_owned()),
            right,
            allow_all(),
            ofdb_kv::SyncRole::Responder,
            Default::default()
        ),
    )
    .expect("upload metadata");
    assert_eq!(
        native.revision(PATH).await.expect("uploaded metadata"),
        revision
    );
    assert!(!native.has_content(PATH).await.expect("metadata only"));
    let (left, right) = MemoryFrames::pair();
    tokio::try_join!(
        serve_ordered_file(source, PATH, NATIVE.to_owned(), left, allow_all()),
        fetch_ordered_file(
            native,
            PATH,
            NativePeer(SOURCE.to_owned()),
            right,
            allow_all()
        ),
    )
    .expect("upload bytes");
    assert!(native.has_content(PATH).await.expect("uploaded content"));
}

#[tokio::test]
async fn uploads_and_restores_exact_revision_without_the_source() {
    let root = env::temp_dir().join(format!("offs-ordered-{}", Uuid::now_v7()));
    let source_root = root.join("source");
    let native_root = root.join("native");
    let source = FileSystem::open(&source_root, SOURCE.to_owned())
        .await
        .expect("source opens");
    let native_id = NativePeer(NATIVE.to_owned());
    let native = FileSystem::open(&native_root, native_id.clone())
        .await
        .expect("native opens");
    source
        .set_residency("", Residency::Full)
        .await
        .expect("full source");
    let mut bytes = vec![0x5a; 64 * 1024];
    bytes.extend_from_slice(b"second frame");
    let entry = source.write(PATH, &bytes).await.expect("source writes");
    assert!(source.has_content(PATH).await.expect("source content"));

    timeout(Duration::from_secs(10), async {
        upload(&source, &native, entry.meta.revision).await;

        drop(source);
        fs::remove_dir_all(source_root).expect("discard source replica");
        drop(native);
        let native = FileSystem::open_existing(&native_root, native_id)
            .await
            .expect("native replica reopens");
        let clean = FileSystem::open(root.join("clean"), CLEAN.to_owned())
            .await
            .expect("clean replica opens");
        let (left, right) = MemoryFrames::pair();
        tokio::try_join!(
            exchange_ordered_metadata(
                &native,
                NativePeer(CLEAN.to_owned()),
                left,
                allow_all(),
                ofdb_kv::SyncRole::Initiator,
                Default::default()
            ),
            exchange_ordered_metadata(
                &clean,
                NATIVE.to_owned(),
                right,
                allow_all(),
                ofdb_kv::SyncRole::Responder,
                Default::default()
            ),
        )
        .expect("restore metadata");
        let restored = clean.entry(PATH).await.expect("restored entry");
        assert_eq!(restored.meta.revision, entry.meta.revision);
        assert_eq!(restored.meta.file_id, entry.meta.file_id);
        assert_eq!(restored.meta.providers, [SOURCE.to_owned()].into());
        assert!(!clean.has_content(PATH).await.expect("metadata only"));
        let (left, right) = MemoryFrames::pair();
        tokio::try_join!(
            serve_ordered_file(
                &native,
                PATH,
                NativePeer(CLEAN.to_owned()),
                left,
                allow_all()
            ),
            fetch_ordered_file(&clean, PATH, NATIVE.to_owned(), right, allow_all()),
        )
        .expect("restore from exact connection, not the source provider");
        assert!(clean.has_content(PATH).await.expect("restored content"));
        assert_eq!(
            clean.revision(PATH).await.expect("restored revision"),
            entry.meta.revision
        );
        assert_eq!(clean.read(PATH).await.expect("restored bytes"), bytes);
    })
    .await
    .expect("ordered sessions finish");
    fs::remove_dir_all(root).expect("remove test replicas");
}

#[tokio::test]
async fn denied_publication_does_not_retain_transferred_content() {
    let root = env::temp_dir().join(format!("offs-ordered-{}", Uuid::now_v7()));
    let source = FileSystem::open(root.join("source"), SOURCE.to_owned())
        .await
        .expect("source opens");
    let target = FileSystem::open(root.join("target"), CLEAN.to_owned())
        .await
        .expect("target opens");
    source
        .set_residency("", Residency::Full)
        .await
        .expect("full source");
    let entry = source
        .write(PATH, b"not authorized to publish")
        .await
        .expect("source writes");
    let (left, right) = MemoryFrames::pair();
    timeout(Duration::from_secs(10), async {
        tokio::try_join!(
            exchange_ordered_metadata(
                &source,
                CLEAN.to_owned(),
                left,
                allow_all(),
                ofdb_kv::SyncRole::Initiator,
                Default::default()
            ),
            exchange_ordered_metadata(
                &target,
                SOURCE.to_owned(),
                right,
                allow_all(),
                ofdb_kv::SyncRole::Responder,
                Default::default()
            ),
        )
        .expect("exchange metadata");
        let control = OperationControl::new(move |peer, operation| {
            Box::pin(async move {
                assert_eq!(peer, SOURCE);
                let RemoteOperation::PublishContent { file_id, revision } = operation else {
                    panic!("expected content publication admission");
                };
                assert_eq!(file_id, entry.meta.file_id);
                assert_eq!(revision, entry.meta.revision);
                false
            })
        });
        let (left, right) = MemoryFrames::pair();
        let (served, fetched) = tokio::join!(
            serve_ordered_file(&source, PATH, CLEAN.to_owned(), left, allow_all()),
            fetch_ordered_file(&target, PATH, SOURCE.to_owned(), right, control),
        );
        served.expect("source serves and closes the session");
        assert!(matches!(fetched, Err(Error::PermissionDenied)));
        assert!(
            !target
                .has_content(PATH)
                .await
                .expect("denied bytes are not retained")
        );
    })
    .await
    .expect("ordered sessions finish");
    drop((source, target));
    fs::remove_dir_all(root).expect("remove test replicas");
}

#[tokio::test]
async fn rejects_v1_metadata_gossip() {
    let root = env::temp_dir().join(format!("offs-ordered-{}", Uuid::now_v7()));
    let target = FileSystem::open(&root, CLEAN.to_owned())
        .await
        .expect("target opens");
    let (legacy, current) = MemoryFrames::pair();
    // Version 1, SnapshotDelta, zero snapshots.
    legacy.send(vec![1, 1, 0]).await.expect("send legacy frame");
    let result = exchange_ordered_metadata(
        &target,
        SOURCE.to_owned(),
        current,
        allow_all(),
        ofdb_kv::SyncRole::Responder,
        Default::default(),
    )
    .await;
    assert!(
        matches!(result, Err(Error::UnsupportedSyncProtocolVersion(1))),
        "{result:?}"
    );
    drop(target);
    fs::remove_dir_all(root).expect("remove test replica");
}
