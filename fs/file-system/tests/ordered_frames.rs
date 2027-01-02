mod common;

use common::allow_all;
use std::{
    cell::RefCell,
    env, fmt, fs,
    path::Path,
    sync::{
        Arc, Once,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use bytes::Bytes;
use futures_util::StreamExt;
use ofdb_kv::{
    Database, SyncConfig, SyncRole, Value,
    history::{Message, Rejection, decode_frame, encode_frame},
};
use serde::{Deserialize, Serialize, Serializer, ser::Error as _};
use tokio::{
    sync::{Mutex, mpsc},
    time::{sleep, timeout},
};
use uuid::Uuid;

use file_system::{
    ContentChanges, Error, FileSystem, OperationControl, OrderedFrames, RemoteOperation, Residency,
    SyncError,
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
    sent: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl MemoryFrames {
    fn pair() -> (Self, Self) {
        let (left, to_left) = mpsc::channel(1);
        let (right, to_right) = mpsc::channel(1);
        (
            Self {
                outgoing: right,
                incoming: Arc::new(Mutex::new(to_left)),
                sent: Arc::default(),
            },
            Self {
                outgoing: left,
                incoming: Arc::new(Mutex::new(to_right)),
                sent: Arc::default(),
            },
        )
    }
}

impl OrderedFrames for MemoryFrames {
    async fn send(&self, frame: Vec<u8>) -> Result<(), Error> {
        self.sent.lock().await.push(frame.clone());
        self.outgoing
            .send(frame)
            .await
            .map_err(|_error| Error::Offline)
    }

    async fn receive(&self, max_bytes: usize) -> Result<Vec<u8>, Error> {
        let frame = self
            .incoming
            .lock()
            .await
            .recv()
            .await
            .ok_or(Error::Offline)?;
        if frame.len() > max_bytes {
            return Err(Error::SyncFrameTooLarge);
        }
        Ok(frame)
    }

    fn check(&self) -> Result<(), Error> {
        Ok(())
    }
}

async fn metadata_manifest_count(
    left: &FileSystem<String>,
    right: &FileSystem<String>,
    left_changes: &mut ContentChanges,
    right_changes: &mut ContentChanges,
) -> usize {
    let (outgoing, incoming) = MemoryFrames::pair();
    let sent = Arc::clone(&outgoing.sent);
    let config = SyncConfig::default();
    tokio::try_join!(
        Box::pin(left.exchange_metadata(
            NATIVE.to_owned(),
            outgoing,
            allow_all(),
            SyncRole::Initiator,
            config,
            Some(left_changes)
        )),
        Box::pin(right.exchange_metadata(
            SOURCE.to_owned(),
            incoming,
            allow_all(),
            SyncRole::Responder,
            config,
            Some(right_changes)
        )),
    )
    .expect("exchange selected metadata");
    sent.lock()
        .await
        .iter()
        .filter_map(|frame| {
            match decode_frame::<Error>(frame, config).expect("decode metadata frame") {
                Message::Manifest { entries, .. } => Some(entries.len()),
                _ => None,
            }
        })
        .sum()
}

#[tokio::test]
async fn selected_metadata_exchanges_changes_from_both_peers_and_recovers() {
    let root = env::temp_dir().join(format!("offs-ordered-{}", Uuid::now_v7()));
    let left = FileSystem::open(root.join("left"), SOURCE.to_owned())
        .await
        .unwrap();
    let right = FileSystem::open(root.join("right"), NATIVE.to_owned())
        .await
        .unwrap();
    left.set_residency("", Residency::Full).await.unwrap();
    right.set_residency("", Residency::Full).await.unwrap();
    for index in 0..32 {
        left.client()
            .write(&format!("image-{index}"), b"original")
            .await
            .unwrap();
    }
    let mut left_changes = left.content_changes().await.unwrap();
    let mut right_changes = right.content_changes().await.unwrap();
    let mut content_changes = left.content_changes().await.unwrap();

    assert_eq!(
        metadata_manifest_count(&left, &right, &mut left_changes, &mut right_changes).await,
        32
    );
    // A follow-up may advertise changes imported by the previous exchange.
    metadata_manifest_count(&left, &right, &mut left_changes, &mut right_changes).await;
    let initial = left
        .content_work(&mut content_changes, false)
        .await
        .unwrap();
    assert!(content_changes.acknowledge(&initial));

    assert_eq!(
        metadata_manifest_count(&left, &right, &mut left_changes, &mut right_changes).await,
        0
    );
    assert_eq!(
        left.content_work(&mut content_changes, false)
            .await
            .unwrap()
            .visited,
        0
    );
    let changed = right
        .client()
        .write("image-1", b"updated remotely")
        .await
        .unwrap();
    assert_eq!(
        metadata_manifest_count(&left, &right, &mut left_changes, &mut right_changes).await,
        1
    );
    let selected = left
        .content_work(&mut content_changes, false)
        .await
        .unwrap();
    assert_eq!(selected.visited, 1);
    assert_eq!(selected.files[0].meta.revision, changed.meta.revision);

    // A new checkpoint forces a full exchange for both peers.
    let mut reattached = right.content_changes().await.unwrap();
    assert_eq!(
        metadata_manifest_count(&left, &right, &mut left_changes, &mut reattached).await,
        32
    );

    left.client().rename("image-0", "renamed").await.unwrap();
    assert!(!left.client().has_content("image-0").await.unwrap());
    assert!(left.client().has_content("renamed").await.unwrap());
    assert!(matches!(
        left.client().has_content("../invalid").await,
        Err(Error::InvalidPath)
    ));
    left.client().delete("renamed").await.unwrap();
    assert!(!left.client().has_content("renamed").await.unwrap());
    drop((left, right));
    fs::remove_dir_all(root).unwrap();
}

async fn upload(source: &FileSystem<String>, native: &FileSystem<NativePeer>, revision: Uuid) {
    let (left, right) = MemoryFrames::pair();
    tokio::try_join!(
        Box::pin(source.exchange_metadata(
            NATIVE.to_owned(),
            left,
            allow_all(),
            ofdb_kv::SyncRole::Initiator,
            SyncConfig::default(),
            None
        )),
        Box::pin(native.exchange_metadata(
            NativePeer(SOURCE.to_owned()),
            right,
            allow_all(),
            ofdb_kv::SyncRole::Responder,
            SyncConfig::default(),
            None
        )),
    )
    .expect("upload metadata");
    assert_eq!(
        native
            .client()
            .revision(PATH)
            .await
            .expect("uploaded metadata"),
        revision
    );
    assert!(
        !native
            .client()
            .has_content(PATH)
            .await
            .expect("metadata only")
    );
    let (left, right) = MemoryFrames::pair();
    tokio::try_join!(
        Box::pin(source.serve_file(PATH, NATIVE.to_owned(), left, allow_all())),
        Box::pin(native.fetch_file(PATH, NativePeer(SOURCE.to_owned()), right, allow_all())),
    )
    .expect("upload bytes");
    assert!(
        native
            .client()
            .has_content(PATH)
            .await
            .expect("uploaded content")
    );
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "one staged upload and restore scenario"
)]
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
    let original = "images/original.bin";
    let empty = source
        .client()
        .create_file(original)
        .await
        .expect("create empty file");
    source
        .client()
        .write_at(
            original,
            empty.meta.revision,
            2,
            Bytes::from(vec![0x5a; 64 * 1024]),
        )
        .await
        .expect("write after a zero-filled gap");
    let written = source
        .client()
        .revision(original)
        .await
        .expect("written revision");
    source
        .client()
        .truncate(original, written, 64 * 1024)
        .await
        .expect("truncate file");
    source
        .client()
        .append(original, b"second frame")
        .await
        .expect("append bytes");
    source
        .client()
        .rename(original, PATH)
        .await
        .expect("rename file");
    let entry = source.client().entry(PATH).await.expect("renamed file");
    let mut bytes = vec![0x5a; 64 * 1024];
    bytes[..2].fill(0);
    bytes.extend_from_slice(b"second frame");
    assert!(
        source
            .client()
            .has_content(PATH)
            .await
            .expect("source content")
    );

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
            Box::pin(native.exchange_metadata(
                NativePeer(CLEAN.to_owned()),
                left,
                allow_all(),
                ofdb_kv::SyncRole::Initiator,
                SyncConfig::default(),
                None
            )),
            Box::pin(clean.exchange_metadata(
                NATIVE.to_owned(),
                right,
                allow_all(),
                ofdb_kv::SyncRole::Responder,
                SyncConfig::default(),
                None
            )),
        )
        .expect("restore metadata");
        let restored = clean.client().entry(PATH).await.expect("restored entry");
        assert_eq!(restored.meta.revision, entry.meta.revision);
        assert_eq!(restored.meta.file_id, entry.meta.file_id);
        assert_eq!(restored.meta.providers, [SOURCE.to_owned()].into());
        assert!(
            !clean
                .client()
                .has_content(PATH)
                .await
                .expect("metadata only")
        );
        let (left, right) = MemoryFrames::pair();
        tokio::try_join!(
            Box::pin(native.serve_file(PATH, NativePeer(CLEAN.to_owned()), left, allow_all())),
            Box::pin(clean.fetch_file(PATH, NATIVE.to_owned(), right, allow_all())),
        )
        .expect("restore from exact connection, not the source provider");
        assert!(
            clean
                .client()
                .has_content(PATH)
                .await
                .expect("restored content")
        );
        assert_eq!(
            clean
                .client()
                .revision(PATH)
                .await
                .expect("restored revision"),
            entry.meta.revision
        );
        assert_eq!(
            clean.client().read(PATH).await.expect("restored bytes"),
            bytes
        );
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
        .client()
        .write(PATH, b"not authorized to publish")
        .await
        .expect("source writes");
    let (left, right) = MemoryFrames::pair();
    timeout(Duration::from_secs(10), async {
        tokio::try_join!(
            Box::pin(source.exchange_metadata(
                CLEAN.to_owned(),
                left,
                allow_all(),
                ofdb_kv::SyncRole::Initiator,
                SyncConfig::default(),
                None
            )),
            Box::pin(target.exchange_metadata(
                SOURCE.to_owned(),
                right,
                allow_all(),
                ofdb_kv::SyncRole::Responder,
                SyncConfig::default(),
                None
            )),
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
        let fetched = tokio::select! {
            served = source.serve_file(PATH, CLEAN.to_owned(), left, allow_all()) => {
                panic!("denied fetch started a session: {served:?}");
            }
            fetched = target.fetch_file(PATH, SOURCE.to_owned(), right, control) => fetched,
        };
        assert!(matches!(
            fetched.as_ref().map_err(SyncError::cause),
            Err(Error::PermissionDenied)
        ));
        assert!(
            !target
                .client()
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
async fn rejects_malformed_metadata_frame() {
    let root = env::temp_dir().join(format!("offs-ordered-{}", Uuid::now_v7()));
    let target = FileSystem::open(&root, CLEAN.to_owned())
        .await
        .expect("target opens");
    let (peer, current) = MemoryFrames::pair();
    peer.send(vec![0xff, 1, 0])
        .await
        .expect("send malformed frame");
    let result = Box::pin(target.exchange_metadata(
        SOURCE.to_owned(),
        current,
        allow_all(),
        ofdb_kv::SyncRole::Responder,
        SyncConfig::default(),
        None,
    ))
    .await;
    assert!(
        matches!(
            result.as_ref().map_err(SyncError::cause),
            Err(Error::InvalidSyncFrame(_))
        ),
        "{result:?}"
    );
    drop(target);
    fs::remove_dir_all(root).expect("remove test replica");
}

#[tokio::test]
async fn peer_capacity_rejection_is_a_capacity_error() {
    let root = env::temp_dir().join(format!("offs-ordered-{}", Uuid::now_v7()));
    let target = FileSystem::open(&root, CLEAN.to_owned())
        .await
        .expect("target opens");
    let (peer, frames) = MemoryFrames::pair();
    let config = SyncConfig::default();
    peer.send(
        encode_frame(&Message::Abort(Rejection::Capacity), config).expect("encode rejection"),
    )
    .await
    .expect("send rejection");
    let result = Box::pin(target.exchange_metadata(
        SOURCE.to_owned(),
        frames,
        allow_all(),
        SyncRole::Responder,
        config,
        None,
    ))
    .await;
    assert!(
        matches!(
            result.as_ref().map_err(SyncError::cause),
            Err(Error::SyncCapacity { .. })
        ),
        "{result:?}"
    );
    drop(target);
    fs::remove_dir_all(root).expect("remove test replica");
}

#[tokio::test]
async fn metadata_exchange_charges_frames_to_the_same_session() {
    let root = env::temp_dir().join(format!("offs-ordered-{}", Uuid::now_v7()));
    let target = FileSystem::open(&root, CLEAN.to_owned())
        .await
        .expect("target opens");
    let (peer, frames) = MemoryFrames::pair();
    let config = SyncConfig {
        max_session_bytes: 2,
        ..SyncConfig::default()
    };
    peer.send(
        encode_frame(
            &Message::Selection {
                all: true,
                limits: config,
            },
            config,
        )
        .expect("encode selection"),
    )
    .await
    .expect("send selection");
    let result = Box::pin(target.exchange_metadata(
        SOURCE.to_owned(),
        frames,
        allow_all(),
        SyncRole::Responder,
        config,
        None,
    ))
    .await;
    assert!(
        matches!(
            result.as_ref().map_err(SyncError::cause),
            Err(Error::SyncSessionTooLarge { max: 2, .. })
        ),
        "{result:?}"
    );
    drop(target);
    fs::remove_dir_all(root).expect("remove test replica");
}

const TEST_CONFIG: ofdb_kv::SyncConfig = ofdb_kv::SyncConfig {
    max_frame_bytes: 32 * 1024,
    max_snapshots_per_batch: 3,
    max_inventory_bytes: 16 * 1024 * 1024,
    max_inventory_entries: 1000,
    max_session_bytes: 64 * 1024 * 1024,
};

async fn exchange_bounded(
    source: &FileSystem<String>,
    target: &FileSystem<String>,
    target_control: OperationControl<String>,
) -> Result<(usize, usize), Error> {
    exchange_with_limit(source, target, target_control, TEST_CONFIG).await
}

async fn exchange_with_limit(
    source: &FileSystem<String>,
    target: &FileSystem<String>,
    target_control: OperationControl<String>,
    config: SyncConfig,
) -> Result<(usize, usize), Error> {
    let (left, right) = MemoryFrames::pair();
    let left_sent = Arc::clone(&left.sent);
    let right_sent = Arc::clone(&right.sent);
    timeout(Duration::from_secs(60), async {
        tokio::try_join!(
            Box::pin(source.exchange_metadata(
                CLEAN.to_owned(),
                left,
                allow_all(),
                SyncRole::Initiator,
                config,
                None
            )),
            Box::pin(target.exchange_metadata(
                SOURCE.to_owned(),
                right,
                target_control,
                SyncRole::Responder,
                config,
                None
            )),
        )
    })
    .await
    .expect("metadata exchange deadline")
    .map_err(SyncError::into_cause)?;
    let mut bytes = 0;
    let mut data = 0;
    for transcript in [left_sent, right_sent] {
        for frame in transcript.lock().await.iter() {
            assert!(frame.len() <= config.max_frame_bytes);
            let count = match decode_frame::<Error>(frame, config) {
                Ok(Message::Changes(items)) => items.len(),
                Ok(Message::Snapshots(items)) => items.len(),
                _ => continue,
            };
            assert!(count <= config.max_snapshots_per_batch);
            bytes += frame.len();
            data += count;
        }
    }
    Ok((bytes, data))
}

#[tokio::test]
async fn large_history_restores_and_reconnect_sends_only_changed_documents() {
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
        .expect("Full source");
    target
        .set_residency("", Residency::Full)
        .await
        .expect("Full target");
    for i in 0..160 {
        let path = format!("{i:03}{}", "a".repeat(8192));
        source
            .client()
            .create_dir(&path)
            .await
            .expect("create large metadata entry");
    }
    let removed = format!("000{}", "a".repeat(8192));
    let (bytes, count) = exchange_bounded(&source, &target, allow_all())
        .await
        .expect("first contact");
    assert!(bytes > 1024 * 1024);
    assert_eq!(count, 160);
    assert_eq!(
        target
            .client()
            .list("")
            .await
            .expect("list first restore")
            .len(),
        160
    );
    source
        .client()
        .delete(&removed)
        .await
        .expect("offline deletion");
    source
        .client()
        .create_dir("left")
        .await
        .expect("offline source edit");
    target
        .client()
        .create_dir("right")
        .await
        .expect("offline target edit");
    let (_, count) = exchange_bounded(&source, &target, allow_all())
        .await
        .expect("reconnect");
    assert_eq!(count, 3);
    assert_eq!(
        exchange_bounded(&source, &target, allow_all())
            .await
            .expect("no-op reconnect"),
        (0, 0)
    );
    let late = FileSystem::open(root.join("late"), CLEAN.to_owned())
        .await
        .expect("late joiner opens");
    exchange_bounded(&target, &late, allow_all())
        .await
        .expect("late joiner restores");
    for replica in [&source, &target, &late] {
        assert!(matches!(
            replica.client().entry(&removed).await,
            Err(Error::NotFound)
        ));
        assert_eq!(
            replica
                .client()
                .list("")
                .await
                .expect("list converged replica")
                .len(),
            161
        );
        replica
            .client()
            .entry("left")
            .await
            .expect("source edit visible");
        replica
            .client()
            .entry("right")
            .await
            .expect("target edit visible");
    }
    drop((source, target, late));
    fs::remove_dir_all(root).expect("remove test replicas");
}

#[tokio::test]
async fn reopening_after_a_denied_batch_imports_only_missing_metadata() {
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
        .expect("Full source");
    for path in ["a", "b", "c", "d"] {
        source
            .client()
            .create_dir(path)
            .await
            .expect("create metadata entry");
    }
    let imports = Arc::new(AtomicUsize::new(0));
    let control = OperationControl::new(move |_, operation| {
        let allow = !matches!(operation, RemoteOperation::ImportSnapshots)
            || imports.fetch_add(1, Ordering::SeqCst) == 0;
        Box::pin(async move { allow })
    });
    assert!(matches!(
        exchange_bounded(&source, &target, control).await,
        Err(Error::PermissionDenied)
    ));
    let retained = target.client().list("").await.expect("list admitted batch");
    assert_eq!(retained.len(), 3);
    drop(target);
    let target = FileSystem::open_existing(root.join("target"), CLEAN.to_owned())
        .await
        .expect("reopen after the interrupted exchange");
    assert_eq!(
        target.client().list("").await.expect("retained metadata"),
        retained
    );
    assert_eq!(
        exchange_bounded(&source, &target, allow_all())
            .await
            .expect("retry")
            .1,
        1
    );
    assert_eq!(
        target
            .client()
            .list("")
            .await
            .expect("list all entries")
            .len(),
        4
    );
    assert_eq!(
        exchange_bounded(&source, &target, allow_all())
            .await
            .expect("verify inventory"),
        (0, 0),
    );
    drop((source, target));
    fs::remove_dir_all(root).expect("remove test replicas");
}

#[tokio::test]
async fn metadata_export_policy_and_cancellation_fence_outbound_frames() {
    use ofdb_kv::SyncRole;
    use tokio::sync::Notify;

    let root = env::temp_dir().join(format!("offs-ordered-{}", Uuid::now_v7()));
    let source = FileSystem::open(&root, SOURCE.to_owned())
        .await
        .expect("source opens");
    let (left, right) = MemoryFrames::pair();
    let denied = OperationControl::new(|_, _| Box::pin(async { false }));
    assert!(matches!(
        Box::pin(source.exchange_metadata(
            CLEAN.to_owned(),
            left.clone(),
            denied,
            SyncRole::Initiator,
            TEST_CONFIG,
            None
        ))
        .await
        .as_ref()
        .map_err(SyncError::cause),
        Err(Error::PermissionDenied)
    ));
    assert!(left.sent.lock().await.is_empty());

    left.send(vec![0]).await.expect("fill the outgoing channel");
    let admitted = Arc::new(Notify::new());
    let control = OperationControl::new({
        let admitted = Arc::clone(&admitted);
        move |_, operation| {
            assert!(matches!(operation, RemoteOperation::ExportSnapshots));
            admitted.notify_one();
            Box::pin(async { true })
        }
    });
    let (result, ()) = timeout(Duration::from_secs(5), async {
        tokio::join!(
            Box::pin(source.exchange_metadata(
                CLEAN.to_owned(),
                left,
                control.clone(),
                SyncRole::Initiator,
                TEST_CONFIG,
                None
            )),
            async {
                admitted.notified().await;
                control.cancel();
            },
        )
    })
    .await
    .expect("cancellation releases the blocked send");
    assert!(matches!(
        result.as_ref().map_err(SyncError::cause),
        Err(Error::Cancelled)
    ));
    assert_eq!(
        right.receive(32).await.expect("only filler was admitted"),
        [0]
    );
    assert!(matches!(right.receive(32).await, Err(Error::Offline)));
    drop(source);
    fs::remove_dir_all(root).expect("remove test replica");
}

async fn corrupt_metadata(root: &Path, path: &str) {
    let db = Database::open_with_table(root.join("metadata.redb"), "metadata")
        .expect("open fixture metadata");
    db.client()
        .set(path, Value::Blob(b"{}".to_vec()), None)
        .await
        .expect("seed malformed metadata");
}

async fn edit_metadata(
    root: &Path,
    read_path: &str,
    write_path: &str,
    edit: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>),
) {
    let db = Database::open_with_table(root.join("metadata.redb"), "metadata")
        .expect("open fixture metadata");
    let client = db.client();
    let Some(Value::Blob(bytes)) = client.get(read_path).await.expect("read metadata") else {
        panic!("expected File Entry metadata");
    };
    let mut metadata: serde_json::Value = serde_json::from_slice(&bytes).expect("decode metadata");
    edit(metadata.as_object_mut().expect("File Entry object"));
    client
        .set(
            write_path,
            Value::Blob(serde_json::to_vec(&metadata).expect("encode metadata")),
            None,
        )
        .await
        .expect("seed edited metadata");
}

#[tokio::test]
async fn malformed_snapshot_rolls_back_the_batch() {
    let root = env::temp_dir().join(format!("offs-invalid-{}", Uuid::now_v7()));
    let source_root = root.join("source");
    let source = FileSystem::open(&source_root, SOURCE.to_owned())
        .await
        .expect("source");
    source
        .set_residency("", Residency::Full)
        .await
        .expect("full");
    source
        .client()
        .write("a-valid", b"valid")
        .await
        .expect("write");
    drop(source);
    corrupt_metadata(&source_root, "z-invalid").await;
    let source = FileSystem::open(&source_root, SOURCE.to_owned())
        .await
        .expect("reopen");
    let native = FileSystem::open(root.join("native"), NATIVE.to_owned())
        .await
        .expect("native");
    assert_invalid_exchange(&source, &native).await;
    assert!(matches!(
        native.client().entry("a-valid").await,
        Err(Error::NotFound)
    ));
    drop((source, native));
    fs::remove_dir_all(root).expect("remove fixture");
}

async fn assert_invalid_exchange(source: &FileSystem<String>, native: &FileSystem<String>) {
    let (left, right) = MemoryFrames::pair();
    let sender = Box::pin(source.exchange_metadata(
        NATIVE.to_owned(),
        left,
        allow_all(),
        SyncRole::Initiator,
        SyncConfig::default(),
        None,
    ));
    let receiver = Box::pin(native.exchange_metadata(
        SOURCE.to_owned(),
        right,
        allow_all(),
        SyncRole::Responder,
        SyncConfig::default(),
        None,
    ));
    let (_, result) = timeout(Duration::from_secs(10), async {
        tokio::join!(sender, receiver)
    })
    .await
    .expect("exchange completes");
    assert!(
        matches!(&result.as_ref().map_err(SyncError::cause), Err(Error::SyncValidation(reason)) if reason.contains("z-invalid")),
        "{result:?}"
    );
}

#[tokio::test]
async fn malformed_delta_rolls_back_the_batch() {
    let root = env::temp_dir().join(format!("offs-invalid-delta-{}", Uuid::now_v7()));
    let source_root = root.join("source");
    let source = FileSystem::open(&source_root, SOURCE.to_owned())
        .await
        .expect("source");
    let native = FileSystem::open(root.join("native"), NATIVE.to_owned())
        .await
        .expect("native");
    source
        .set_residency("", Residency::Full)
        .await
        .expect("full");
    source
        .client()
        .write("a-valid", b"old")
        .await
        .expect("write");
    source
        .client()
        .write("z-invalid", b"old")
        .await
        .expect("write");
    let (left, right) = MemoryFrames::pair();
    tokio::try_join!(
        Box::pin(source.exchange_metadata(
            NATIVE.to_owned(),
            left,
            allow_all(),
            SyncRole::Initiator,
            SyncConfig::default(),
            None
        )),
        Box::pin(native.exchange_metadata(
            SOURCE.to_owned(),
            right,
            allow_all(),
            SyncRole::Responder,
            SyncConfig::default(),
            None
        )),
    )
    .expect("establish shared history");
    let previous = native
        .client()
        .revision("a-valid")
        .await
        .expect("initial valid revision");
    let invalid_previous = native
        .client()
        .revision("z-invalid")
        .await
        .expect("initial second revision");
    source
        .client()
        .write("a-valid", b"new")
        .await
        .expect("update");
    assert_ne!(
        source
            .client()
            .revision("a-valid")
            .await
            .expect("new revision"),
        previous
    );
    drop(source);
    edit_metadata(&source_root, "z-invalid", "z-invalid", |entry| {
        entry.remove("content_digest");
    })
    .await;
    let source = FileSystem::open(&source_root, SOURCE.to_owned())
        .await
        .expect("reopen");
    assert_invalid_exchange(&source, &native).await;
    assert_eq!(
        native
            .client()
            .revision("a-valid")
            .await
            .expect("valid revision"),
        previous
    );
    assert_eq!(
        native
            .client()
            .revision("z-invalid")
            .await
            .expect("second revision"),
        invalid_previous
    );
    drop((source, native));
    fs::remove_dir_all(root).expect("remove fixture");
}

#[tokio::test]
async fn persisted_bad_metadata_does_not_block_unrelated_paths() {
    let root = env::temp_dir().join(format!("offs-persisted-invalid-{}", Uuid::now_v7()));
    let source = FileSystem::open(&root, SOURCE.to_owned())
        .await
        .expect("source");
    source
        .set_residency("", Residency::Full)
        .await
        .expect("full");
    source
        .client()
        .write("good/file", b"retained")
        .await
        .expect("write");
    drop(source);
    corrupt_metadata(&root, "z-invalid").await;
    let source = FileSystem::open(&root, SOURCE.to_owned())
        .await
        .expect("reopen");
    assert!(
        matches!(source.client().entry("z-invalid").await, Err(Error::Metadata(reason)) if reason.contains("z-invalid"))
    );
    assert!(
        matches!(source.set_residency("z-invalid", Residency::Full).await,
        Err(Error::Metadata(reason)) if reason.contains("z-invalid"))
    );
    source
        .set_residency("", Residency::Full)
        .await
        .expect("reopen Full Replica");
    let entries = source.client().list("").await.expect("list root");
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.path.as_str())
            .collect::<Vec<_>>(),
        ["good"]
    );
    source
        .set_residency("good", Residency::Full)
        .await
        .expect("verify scope");
    source
        .client()
        .rename("good", "renamed")
        .await
        .expect("rename directory");
    assert_eq!(
        source.client().read("renamed/file").await.expect("read"),
        b"retained"
    );
    source
        .client()
        .revision("renamed/file")
        .await
        .expect("find revision");
    drop(source);
    fs::remove_dir_all(root).expect("remove fixture");
}

#[tokio::test]
#[allow(clippy::too_many_lines, reason = "one scenario")]
async fn conflicting_content_binding_cannot_alias_retained_bytes() {
    let root = env::temp_dir().join(format!("offs-conflicting-{}", Uuid::now_v7()));
    let source_root = root.join("source");
    let source = FileSystem::open(&source_root, SOURCE.to_owned())
        .await
        .expect("source");
    let target = FileSystem::open(root.join("target"), NATIVE.to_owned())
        .await
        .expect("target");
    for replica in [&source, &target] {
        replica
            .set_residency("", Residency::Full)
            .await
            .expect("Full");
    }
    source
        .client()
        .write("valid", b"retained")
        .await
        .expect("source writes");
    exchange_bounded(&source, &target, allow_all())
        .await
        .expect("establish history");
    let (left, right) = MemoryFrames::pair();
    tokio::try_join!(
        source.serve_file("valid", NATIVE.to_owned(), left, allow_all()),
        target.fetch_file("valid", SOURCE.to_owned(), right, allow_all()),
    )
    .expect("retain valid bytes");
    drop(source);
    edit_metadata(&source_root, "valid", "z-invalid", |entry| {
        entry.insert(
            "content_digest".to_owned(),
            serde_json::json!(vec![0_u8; 32]),
        );
    })
    .await;
    let source = FileSystem::open(&source_root, SOURCE.to_owned())
        .await
        .expect("reopen");
    assert_invalid_exchange(&source, &target).await;
    assert_eq!(
        target.client().read("valid").await.expect("retained bytes"),
        b"retained"
    );
    assert!(matches!(
        target.client().entry("z-invalid").await,
        Err(Error::NotFound)
    ));
    let current = target
        .client()
        .write("valid", b"replacement")
        .await
        .expect("advance revision");
    assert_invalid_exchange(&source, &target).await;
    assert_eq!(
        target
            .client()
            .entry("valid")
            .await
            .expect("current metadata"),
        current
    );
    assert!(matches!(
        target.client().entry("z-invalid").await,
        Err(Error::NotFound)
    ));
    let clean = FileSystem::open(root.join("clean"), NATIVE.to_owned())
        .await
        .expect("clean replica");
    assert_invalid_exchange(&source, &clean).await;
    assert!(matches!(
        clean.client().entry("valid").await,
        Err(Error::NotFound)
    ));
    let metadata_only = root.join("metadata-only");
    let replicas = FileSystem::open(&metadata_only, CLEAN.to_owned())
        .await
        .expect("metadata-only replica");
    let one_key = SyncConfig {
        max_inventory_entries: 1,
        max_snapshots_per_batch: 1,
        ..TEST_CONFIG
    };
    assert!(matches!(
        exchange_with_limit(&source, &replicas, allow_all(), one_key).await,
        Err(Error::SyncValidation(reason)) if reason.contains("Content Revision digest")
    ));
    replicas
        .client()
        .entry("valid")
        .await
        .expect("first batch committed");
    assert!(
        !replicas
            .client()
            .has_content("valid")
            .await
            .expect("metadata-only")
    );
    drop(replicas);
    let replicas = FileSystem::open_existing(&metadata_only, CLEAN.to_owned())
        .await
        .expect("reopen metadata-only replica");
    assert!(matches!(
        exchange_with_limit(&source, &replicas, allow_all(), one_key).await,
        Err(Error::SyncValidation(reason)) if reason.contains("Content Revision digest")
    ));
    assert!(matches!(
        replicas.client().entry("z-invalid").await,
        Err(Error::NotFound)
    ));
    drop(replicas);
    drop(clean);
    drop((source, target));
    fs::remove_dir_all(root).expect("remove fixture");
}

#[tokio::test]
#[allow(clippy::too_many_lines, reason = "one scenario")]
async fn retired_absent_path_stays_hidden_after_late_replica_delivery() {
    let root = env::temp_dir().join(format!("offs-retired-path-{}", Uuid::now_v7()));
    let target_root = root.join("target");
    let target = FileSystem::open(&target_root, CLEAN.to_owned())
        .await
        .expect("target");
    target
        .set_residency("", Residency::Full)
        .await
        .expect("full");
    assert!(matches!(
        target.client().delete(PATH).await,
        Err(Error::NotFound)
    ));
    target
        .client()
        .retire_file(PATH)
        .await
        .expect("retire absent path");
    drop(target);

    let target = FileSystem::open(&target_root, CLEAN.to_owned())
        .await
        .expect("reopen target");
    target
        .set_residency("", Residency::Full)
        .await
        .expect("full after reopen");
    let source = FileSystem::open(root.join("source"), SOURCE.to_owned())
        .await
        .expect("source");
    source
        .set_residency("", Residency::Full)
        .await
        .expect("full source");
    source
        .client()
        .write(PATH, b"late image")
        .await
        .expect("late write");
    source
        .client()
        .write("images/keep", b"keep")
        .await
        .expect("unrelated write");
    let mut stream = source
        .client()
        .stream(PATH, 4)
        .await
        .expect("open late image stream");
    assert_eq!(
        stream
            .next()
            .await
            .expect("first chunk")
            .expect("read chunk"),
        &b"late"[..]
    );
    for _ in 0..2 {
        exchange_bounded(&source, &target, allow_all())
            .await
            .expect("exchange retirement and late metadata");
    }
    assert!(matches!(stream.next().await, Some(Err(Error::NotFound))));
    assert!(matches!(
        target.client().retire_file("images").await,
        Err(Error::IsDirectory)
    ));
    for replica in [&source, &target] {
        assert!(matches!(
            replica.client().read(PATH).await,
            Err(Error::NotFound)
        ));
        let entries = replica.client().list("images").await.expect("list images");
        assert_eq!(
            entries.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(),
            ["images/keep"]
        );
        replica
            .client()
            .retire_file(PATH)
            .await
            .expect("retirement is idempotent");
        assert!(matches!(
            replica.client().write(PATH, b"reuse").await,
            Err(Error::PermissionDenied)
        ));
        assert!(matches!(
            replica.client().create_dir(PATH).await,
            Err(Error::PermissionDenied)
        ));
        assert!(matches!(
            replica.client().rename("images/keep", PATH).await,
            Err(Error::PermissionDenied)
        ));
    }
    assert_eq!(
        source
            .client()
            .read("images/keep")
            .await
            .expect("keep bytes"),
        b"keep"
    );
    source
        .client()
        .delete("images/keep")
        .await
        .expect("ordinary delete");
    source
        .client()
        .write("images/keep", b"recreated")
        .await
        .expect("ordinary reuse");
    source
        .client()
        .delete("images/keep")
        .await
        .expect("remove remaining live file");
    source
        .client()
        .delete("images")
        .await
        .expect("retired child does not block directory deletion");
    drop((source, target));
    fs::remove_dir_all(root).expect("remove fixture");
}

#[tokio::test]
async fn rejects_retirement_history_with_hidden_invalid_operations() {
    let root = env::temp_dir().join(format!("offs-invalid-retirement-{}", Uuid::now_v7()));
    let source_root = root.join("source");
    let source = FileSystem::open(&source_root, SOURCE.to_owned())
        .await
        .expect("source");
    let delta = FileSystem::open(root.join("delta"), CLEAN.to_owned())
        .await
        .expect("delta target");
    let snapshot = FileSystem::open(root.join("snapshot"), CLEAN.to_owned())
        .await
        .expect("snapshot target");
    source
        .set_residency("", Residency::Full)
        .await
        .expect("full");
    source
        .client()
        .retire_file(PATH)
        .await
        .expect("valid marker");
    let config = SyncConfig {
        max_frame_bytes: 64,
        ..TEST_CONFIG
    };
    exchange_with_limit(&source, &delta, allow_all(), config)
        .await
        .expect("initial marker");
    drop(source);

    let db = Database::open_with_table(source_root.join("metadata.redb"), "metadata")
        .expect("fixture database");
    let client = db.client();
    let key = format!("/retired/{PATH}");
    client
        .set(&key, Value::Bool(false), Some(i64::MAX))
        .await
        .expect("invalid temporary value and expiry");
    client
        .set(&key, Value::Bool(true), None)
        .await
        .expect("restore reconciled value");
    drop((client, db));

    let source = FileSystem::open(&source_root, SOURCE.to_owned())
        .await
        .expect("reopen source");
    for target in [&delta, &snapshot] {
        let err = exchange_with_limit(&source, target, allow_all(), config)
            .await
            .expect_err("reject hidden invalid history");
        assert!(matches!(err, Error::InvalidSyncFrame(reason) if reason.contains("retirement")));
    }
    delta
        .set_residency("", Residency::Full)
        .await
        .expect("full delta target");
    assert!(matches!(
        delta.client().write(PATH, b"reuse").await,
        Err(Error::PermissionDenied)
    ));
    snapshot
        .set_residency("", Residency::Full)
        .await
        .expect("full snapshot target");
    snapshot
        .client()
        .write(PATH, b"marker did not commit")
        .await
        .expect("rejected snapshot leaves path available");
    drop((source, delta, snapshot));
    fs::remove_dir_all(root).expect("remove fixture");
}
#[tokio::test]
async fn concurrent_directory_delete_leaves_a_navigable_child() {
    let root = env::temp_dir().join(format!("offs-directory-conflict-{}", Uuid::now_v7()));
    let left = FileSystem::open(root.join("left"), SOURCE.to_owned())
        .await
        .expect("left Replica");
    let right = FileSystem::open(root.join("right"), CLEAN.to_owned())
        .await
        .expect("right Replica");
    for replica in [&left, &right] {
        replica
            .set_residency("", Residency::Full)
            .await
            .expect("full Replica");
    }

    left.client()
        .create_dir("logs")
        .await
        .expect("create shared directory");
    exchange_bounded(&left, &right, allow_all())
        .await
        .expect("first metadata exchange");
    left.client()
        .delete("logs")
        .await
        .expect("offline directory delete");
    right
        .client()
        .write("logs/day.txt", b"day")
        .await
        .expect("offline child create");
    exchange_bounded(&left, &right, allow_all())
        .await
        .expect("reconcile offline edits");

    let check = async {
        let root_entries = right.client().list("").await?;
        let parent = right.client().entry("logs").await?;
        let children = right.client().list("logs").await?;
        let bytes = right.client().read("logs/day.txt").await?;
        let left_paths = left
            .client()
            .list("logs")
            .await?
            .into_iter()
            .map(|entry| entry.path)
            .collect::<Vec<_>>();
        let right_paths = children
            .into_iter()
            .map(|entry| entry.path)
            .collect::<Vec<_>>();
        Ok::<_, Error>((root_entries, parent, bytes, left_paths, right_paths))
    }
    .await;
    drop((left, right));
    fs::remove_dir_all(root).expect("remove temporary Replicas");
    let (root_entries, parent, bytes, left_paths, right_paths) =
        check.expect("navigable, convergent hierarchy");
    assert!(root_entries.iter().any(|entry| entry.path == "logs"));
    assert_eq!(parent.meta.kind, file_system::FileKind::Directory);
    assert!(right_paths.iter().any(|path| path == "logs/day.txt"));
    assert_eq!(bytes, b"day");
    assert_eq!(left_paths, right_paths);
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "one scenario checks both write orders, byte transfers, and reopen"
)]
async fn concurrent_file_and_subtree_creations_keep_both_edits_navigable() {
    use std::collections::{BTreeMap, BTreeSet};

    async fn visible_files(replica: &FileSystem<String>) -> BTreeMap<String, Uuid> {
        let mut pending = vec![String::new()];
        let mut files = BTreeMap::new();
        while let Some(path) = pending.pop() {
            for entry in replica.client().list(&path).await.expect("list directory") {
                assert_eq!(
                    replica
                        .client()
                        .entry(&entry.path)
                        .await
                        .expect("listed entry exists")
                        .meta
                        .file_id,
                    entry.meta.file_id
                );
                match entry.meta.kind {
                    file_system::FileKind::Directory => pending.push(entry.path),
                    file_system::FileKind::File => {
                        assert!(files.insert(entry.path, entry.meta.file_id).is_none());
                    }
                }
            }
        }
        files
    }

    for file_first in [true, false] {
        let root = env::temp_dir().join(format!("offs-parent-conflict-{}", Uuid::now_v7()));
        let left = FileSystem::open(root.join("left"), SOURCE.to_owned())
            .await
            .expect("left Replica");
        let right = FileSystem::open(root.join("right"), CLEAN.to_owned())
            .await
            .expect("right Replica");
        for replica in [&left, &right] {
            replica
                .set_residency("", Residency::Full)
                .await
                .expect("full Replica");
        }
        let write_file = async {
            left.client()
                .write("docs", b"file")
                .await
                .expect("write parent file")
        };
        let write_child = async {
            right
                .client()
                .write("docs/readme.md", b"readme")
                .await
                .expect("write child")
        };
        let interval = Duration::from_millis(2);
        let (file, child) = if file_first {
            let file = write_file.await;
            sleep(interval).await;
            (file, write_child.await)
        } else {
            let child = write_child.await;
            sleep(interval).await;
            (write_file.await, child)
        };
        exchange_bounded(&left, &right, allow_all())
            .await
            .expect("reconcile offline edits");

        let (serve, fetch) = MemoryFrames::pair();
        tokio::try_join!(
            left.serve_file("docs/.offs-conflict", CLEAN.to_owned(), serve, allow_all()),
            right.fetch_file("docs/.offs-conflict", SOURCE.to_owned(), fetch, allow_all()),
        )
        .expect("fetch conflict file from the original provider");
        let (serve, fetch) = MemoryFrames::pair();
        tokio::try_join!(
            right.serve_file("docs/readme.md", SOURCE.to_owned(), serve, allow_all()),
            left.fetch_file("docs/readme.md", CLEAN.to_owned(), fetch, allow_all()),
        )
        .expect("fetch concurrent child from the original provider");
        drop((left, right));
        let left = FileSystem::open_existing(root.join("left"), SOURCE.to_owned())
            .await
            .expect("reopen left");
        let right = FileSystem::open_existing(root.join("right"), CLEAN.to_owned())
            .await
            .expect("reopen right");
        for replica in [&left, &right] {
            assert_eq!(
                replica
                    .client()
                    .read("docs/.offs-conflict")
                    .await
                    .expect("recovered parent file"),
                b"file"
            );
            assert_eq!(
                replica
                    .client()
                    .read("docs/readme.md")
                    .await
                    .expect("child remains available"),
                b"readme"
            );
        }
        let left_files = visible_files(&left).await;
        let right_files = visible_files(&right).await;
        drop((left, right));
        fs::remove_dir_all(root).expect("remove temporary Replicas");
        assert_eq!(left_files, right_files);
        let found = left_files.into_values().collect::<BTreeSet<_>>();
        assert_eq!(
            found,
            BTreeSet::from([file.meta.file_id, child.meta.file_id])
        );
    }
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "one scenario checks the same Replica before interruption, after reopen, and after retry"
)]
async fn interrupted_directory_rename_keeps_children_reachable_after_reopen() {
    let root = env::temp_dir().join(format!("offs-interrupted-rename-{}", Uuid::now_v7()));
    let target_root = root.join("right");
    let left = FileSystem::open(root.join("left"), SOURCE.to_owned())
        .await
        .expect("source Replica");
    let right = FileSystem::open(&target_root, CLEAN.to_owned())
        .await
        .expect("target Replica");
    for replica in [&left, &right] {
        replica
            .set_residency("", Residency::Full)
            .await
            .expect("Full");
    }
    let original = left
        .client()
        .write("a/file", b"preserved")
        .await
        .expect("write source child");
    left.client()
        .write("a/another", b"other")
        .await
        .expect("write second child");
    exchange_bounded(&left, &right, allow_all())
        .await
        .expect("initial metadata");
    let (serve, fetch) = MemoryFrames::pair();
    tokio::try_join!(
        left.serve_file("a/file", CLEAN.to_owned(), serve, allow_all()),
        right.fetch_file("a/file", SOURCE.to_owned(), fetch, allow_all()),
    )
    .expect("retain old content");

    left.client()
        .rename("a", "z")
        .await
        .expect("move directory while offline");
    let imports = Arc::new(AtomicUsize::new(0));
    let control = OperationControl::new(move |_, operation| {
        let allow = !matches!(operation, RemoteOperation::ImportSnapshots)
            || imports.fetch_add(1, Ordering::SeqCst) < 3;
        Box::pin(async move { allow })
    });
    let config = SyncConfig {
        max_inventory_entries: 1,
        max_snapshots_per_batch: 1,
        ..TEST_CONFIG
    };
    let interrupted = exchange_with_limit(&left, &right, control, config).await;
    drop(right);
    let right = FileSystem::open_existing(&target_root, CLEAN.to_owned())
        .await
        .expect("reopen after one admitted batch");

    let mut reachable = false;
    for entry in right.client().list("").await.expect("list recovered root") {
        if entry.meta.kind == file_system::FileKind::Directory {
            reachable |= right
                .client()
                .list(&entry.path)
                .await
                .expect("list recovered directory")
                .iter()
                .any(|child| child.meta.file_id == original.meta.file_id);
        }
    }
    assert_eq!(
        right
            .client()
            .read("a/file")
            .await
            .expect("old revision retained across partial move"),
        b"preserved"
    );
    exchange_with_limit(&left, &right, allow_all(), config)
        .await
        .expect("resume the rename");
    let restored = right
        .client()
        .entry("z/file")
        .await
        .expect("new child path");
    let left_revision = left
        .client()
        .revision("z/file")
        .await
        .expect("source revision");
    let (serve, fetch) = MemoryFrames::pair();
    tokio::try_join!(
        left.serve_file("z/file", CLEAN.to_owned(), serve, allow_all()),
        right.fetch_file("z/file", SOURCE.to_owned(), fetch, allow_all()),
    )
    .expect("fetch the new Content Revision");
    let bytes = right
        .client()
        .read("z/file")
        .await
        .expect("read restored bytes");
    let old = right.client().entry("a/file").await;
    // Restore the owner's Full rule without requiring all revisions to be present.
    drop(right);
    let right =
        FileSystem::open_existing_with_residency(&target_root, CLEAN.to_owned(), Residency::Full)
            .await
            .expect("reopen Full replica");
    assert!(
        !right
            .client()
            .has_content("z/another")
            .await
            .expect("metadata only")
    );
    let old_revision = right
        .client()
        .revision("z/another")
        .await
        .expect("old revision");
    right
        .client()
        .rename("z/another", "metadata-only")
        .await
        .expect("move without bytes");
    exchange_with_limit(&left, &right, allow_all(), config)
        .await
        .expect("reconcile metadata-only move");
    assert_eq!(
        left.client()
            .revision("metadata-only")
            .await
            .expect("provider's current revision"),
        old_revision
    );
    let (serve, fetch) = MemoryFrames::pair();
    tokio::try_join!(
        left.serve_file("metadata-only", CLEAN.to_owned(), serve, allow_all()),
        right.fetch_file("metadata-only", SOURCE.to_owned(), fetch, allow_all()),
    )
    .expect("fetch from original provider after a metadata-only move");
    assert_eq!(
        right
            .client()
            .read("metadata-only")
            .await
            .expect("read moved bytes"),
        b"other"
    );

    drop((left, right));
    fs::remove_dir_all(root).expect("remove temporary Replicas");
    assert!(matches!(interrupted, Err(Error::PermissionDenied)));
    assert!(
        reachable,
        "the partly moved file must stay reachable on reopen"
    );
    assert_eq!(restored.meta.file_id, original.meta.file_id);
    assert_eq!(restored.meta.revision, left_revision);
    assert_eq!(bytes, b"preserved");
    assert!(matches!(old, Err(Error::NotFound)));
}

thread_local! {
    static LOADS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Records KV document loads. The test runtime runs both peers on one thread.
struct LoadLog;

impl log::Log for LoadLog {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.target().starts_with("ofdb_kv_store")
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            LOADS.with_borrow_mut(|loads| loads.push(record.args().to_string()));
        }
    }

    fn flush(&self) {}
}

fn record_loads() {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        log::set_logger(&LoadLog).expect("install the load log");
        log::set_max_level(log::LevelFilter::Trace);
    });
}

fn take_loads() -> Vec<String> {
    LOADS.take()
}

/// Lists the root and `chosen`, and returns the KV documents that each listing loaded.
async fn listing_visits(source: &FileSystem<String>, root: &Path) -> (usize, usize) {
    // A listing that read content would fail while the content is away. Opening a
    // Replica checks that the content directory itself exists.
    let content = root.join("source").join(".data");
    let hidden = root.join("source-data");
    fs::rename(&content, &hidden).expect("hide content");
    fs::create_dir(&content).expect("empty content directory");
    take_loads();
    let top = source.client().list("").await.expect("list root");
    let top_visits = take_loads().len();
    let chosen = source
        .client()
        .list("chosen")
        .await
        .expect("list chosen directory");
    let chosen_visits = take_loads().len();
    fs::remove_dir(&content).expect("remove the empty content directory");
    fs::rename(&hidden, &content).expect("restore content");
    let paths = |entries: &[file_system::Entry<String>]| {
        entries
            .iter()
            .map(|entry| entry.path.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(paths(&top), ["chosen", "elsewhere"]);
    assert_eq!(paths(&chosen), ["chosen/item"]);
    (top_visits, chosen_visits)
}

#[tokio::test]
async fn directory_listing_and_metadata_apply_stay_local_to_the_changed_paths() {
    let root = env::temp_dir().join(format!("offs-bounded-directory-{}", Uuid::now_v7()));
    let source = FileSystem::open(root.join("source"), SOURCE.to_owned())
        .await
        .expect("source");
    let target = FileSystem::open(root.join("target"), CLEAN.to_owned())
        .await
        .expect("target");
    for replica in [&source, &target] {
        replica
            .set_residency("", Residency::Full)
            .await
            .expect("Full");
    }
    source
        .client()
        .write("chosen/item", &vec![5; 256 * 1024])
        .await
        .expect("chosen file");
    record_loads();
    let mut visits = Vec::new();
    let mut seeded = 0;
    for unrelated in [10, 100] {
        for index in seeded..unrelated {
            source
                .client()
                .write(&format!("elsewhere/file-{index}"), b"unrelated")
                .await
                .expect("unrelated file");
        }
        seeded = unrelated;
        visits.push(listing_visits(&source, &root).await);
    }
    assert_eq!(
        visits[0], visits[1],
        "metadata visits must not grow with unrelated files"
    );
    assert!(visits[0].0 > 0, "the load log records listings");

    exchange_bounded(&source, &target, allow_all())
        .await
        .expect("initial metadata");
    let mut source_changes = source.content_changes().await.expect("source checkpoint");
    let mut target_changes = target.content_changes().await.expect("target checkpoint");
    metadata_manifest_count(&source, &target, &mut source_changes, &mut target_changes).await;
    // Moving without local content keeps the revision that the original provider verified.
    target
        .client()
        .rename("chosen/item", "chosen/moved")
        .await
        .expect("metadata-only move");
    let (outgoing, incoming) = MemoryFrames::pair();
    let out_log = Arc::clone(&outgoing.sent);
    let in_log = Arc::clone(&incoming.sent);
    tokio::try_join!(
        Box::pin(source.exchange_metadata(
            CLEAN.to_owned(),
            outgoing,
            allow_all(),
            SyncRole::Initiator,
            TEST_CONFIG,
            Some(&mut source_changes)
        )),
        Box::pin(target.exchange_metadata(
            SOURCE.to_owned(),
            incoming,
            allow_all(),
            SyncRole::Responder,
            TEST_CONFIG,
            Some(&mut target_changes)
        )),
    )
    .expect("move metadata");
    let wire_bytes = out_log.lock().await.iter().map(Vec::len).sum::<usize>()
        + in_log.lock().await.iter().map(Vec::len).sum::<usize>();
    assert!(wire_bytes < 16 * 1024, "{wire_bytes} metadata wire bytes");
    assert_eq!(
        source
            .client()
            .read("chosen/moved")
            .await
            .expect("provider still has original bytes"),
        vec![5; 256 * 1024]
    );
    drop((source, target));
    fs::remove_dir_all(root).expect("remove temporary Replicas");
}

#[tokio::test]
async fn retirement_of_an_absent_path_hides_a_concurrent_subtree() {
    let root = env::temp_dir().join(format!("offs-retired-subtree-{}", Uuid::now_v7()));
    let left = FileSystem::open(root.join("left"), SOURCE.to_owned())
        .await
        .expect("left");
    let right = FileSystem::open(root.join("right"), CLEAN.to_owned())
        .await
        .expect("right");
    for replica in [&left, &right] {
        replica
            .set_residency("", Residency::Full)
            .await
            .expect("Full");
    }
    left.client()
        .retire_file("blocked")
        .await
        .expect("retire the absent path");
    right
        .client()
        .write("blocked/nested/file", b"offline child")
        .await
        .expect("create offline descendant");
    exchange_bounded(&left, &right, allow_all())
        .await
        .expect("reconcile");
    drop((left, right));
    for (replica, peer) in [("left", SOURCE), ("right", CLEAN)] {
        let fs = FileSystem::open_existing(root.join(replica), peer.to_owned())
            .await
            .expect("reopen after retirement");
        assert_eq!(fs.client().list("").await.expect("list root").len(), 0);
        assert!(matches!(
            fs.client().entry("blocked").await,
            Err(Error::NotFound)
        ));
        assert!(matches!(
            fs.client().read("blocked/nested/file").await,
            Err(Error::NotFound)
        ));
    }
    fs::remove_dir_all(root).expect("remove temporary Replicas");
}

#[tokio::test]
async fn established_checkpoints_load_only_edited_documents() {
    record_loads();
    let mut counts = Vec::new();
    for unrelated in [10, 100] {
        let root = env::temp_dir().join(format!("offs-loads-{}", Uuid::now_v7()));
        let left = FileSystem::open(root.join("left"), SOURCE.to_owned())
            .await
            .expect("left opens");
        let right = FileSystem::open(root.join("right"), NATIVE.to_owned())
            .await
            .expect("right opens");
        for replica in [&left, &right] {
            replica
                .set_residency("", Residency::Full)
                .await
                .expect("Full Replica");
        }
        for index in 0..unrelated {
            left.client()
                .create_dir(&format!("unrelated-{index:03}"))
                .await
                .expect("unrelated entry");
        }
        let mut left_changes = left.content_changes().await.expect("left checkpoint");
        let mut right_changes = right.content_changes().await.expect("right checkpoint");
        macro_rules! round {
            () => {
                metadata_manifest_count(&left, &right, &mut left_changes, &mut right_changes).await
            };
        }
        assert_eq!(round!(), unrelated);
        round!();
        take_loads();

        assert_eq!(round!(), 0);
        assert_eq!(take_loads(), Vec::<String>::new(), "idle round");

        let mut edits = Vec::new();
        for (writer, path) in [(&left, "from-initiator"), (&right, "from-responder")] {
            writer.client().create_dir(path).await.expect("one edit");
            take_loads();
            assert!(round!() <= 1, "only the edited key is described");
            let loads = take_loads();
            assert!(
                !loads.is_empty() && loads.iter().all(|load| load.contains(path)),
                "{loads:?}"
            );
            edits.push(loads.len());
            round!();
            take_loads();
        }
        counts.push(edits);
        drop((left, right));
        fs::remove_dir_all(root).expect("remove test replicas");
    }
    assert_eq!(
        counts[0], counts[1],
        "loads must not grow with unrelated keys"
    );
}

#[tokio::test]
async fn close_stops_metadata_wait_without_cancelling_other_sessions() {
    let root = env::temp_dir().join(format!("offs-ordered-{}", Uuid::now_v7()));
    let source = FileSystem::open(&root, SOURCE.to_owned())
        .await
        .expect("open");
    let (left, right) = MemoryFrames::pair();
    let control = allow_all();
    let (result, ()) = timeout(Duration::from_secs(5), async {
        tokio::join!(
            Box::pin(source.exchange_metadata(
                CLEAN.to_owned(),
                left,
                control.clone(),
                SyncRole::Initiator,
                TEST_CONFIG,
                None
            )),
            async {
                right
                    .incoming
                    .lock()
                    .await
                    .recv()
                    .await
                    .expect("first frame");
                source.close();
            }
        )
    })
    .await
    .expect("close stops the frame wait");
    assert!(matches!(
        result.as_ref().map_err(SyncError::cause),
        Err(Error::Cancelled)
    ));
    assert!(!control.is_cancelled());
    fs::remove_dir_all(root).expect("cleanup");
}
