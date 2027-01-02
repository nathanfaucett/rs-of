mod common;

use common::{MemoryNetwork, allow_all, exchange_metadata};
use std::{env, fmt::Debug, fs, io::ErrorKind, path::PathBuf};

use serde::de::DeserializeOwned;
use tokio::task::yield_now;

use bytes::Bytes;
use file_system::{
    Error, FileHandle, FileKind, FileSessionService, FileSystem, OpenRequest, Residency, SyncError,
};
use redb::ReadableDatabase;

use uuid::Uuid;

fn root() -> PathBuf {
    env::temp_dir().join(format!("file-system-{}", Uuid::now_v7()))
}

async fn full<PeerId>(file_system: &FileSystem<PeerId>)
where
    PeerId: Clone + Debug + Ord + serde::Serialize + DeserializeOwned + Send + Sync + 'static,
{
    file_system
        .set_residency("", Residency::Full)
        .await
        .unwrap();
}

#[tokio::test]
async fn residency_defaults_to_passthrough_and_uses_longest_prefix() {
    let root = root();
    let file_system = FileSystem::open(&root, 7_u8).await.unwrap();

    assert_eq!(
        file_system.residency("notes/today.txt").unwrap(),
        Residency::Passthrough
    );
    assert!(matches!(
        file_system.client().write("blocked.txt", b"content").await,
        Err(Error::PassthroughWrite)
    ));
    assert!(matches!(
        file_system.client().entry("blocked.txt").await,
        Err(Error::NotFound)
    ));

    file_system
        .set_residency("", Residency::Full)
        .await
        .unwrap();
    file_system
        .set_residency("notes", Residency::Passthrough)
        .await
        .unwrap();
    file_system
        .set_residency("notes/today.txt", Residency::Full)
        .await
        .unwrap();
    assert_eq!(file_system.residency("other.txt").unwrap(), Residency::Full);
    assert_eq!(
        file_system.residency("notes/other.txt").unwrap(),
        Residency::Passthrough
    );
    assert_eq!(
        file_system.residency("notes/today.txt").unwrap(),
        Residency::Full
    );

    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn passthrough_evicts_content_and_full_requires_materialization() {
    let root = root();
    let file_system = FileSystem::open(&root, 7_u8).await.unwrap();
    full(&file_system).await;
    let entry = file_system
        .client()
        .write("notes.txt", b"content")
        .await
        .unwrap();

    file_system
        .set_residency("notes.txt", Residency::Passthrough)
        .await
        .unwrap();
    assert!(matches!(
        file_system.client().read("notes.txt").await,
        Err(Error::ContentUnavailable)
    ));
    assert!(matches!(
        file_system
            .set_residency("notes.txt", Residency::Full)
            .await,
        Err(Error::ContentUnavailable)
    ));
    assert_eq!(
        file_system
            .client()
            .entry("notes.txt")
            .await
            .unwrap()
            .meta
            .file_id,
        entry.meta.file_id
    );

    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn passthrough_fetch_reports_no_peers() {
    let root = root();
    let file_system = FileSystem::open(&root, 7_u8).await.unwrap();
    full(&file_system).await;
    file_system
        .client()
        .write("notes.txt", b"content")
        .await
        .unwrap();
    file_system
        .set_residency("notes.txt", Residency::Passthrough)
        .await
        .unwrap();
    let sync = file_system.file_sessions(MemoryNetwork::new(1).transport(7), allow_all());

    assert!(matches!(
        sync.fetch("notes.txt")
            .await
            .as_ref()
            .map_err(SyncError::cause),
        Err(Error::NoPeers)
    ));
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn passthrough_fetch_materializes_before_full_residency() {
    let left_root = root();
    let right_root = root();
    let network = MemoryNetwork::new(16);
    let left = FileSystem::open(&left_root, 1_u8).await.unwrap();
    let right = FileSystem::open(&right_root, 2_u8).await.unwrap();
    full(&left).await;
    left.client().write("notes.txt", b"content").await.unwrap();
    let left_transport = network.transport(1);
    let right_transport = network.transport(2);
    let right_sender = right_transport.clone();
    let mut left_sync = left.file_sessions(left_transport, allow_all());
    let _right_sync = right.file_sessions(right_transport, allow_all());

    exchange_metadata(&left, 1, &right, 2).await;
    assert!(matches!(
        right.set_residency("notes.txt", Residency::Full).await,
        Err(Error::ContentUnavailable)
    ));

    let mut handle = right_sender
        .open(
            1,
            OpenRequest {
                path: "notes.txt".to_owned(),
                revision: None,
            },
        )
        .await
        .unwrap();
    left_sync.pump().await.unwrap();
    let pending = handle.read(0, 1024);
    left_sync.pump().await.unwrap();
    let content = pending.await.unwrap();
    assert_eq!(content, b"content".as_slice());
    assert!(matches!(
        right.set_residency("notes.txt", Residency::Full).await,
        Err(Error::ContentUnavailable)
    ));

    fs::remove_dir_all(left_root).unwrap();
    fs::remove_dir_all(right_root).unwrap();
}

#[tokio::test]
async fn metadata_sync_converges_tombstones_and_late_joiners() {
    let left_root = root();
    let right_root = root();
    let late_root = root();
    let left = FileSystem::open(&left_root, 1_u8).await.unwrap();
    let right = FileSystem::open(&right_root, 2_u8).await.unwrap();
    full(&left).await;
    full(&right).await;

    left.client().write("conflict.txt", b"left").await.unwrap();
    right
        .client()
        .write("conflict.txt", b"right")
        .await
        .unwrap();
    exchange_metadata(&left, 1, &right, 2).await;

    let left_entry = left.client().entry("conflict.txt").await.unwrap();
    let right_entry = right.client().entry("conflict.txt").await.unwrap();
    assert_eq!(left_entry.meta, right_entry.meta);

    left.client().delete("conflict.txt").await.unwrap();
    exchange_metadata(&left, 1, &right, 2).await;
    assert!(matches!(
        right.client().entry("conflict.txt").await,
        Err(file_system::Error::NotFound)
    ));

    let late = FileSystem::open(&late_root, 3_u8).await.unwrap();
    exchange_metadata(&right, 2, &late, 3).await;
    assert!(matches!(
        late.client().entry("conflict.txt").await,
        Err(file_system::Error::NotFound)
    ));

    fs::remove_dir_all(left_root).unwrap();
    fs::remove_dir_all(right_root).unwrap();
    fs::remove_dir_all(late_root).unwrap();
}

#[tokio::test]
async fn syncs_content_and_rejects_stale_responses() {
    let left_root = root();
    let right_root = root();
    let network = MemoryNetwork::new(16);
    let left = FileSystem::open(&left_root, 1_u8).await.unwrap();
    let right = FileSystem::open(&right_root, 2_u8).await.unwrap();
    let left_transport = network.transport(1);
    let right_transport = network.transport(2);
    let right_sender = right_transport.clone();

    full(&left).await;
    full(&right).await;
    let created = left.client().create_file("file.txt").await.unwrap();
    left.client()
        .write_at(
            "file.txt",
            created.meta.revision,
            0,
            Bytes::from_static(b"old"),
        )
        .await
        .unwrap();
    let stale_revision = left.client().revision("file.txt").await.unwrap();
    let mut left_sync = left.file_sessions(left_transport, allow_all());
    let right_sync = right.file_sessions(right_transport, allow_all());
    exchange_metadata(&left, 1, &right, 2).await;
    let mut handle = right_sender
        .open(
            1,
            OpenRequest {
                path: "file.txt".to_owned(),
                revision: Some(stale_revision),
            },
        )
        .await
        .unwrap();
    left_sync.pump().await.unwrap();
    let pending = handle.read(0, 1024);
    left_sync.pump().await.unwrap();
    let content = pending.await.unwrap();
    assert_eq!(content, b"old".as_slice());

    left.client().write("file.txt", b"new").await.unwrap();
    exchange_metadata(&left, 1, &right, 2).await;
    let stale = right_sender
        .open(
            1,
            OpenRequest {
                path: "file.txt".to_owned(),
                revision: Some(stale_revision),
            },
        )
        .await;
    let mut stale = stale.unwrap();
    left_sync.pump().await.unwrap();
    let mut write = Box::pin(stale.write(0, Bytes::from_static(b"x")));
    tokio::select! {
        result = &mut write => assert!(result.is_err()),
        () = yield_now() => { left_sync.pump().await.unwrap(); write.await.unwrap_err(); }
    }
    assert_eq!(
        right.client().entry("file.txt").await.unwrap().meta,
        left.client().entry("file.txt").await.unwrap().meta
    );

    let current = left.client().revision("file.txt").await.unwrap();
    let truncated = left
        .client()
        .truncate("file.txt", current, 1)
        .await
        .unwrap();
    exchange_metadata(&left, 1, &right, 2).await;
    assert_eq!(
        right.client().revision("file.txt").await.unwrap(),
        truncated
    );
    let fetch = right_sync.fetch("file.txt");
    tokio::pin!(fetch);
    loop {
        tokio::select! {
            biased;
            result = &mut fetch => {
                result.unwrap();
                break;
            }
            () = yield_now() => left_sync.pump().await.unwrap(),
        }
    }
    assert_eq!(right.client().read("file.txt").await.unwrap(), b"n");
    assert_eq!(
        right.client().local_content_len("file.txt").await.unwrap(),
        1
    );
    fs::remove_dir_all(left_root).unwrap();
    fs::remove_dir_all(right_root).unwrap();
}

#[tokio::test]
async fn full_peer_serves_content_to_passthrough_peer() {
    let left_root = root();
    let right_root = root();
    let network = MemoryNetwork::new(16);
    let left = FileSystem::open(&left_root, 1_u8).await.unwrap();
    let right = FileSystem::open(&right_root, 2_u8).await.unwrap();
    full(&left).await;
    full(&right).await;
    left.client().write("file.txt", b"content").await.unwrap();

    let left_transport = network.transport(1);
    let right_transport = network.transport(2);
    let mut left_sync = left.file_sessions(left_transport, allow_all());
    let _right_sync = right.file_sessions(right_transport.clone(), allow_all());
    exchange_metadata(&left, 1, &right, 2).await;
    right
        .set_residency("", Residency::Passthrough)
        .await
        .unwrap();
    assert!(matches!(
        right.client().read("file.txt").await,
        Err(Error::ContentUnavailable)
    ));

    let mut handle = right_transport
        .open(
            1,
            OpenRequest {
                path: "file.txt".to_owned(),
                revision: None,
            },
        )
        .await
        .unwrap();
    left_sync.pump().await.unwrap();
    let pending = handle.read(0, 1024);
    left_sync.pump().await.unwrap();
    let content = pending.await.unwrap();
    assert_eq!(content, b"content".as_slice());
    assert!(matches!(
        right.client().read("file.txt").await,
        Err(Error::ContentUnavailable)
    ));

    fs::remove_dir_all(left_root).unwrap();
    fs::remove_dir_all(right_root).unwrap();
}

#[tokio::test]
async fn cancelled_remote_read_can_be_retried() {
    let left_root = root();
    let right_root = root();
    let network = MemoryNetwork::new(16);
    let left = FileSystem::open(&left_root, 1_u8).await.unwrap();
    let right = FileSystem::open(&right_root, 2_u8).await.unwrap();
    full(&left).await;
    full(&right).await;
    left.client().write("file.txt", b"content").await.unwrap();

    let left_transport = network.transport(1);
    let right_transport = network.transport(2);
    let mut left_sync = left.file_sessions(left_transport, allow_all());
    let _right_sync = right.file_sessions(right_transport.clone(), allow_all());
    exchange_metadata(&left, 1, &right, 2).await;
    right
        .set_residency("", Residency::Passthrough)
        .await
        .unwrap();

    let mut handle = right_transport
        .open(
            1,
            OpenRequest {
                path: "file.txt".to_owned(),
                revision: None,
            },
        )
        .await
        .unwrap();
    left_sync.pump().await.unwrap();

    let cancelled_read = handle.read(0, 1024);
    drop(cancelled_read);
    left_sync.pump().await.unwrap();

    let pending = handle.read(0, 1024);
    left_sync.pump().await.unwrap();
    assert_eq!(pending.await.unwrap(), b"content".as_slice());

    fs::remove_dir_all(left_root).unwrap();
    fs::remove_dir_all(right_root).unwrap();
}

#[tokio::test]
async fn reports_unavailable_requested_content() {
    let left_root = root();
    let right_root = root();
    let network = MemoryNetwork::new(16);
    let left = FileSystem::open(&left_root, 1_u8).await.unwrap();
    let right = FileSystem::open(&right_root, 2_u8).await.unwrap();
    let left_transport = network.transport(1);
    let right_transport = network.transport(2);
    let right_sender = right_transport.clone();
    let mut left_sync = left.file_sessions(left_transport, allow_all());
    let _right_sync = right.file_sessions(right_transport, allow_all());

    let missing = right_sender
        .open(
            1,
            OpenRequest {
                path: "missing.txt".to_owned(),
                revision: None,
            },
        )
        .await;
    let mut handle = missing.unwrap();
    left_sync.pump().await.unwrap();
    let mut read = Box::pin(handle.read(0, 1));
    tokio::select! {
        result = &mut read => assert!(result.is_err()),
        () = yield_now() => { left_sync.pump().await.unwrap(); read.await.unwrap_err(); }
    }
    fs::remove_dir_all(left_root).unwrap();
    fs::remove_dir_all(right_root).unwrap();
}

#[tokio::test]
async fn write_at_requires_current_revision_and_preserves_offset_semantics() {
    let root = root();
    let file_system = FileSystem::open(&root, 7_u8).await.unwrap();
    full(&file_system).await;
    file_system
        .client()
        .write("file.txt", b"hello")
        .await
        .unwrap();
    let revision = file_system.client().revision("file.txt").await.unwrap();

    let written = file_system
        .client()
        .write_at("file.txt", revision, 1, Bytes::from_static(b"i"))
        .await
        .unwrap();
    assert_eq!(
        file_system.client().revision("file.txt").await.unwrap(),
        written
    );
    assert_eq!(
        file_system.client().read("file.txt").await.unwrap(),
        b"hillo"
    );

    let stale = file_system
        .client()
        .write_at("file.txt", revision, 0, Bytes::from_static(b"x"))
        .await;
    assert!(matches!(stale, Err(Error::StaleRevision)));
    assert_eq!(
        file_system.client().read("file.txt").await.unwrap(),
        b"hillo"
    );

    let current = file_system.client().revision("file.txt").await.unwrap();
    let error = file_system
        .client()
        .write_at(
            "file.txt",
            current,
            u64::MAX,
            Bytes::from_static(b"overflow"),
        )
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        Error::Io(ref error) if error.kind() == ErrorKind::InvalidInput
    ));
    assert_eq!(
        file_system.client().revision("file.txt").await.unwrap(),
        current
    );
    assert_eq!(
        file_system.client().read("file.txt").await.unwrap(),
        b"hillo"
    );
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
#[allow(clippy::too_many_lines, reason = "one scenario")]
async fn truncate_requires_current_revision_and_changes_length() {
    let root = root();
    let file_system = FileSystem::open(&root, 7_u8).await.unwrap();
    full(&file_system).await;
    let created = file_system
        .client()
        .write("file.txt", b"hello world")
        .await
        .unwrap();
    let denied = file_system
        .client()
        .write("denied.txt", b"keep")
        .await
        .unwrap();
    file_system
        .set_residency("denied.txt", Residency::Passthrough)
        .await
        .unwrap();
    assert!(matches!(
        file_system
            .client()
            .truncate("denied.txt", denied.meta.revision, 0)
            .await,
        Err(Error::PassthroughWrite)
    ));
    assert_eq!(
        file_system.client().revision("denied.txt").await.unwrap(),
        denied.meta.revision
    );

    let shrunk = file_system
        .client()
        .truncate("file.txt", created.meta.revision, 5)
        .await
        .unwrap();
    assert_ne!(shrunk, created.meta.revision);
    assert_eq!(
        file_system.client().read("file.txt").await.unwrap(),
        b"hello"
    );
    assert_eq!(
        file_system
            .client()
            .local_content_len("file.txt")
            .await
            .unwrap(),
        5
    );
    assert_eq!(
        file_system
            .client()
            .entry("file.txt")
            .await
            .unwrap()
            .meta
            .file_id,
        created.meta.file_id
    );

    assert!(matches!(
        file_system
            .client()
            .truncate("file.txt", created.meta.revision, 0)
            .await,
        Err(Error::StaleRevision)
    ));
    assert_eq!(
        file_system.client().read("file.txt").await.unwrap(),
        b"hello"
    );

    let extended = file_system
        .client()
        .truncate("file.txt", shrunk, 9)
        .await
        .unwrap();
    assert_eq!(
        file_system.client().read("file.txt").await.unwrap(),
        b"hello\0\0\0\0"
    );
    let emptied = file_system
        .client()
        .truncate("file.txt", extended, 0)
        .await
        .unwrap();
    assert_eq!(file_system.client().read("file.txt").await.unwrap(), b"");
    file_system
        .client()
        .truncate("file.txt", emptied, 4)
        .await
        .unwrap();
    assert_eq!(
        file_system.client().read("file.txt").await.unwrap(),
        b"\0\0\0\0"
    );

    file_system.client().create_dir("dir").await.unwrap();
    let directory_revision = file_system.client().revision("dir").await.unwrap();
    assert!(matches!(
        file_system
            .client()
            .truncate("dir", directory_revision, 0)
            .await,
        Err(Error::IsDirectory)
    ));
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn create_file_is_atomic_and_preserves_existing_entries() {
    let root = root();
    let file_system = FileSystem::open(&root, 7_u8).await.unwrap();
    assert!(matches!(
        file_system.client().create_file("file.txt").await,
        Err(Error::PassthroughWrite)
    ));
    full(&file_system).await;

    let client = file_system.client();
    let (first, second) = tokio::join!(
        client.create_file("file.txt"),
        client.create_file("file.txt")
    );
    let ((Ok(created), Err(Error::AlreadyExists)) | (Err(Error::AlreadyExists), Ok(created))) =
        (first, second)
    else {
        panic!("exactly one create must succeed");
    };
    assert_eq!(created.meta.kind, FileKind::File);
    assert_eq!(created.meta.mode, 0o644);
    assert_eq!(file_system.client().read("file.txt").await.unwrap(), b"");

    let existing = file_system
        .client()
        .write("file.txt", b"keep")
        .await
        .unwrap();
    assert!(matches!(
        file_system.client().create_file("file.txt").await,
        Err(Error::AlreadyExists)
    ));
    assert_eq!(
        file_system.client().entry("file.txt").await.unwrap().meta,
        existing.meta
    );
    assert_eq!(
        file_system.client().read("file.txt").await.unwrap(),
        b"keep"
    );

    file_system.client().create_dir("dir").await.unwrap();
    assert!(matches!(
        file_system.client().create_file("dir").await,
        Err(Error::AlreadyExists)
    ));
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn local_content_len_reports_current_revision_bytes() {
    let root = root();
    let file_system = FileSystem::open(&root, 7_u8).await.unwrap();
    full(&file_system).await;
    file_system
        .client()
        .write("file.txt", b"hello")
        .await
        .unwrap();

    assert_eq!(
        file_system
            .client()
            .local_content_len("file.txt")
            .await
            .unwrap(),
        5
    );
    file_system
        .client()
        .write("file.txt", b"hello world")
        .await
        .unwrap();
    assert_eq!(
        file_system
            .client()
            .local_content_len("file.txt")
            .await
            .unwrap(),
        11
    );
    file_system.client().create_dir("dir").await.unwrap();
    assert!(matches!(
        file_system.client().local_content_len("dir").await,
        Err(Error::IsDirectory)
    ));
    file_system
        .set_residency("file.txt", Residency::Passthrough)
        .await
        .unwrap();
    assert!(matches!(
        file_system.client().local_content_len("file.txt").await,
        Err(Error::ContentUnavailable)
    ));

    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn local_file_handle_owns_a_filesystem_clone() {
    let root = root();
    let file_system = FileSystem::open(&root, 7_u8).await.unwrap();
    full(&file_system).await;
    file_system
        .client()
        .write("file.txt", b"hello")
        .await
        .unwrap();
    let mut handle = file_system
        .client()
        .open_handle(OpenRequest {
            path: "file.txt".to_owned(),
            revision: None,
        })
        .await
        .unwrap();

    drop(file_system);

    assert_eq!(handle.read(1, 3).await.unwrap(), Bytes::from_static(b"ell"));
    handle.close().await.unwrap();
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn local_file_handle_supports_offset_io_and_scans() {
    let root = root();
    let file_system = FileSystem::open(&root, 7_u8).await.unwrap();
    full(&file_system).await;
    file_system
        .client()
        .write("file.txt", b"hello")
        .await
        .unwrap();
    file_system
        .client()
        .write("other.txt", b"world")
        .await
        .unwrap();
    file_system.client().create_dir("dir").await.unwrap();
    file_system.client().write("dir/a.txt", b"a").await.unwrap();
    file_system.client().write("dir/b.txt", b"b").await.unwrap();

    let mut handle = file_system
        .client()
        .open_handle(OpenRequest {
            path: "file.txt".to_owned(),
            revision: None,
        })
        .await
        .unwrap();
    assert_eq!(handle.read(1, 3).await.unwrap(), Bytes::from_static(b"ell"));
    assert_eq!(handle.write(1, Bytes::from_static(b"i")).await.unwrap(), 1);
    assert_eq!(
        file_system.client().read("file.txt").await.unwrap(),
        b"hillo"
    );
    handle.close().await.unwrap();

    let mut directory = file_system
        .client()
        .open_handle(OpenRequest {
            path: "dir".to_owned(),
            revision: None,
        })
        .await
        .unwrap();
    let page = directory.scan(None, 1).await.unwrap();
    assert_eq!(page.entries.len(), 1);
    assert!(page.next.is_some());
    directory.close().await.unwrap();
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn local_file_handle_truncates_and_tracks_revision() {
    let root = root();
    let file_system = FileSystem::open(&root, 7_u8).await.unwrap();
    full(&file_system).await;
    let created = file_system
        .client()
        .write("file.txt", b"hello")
        .await
        .unwrap();
    let mut handle = file_system
        .client()
        .open_handle(OpenRequest {
            path: "file.txt".to_owned(),
            revision: Some(created.meta.revision),
        })
        .await
        .unwrap();

    let truncated = handle.truncate(3).await.unwrap();
    assert_ne!(truncated, created.meta.revision);
    assert_eq!(
        file_system.client().revision("file.txt").await.unwrap(),
        truncated
    );
    assert_eq!(file_system.client().read("file.txt").await.unwrap(), b"hel");
    assert_eq!(handle.write(3, Bytes::from_static(b"!")).await.unwrap(), 1);
    assert_eq!(
        file_system.client().read("file.txt").await.unwrap(),
        b"hel!"
    );
    handle.truncate(6).await.unwrap();
    assert_eq!(
        file_system.client().read("file.txt").await.unwrap(),
        b"hel!\0\0"
    );
    handle.close().await.unwrap();
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn scan_uses_valid_cursors_and_has_no_phantom_final_cursor() {
    let root = root();
    let file_system = FileSystem::open(&root, 7_u8).await.unwrap();
    full(&file_system).await;
    for name in ["a", "b", "c"] {
        file_system
            .client()
            .write(name, name.as_bytes())
            .await
            .unwrap();
    }

    let first = file_system.client().scan("", None, 2).await.unwrap();
    assert_eq!(first.entries.len(), 2);
    let second = file_system
        .client()
        .scan("", first.next.as_deref(), 2)
        .await
        .unwrap();
    assert_eq!(second.entries.len(), 1);
    assert_eq!(second.next, None);
    assert!(matches!(
        file_system.client().scan("", Some("missing"), 2).await,
        Err(Error::InvalidScanCursor)
    ));
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn supports_non_uuid_peer_ids() {
    let root = root();
    let file_system = FileSystem::open(&root, 7_u8).await.unwrap();

    full(&file_system).await;
    let entry = file_system
        .client()
        .write("file.txt", b"content")
        .await
        .unwrap();

    assert_eq!(entry.meta.providers.into_iter().collect::<Vec<_>>(), [7]);
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn preserves_file_identity_across_overwrite_append_and_rename() {
    let root = root();
    let file_system = FileSystem::open(&root, Uuid::now_v7()).await.unwrap();

    full(&file_system).await;
    let created = file_system
        .client()
        .write("notes/today.txt", b"hello")
        .await
        .unwrap();
    file_system
        .client()
        .append("notes/today.txt", b" world")
        .await
        .unwrap();
    let overwritten = file_system
        .client()
        .write("notes/today.txt", b"updated")
        .await
        .unwrap();
    file_system
        .client()
        .rename("notes/today.txt", "notes/tomorrow.txt")
        .await
        .unwrap();

    assert_eq!(created.meta.file_id, overwritten.meta.file_id);
    assert_eq!(
        file_system
            .client()
            .read("notes/tomorrow.txt")
            .await
            .unwrap(),
        b"updated"
    );
    assert_eq!(
        file_system
            .client()
            .entry("notes/today.txt")
            .await
            .unwrap_err()
            .to_string(),
        "path was not found"
    );
    assert_eq!(file_system.client().list("notes").await.unwrap().len(), 1);

    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn directory_semantics_and_boundaries() {
    let root = root();
    let file_system = FileSystem::open(&root, Uuid::now_v7()).await.unwrap();

    full(&file_system).await;
    file_system.client().write("a/b.txt", b"b").await.unwrap();
    file_system.client().create_dir("a/empty").await.unwrap();
    file_system.client().write("z.txt", b"z").await.unwrap();

    assert_eq!(
        file_system.client().entry("a").await.unwrap().meta.kind,
        FileKind::Directory
    );
    assert_eq!(
        file_system
            .client()
            .list("")
            .await
            .unwrap()
            .into_iter()
            .map(|entry| entry.path)
            .collect::<Vec<_>>(),
        ["a", "z.txt"]
    );
    assert_eq!(
        file_system
            .client()
            .list("a")
            .await
            .unwrap()
            .into_iter()
            .map(|entry| entry.path)
            .collect::<Vec<_>>(),
        ["a/b.txt", "a/empty"]
    );
    assert!(matches!(
        file_system.client().list("missing").await,
        Err(file_system::Error::NotFound)
    ));
    assert!(matches!(
        file_system.client().list("z.txt").await,
        Err(file_system::Error::NotDirectory)
    ));
    assert!(matches!(
        file_system.client().create_dir("z.txt/child").await,
        Err(file_system::Error::NotDirectory)
    ));
    assert!(matches!(
        file_system.client().write("a", b"x").await,
        Err(file_system::Error::IsDirectory)
    ));
    assert!(matches!(
        file_system.client().stream("z.txt", 0).await,
        Err(file_system::Error::InvalidChunkSize)
    ));
    for path in ["", "/a", "a//b", "a/./b", "a/../b", ".data/a"] {
        file_system.client().write(path, b"x").await.unwrap_err();
    }

    file_system.client().delete("z.txt").await.unwrap();
    assert_eq!(fs::read_dir(root.join(".data")).unwrap().count(), 2);
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn renames_directories_without_changing_identities() {
    let root = root();
    let file_system = FileSystem::open(&root, Uuid::now_v7()).await.unwrap();
    full(&file_system).await;
    let directory = file_system.client().create_dir("a").await.unwrap();
    let file = file_system
        .client()
        .write("a/file.txt", b"content")
        .await
        .unwrap();

    file_system.client().rename("a", "b").await.unwrap();

    assert_eq!(
        file_system.client().entry("b").await.unwrap().meta.file_id,
        directory.meta.file_id
    );
    assert_eq!(
        file_system
            .client()
            .entry("b/file.txt")
            .await
            .unwrap()
            .meta
            .file_id,
        file.meta.file_id
    );
    assert!(matches!(
        file_system.client().entry("a").await,
        Err(file_system::Error::NotFound)
    ));
    assert!(matches!(
        file_system.client().entry("a/file.txt").await,
        Err(file_system::Error::NotFound)
    ));
    assert!(matches!(
        file_system.client().rename("b", "b/file.txt/nested").await,
        Err(file_system::Error::InvalidPath)
    ));
    file_system.client().create_dir("taken").await.unwrap();
    assert!(matches!(
        file_system.client().rename("b", "taken").await,
        Err(file_system::Error::AlreadyExists)
    ));

    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn persists_metadata_content_and_directory_markers() {
    let root = root();
    let node_id = Uuid::now_v7();
    let file_id = {
        let file_system = FileSystem::open(&root, node_id).await.unwrap();
        full(&file_system).await;
        file_system.client().create_dir("empty").await.unwrap();
        file_system
            .client()
            .write("notes/today.txt", b"hello")
            .await
            .unwrap()
            .meta
            .file_id
    };
    let file_system = FileSystem::open(&root, node_id).await.unwrap();
    full(&file_system).await;

    assert_eq!(
        file_system.client().entry("empty").await.unwrap().meta.kind,
        FileKind::Directory
    );
    assert_eq!(
        file_system
            .client()
            .entry("notes/today.txt")
            .await
            .unwrap()
            .meta
            .file_id,
        file_id
    );
    assert_eq!(
        file_system.client().read("notes/today.txt").await.unwrap(),
        b"hello"
    );

    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn reconnect_exchange_recovers_missed_updates_and_deletes() {
    let left_root = root();
    let right_root = root();
    let left = FileSystem::open(&left_root, 1_u8).await.unwrap();
    let right = FileSystem::open(&right_root, 2_u8).await.unwrap();
    full(&left).await;
    full(&right).await;
    left.client().write("keep.txt", b"initial").await.unwrap();
    left.client().write("remove.txt", b"removed").await.unwrap();

    exchange_metadata(&left, 1, &right, 2).await;

    left.client().write("keep.txt", b"updated").await.unwrap();
    left.client().delete("remove.txt").await.unwrap();
    exchange_metadata(&left, 1, &right, 2).await;

    assert_eq!(
        right.client().entry("keep.txt").await.unwrap().meta,
        left.client().entry("keep.txt").await.unwrap().meta
    );
    assert!(matches!(
        right.client().entry("remove.txt").await,
        Err(Error::NotFound)
    ));
    fs::remove_dir_all(left_root).unwrap();
    fs::remove_dir_all(right_root).unwrap();
}

#[tokio::test]
async fn writes_produce_persistent_distinct_revisions() {
    let root = root();
    let file_system = FileSystem::open(&root, 1_u8).await.unwrap();
    full(&file_system).await;

    let first = file_system
        .client()
        .write("file.txt", b"one")
        .await
        .unwrap();
    let second = file_system
        .client()
        .write("file.txt", b"two")
        .await
        .unwrap();
    assert_ne!(first.meta.revision, second.meta.revision);
    drop(file_system);

    let reopened = FileSystem::open(&root, 1_u8).await.unwrap();
    assert_eq!(
        reopened.client().revision("file.txt").await.unwrap(),
        second.meta.revision
    );
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn rejects_unsupported_metadata_schema() {
    let root = root();
    fs::create_dir_all(&root).unwrap();
    let database = redb::Database::create(root.join("metadata.redb")).unwrap();
    let transaction = database.begin_write().unwrap();
    transaction
        .open_table(redb::TableDefinition::<&str, &[u8]>::new("metadata"))
        .unwrap();
    transaction.commit().unwrap();
    drop(database);

    let metadata_path = root.join("metadata.redb");

    let error = FileSystem::open(&root, 1_u8)
        .await
        .expect_err("unsupported metadata schema is rejected");
    assert!(
        error
            .to_string()
            .contains("unsupported metadata store schema")
    );
    let database = redb::Database::open(&metadata_path).unwrap();
    let transaction = database.begin_read().unwrap();
    transaction
        .open_table(redb::TableDefinition::<&str, &[u8]>::new("metadata"))
        .unwrap();
    transaction
        .open_table(redb::TableDefinition::<&str, &[u8]>::new("ofdb-kv"))
        .unwrap_err();
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn directory_deletion_requires_explicit_bottom_up_removal() {
    let source_root = root();
    let replica_root = root();
    let source = FileSystem::open(&source_root, 1_u8)
        .await
        .expect("open source");
    let replica = FileSystem::open(&replica_root, 2_u8)
        .await
        .expect("open replica");
    full(&source).await;
    source
        .client()
        .write("tree/branch/leaf", b"content")
        .await
        .expect("create tree");
    Box::pin(exchange_metadata(&source, 1, &replica, 2)).await;

    let paths = ["tree", "tree/branch", "tree/branch/leaf"];
    let mut entries = Vec::new();
    for path in paths {
        entries.push(
            source
                .client()
                .entry(path)
                .await
                .expect("entry before deletion"),
        );
    }
    assert!(matches!(
        source.client().delete("tree").await,
        Err(Error::DirectoryNotEmpty)
    ));
    for (path, entry) in paths.into_iter().zip(entries) {
        assert_eq!(
            source.client().entry(path).await.expect("unchanged entry"),
            entry
        );
    }
    assert_eq!(
        source
            .client()
            .read("tree/branch/leaf")
            .await
            .expect("unchanged bytes"),
        b"content".as_slice()
    );

    for path in paths.into_iter().rev() {
        source
            .client()
            .delete(path)
            .await
            .expect("delete file or empty directory");
    }
    Box::pin(exchange_metadata(&source, 1, &replica, 2)).await;
    for path in paths {
        assert!(matches!(
            replica.client().entry(path).await,
            Err(Error::NotFound)
        ));
    }
    fs::remove_dir_all(source_root).expect("remove source root");
    fs::remove_dir_all(replica_root).expect("remove replica root");
}

#[tokio::test]
async fn content_sync_selects_only_current_changed_files_and_can_recover() {
    let root = root();
    let fs = FileSystem::open(&root, 7_u8).await.unwrap();
    full(&fs).await;
    for index in 0..32 {
        fs.client()
            .write(&format!("photos/{index}"), b"original")
            .await
            .unwrap();
    }

    let mut changes = fs.content_changes().await.unwrap();
    let initial = fs.content_work(&mut changes, false).await.unwrap();
    assert_eq!(initial.files.len(), 32);
    assert!(initial.full);
    assert_eq!(initial.visited, 33);
    assert!(changes.acknowledge(&initial));
    let unchanged = fs.content_work(&mut changes, false).await.unwrap();
    assert_eq!(unchanged.files, []);
    assert!(!unchanged.full);
    assert_eq!(unchanged.visited, 0);

    let replacement = fs.client().write("photos/3", b"replacement").await.unwrap();
    let interrupted = fs.content_work(&mut changes, false).await.unwrap();
    assert_eq!(interrupted.files, vec![replacement]);
    assert!(!interrupted.full);
    assert_eq!(interrupted.visited, 1);
    fs.client()
        .rename("photos/3", "photos/moved")
        .await
        .unwrap();
    fs.client().delete("photos/4").await.unwrap();
    let retry = fs.content_work(&mut changes, false).await.unwrap();
    assert_eq!(
        retry.files,
        vec![fs.client().entry("photos/moved").await.unwrap()]
    );
    assert_eq!(
        fs.client().read("photos/moved").await.unwrap(),
        b"replacement"
    );
    assert!(changes.acknowledge(&retry));
    assert_eq!(
        fs.content_work(&mut changes, true)
            .await
            .unwrap()
            .files
            .len(),
        31
    );

    for index in 0..129 {
        fs.client()
            .create_dir(&format!("later/{index}"))
            .await
            .unwrap();
    }
    let mut lagged_files = Vec::new();
    let mut after = None;
    let mut lagged_full = false;
    loop {
        let page = fs
            .content_work_after(&mut changes, false, after.as_deref())
            .await
            .unwrap();
        lagged_full |= page.full;
        lagged_files.extend(page.files);
        after = page.next;
        if after.is_none() {
            break;
        }
    }
    assert!(lagged_full);
    assert_eq!(lagged_files.len(), 31);

    drop(fs);
    let fs = FileSystem::open(&root, 7_u8).await.unwrap();
    let mut changes = fs.content_changes().await.unwrap();
    let mut recovered_files = Vec::new();
    let mut after = None;
    let mut recovered_full = false;
    loop {
        let page = fs
            .content_work_after(&mut changes, false, after.as_deref())
            .await
            .unwrap();
        recovered_full |= page.full;
        recovered_files.extend(page.files);
        after = page.next;
        if after.is_none() {
            break;
        }
    }
    assert!(recovered_full);
    assert_eq!(recovered_files.len(), 31);
    assert_eq!(
        fs.client().read("photos/moved").await.unwrap(),
        b"replacement"
    );
    drop(fs);
    fs::remove_dir_all(root).unwrap();
}
