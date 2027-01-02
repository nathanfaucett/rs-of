mod common;

use common::{MemoryNetwork, MemoryTransportError, allow_all};
use std::{
    env, fs,
    future::pending,
    io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
    thread,
};

use file_system::{Error, FileHandle, FileSystemCatalog, OpenRequest, Residency, SyncError};
use futures_util::StreamExt;
use uuid::Uuid;

#[tokio::test]
async fn projected_eviction_revokes_retained_native_handles() {
    let root = env::temp_dir().join(format!("offs-retirement-{}", Uuid::now_v7()));
    let catalog = FileSystemCatalog::open(&root).expect("open catalog");
    let resource = catalog.create(None).await.expect("create resource");
    let filesystem = Arc::new(
        catalog
            .open_filesystem(resource.id, 1_u8)
            .await
            .expect("open filesystem"),
    );
    let cloned = Arc::clone(&filesystem);
    filesystem
        .set_residency("", Residency::Full)
        .await
        .expect("full");
    filesystem
        .client()
        .write("file", b"native content")
        .await
        .expect("write");
    let mut handle = cloned
        .client()
        .open_handle(OpenRequest {
            path: "file".into(),
            revision: None,
        })
        .await
        .expect("open handle");
    let mut stream = filesystem
        .client()
        .stream("file", 3)
        .await
        .expect("open stream");
    assert_eq!(
        stream.next().await.expect("chunk").expect("read").as_ref(),
        b"nat"
    );
    catalog
        .remove_managed_copy(resource.id)
        .await
        .expect("remove copy");
    assert!(matches!(
        cloned.client().read("file").await,
        Err(Error::PermissionDenied)
    ));
    assert!(matches!(
        handle.read(0, 6).await,
        Err(Error::PermissionDenied)
    ));
    assert!(matches!(
        stream.next().await,
        Some(Err(Error::PermissionDenied))
    ));
    assert!(matches!(
        catalog.open_filesystem(resource.id, 1_u8).await,
        Err(Error::PermissionDenied)
    ));
    drop(handle);
    drop(stream);
    drop(cloned);
    drop(filesystem);
    drop(catalog);
    fs::remove_dir_all(root).expect("cleanup");
}

#[tokio::test]
async fn passthrough_denies_delete_and_rename_including_descendants_and_destinations() {
    let root = env::temp_dir().join(format!("offs-retirement-policy-{}", Uuid::now_v7()));
    let filesystem = file_system::FileSystem::open(&root, 1_u8)
        .await
        .expect("open filesystem");
    filesystem
        .set_residency("", Residency::Full)
        .await
        .expect("full");
    filesystem
        .client()
        .write("dir/file", b"original")
        .await
        .expect("write");
    let before = filesystem.client().entry("dir/file").await.expect("entry");
    filesystem
        .set_residency("dir/file", Residency::Passthrough)
        .await
        .expect("passthrough child");
    assert!(matches!(
        filesystem.client().delete("dir/file").await,
        Err(Error::PassthroughWrite)
    ));
    assert!(matches!(
        filesystem.client().rename("dir", "moved").await,
        Err(Error::PassthroughWrite)
    ));
    assert_eq!(
        filesystem
            .client()
            .entry("dir/file")
            .await
            .expect("identity intact"),
        before
    );
    assert!(matches!(
        filesystem.client().entry("moved").await,
        Err(Error::NotFound)
    ));
    filesystem
        .set_residency("destination", Residency::Passthrough)
        .await
        .expect("passthrough destination");
    filesystem
        .client()
        .write("source", b"source")
        .await
        .expect("source");
    assert!(matches!(
        filesystem
            .client()
            .rename("source", "destination/file")
            .await,
        Err(Error::PassthroughWrite)
    ));
    filesystem
        .set_residency("moved/file", Residency::Passthrough)
        .await
        .expect("destination child");
    filesystem
        .set_residency("dir/file", Residency::Full)
        .await
        .expect_err("missing content cannot become full");
    filesystem
        .client()
        .write("other/file", b"other")
        .await
        .expect("other source");
    assert!(matches!(
        filesystem.client().rename("other", "moved").await,
        Err(Error::PassthroughWrite)
    ));
    filesystem
        .client()
        .delete("source")
        .await
        .expect("full delete allowed");
    filesystem
        .client()
        .rename("other", "allowed")
        .await
        .expect("full rename allowed");
    drop(filesystem);
    fs::remove_dir_all(root).expect("cleanup");
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "single restart and retry lifecycle fixture"
)]
async fn created_copy_cleanup_failure_retries_after_native_reopen_without_catalog_mutation() {
    if let Ok(root) = env::var("OFFS_REOPEN_ROOT") {
        let catalog = FileSystemCatalog::open(&root).expect("fresh process catalog reopen");
        let id = file_system::FileSystemId::parse(&env::var("OFFS_REOPEN_ID").expect("retired ID"))
            .expect("parse retired ID");
        let other =
            file_system::FileSystemId::parse(&env::var("OFFS_REOPEN_OTHER").expect("other ID"))
                .expect("parse other ID");
        assert!(matches!(
            catalog.open_filesystem(id, 1_u8).await,
            Err(Error::PermissionDenied)
        ));
        catalog
            .remove_managed_copy(id)
            .await
            .expect("fresh process retry");
        assert_eq!(
            catalog.snapshot().await.expect("durable identities").len(),
            3
        );
        assert_eq!(
            catalog
                .snapshot()
                .await
                .expect("durable tombstone")
                .iter()
                .filter(|entry| entry.deleted)
                .count(),
            1
        );
        let retained = catalog
            .open_filesystem(other, 1_u8)
            .await
            .expect("fresh native unrelated reopen");
        assert_eq!(
            retained
                .client()
                .read("file")
                .await
                .expect("fresh native content"),
            b"keep"
        );
        return;
    }
    let root = env::temp_dir().join(format!("offs-retirement-retry-{}", Uuid::now_v7()));
    let catalog = FileSystemCatalog::open(&root).expect("open catalog");
    let resource = catalog
        .create(Some("created".into()))
        .await
        .expect("resource");
    let unrelated = catalog
        .create(Some("unrelated".into()))
        .await
        .expect("unrelated");
    let tombstone = catalog.create(None).await.expect("tombstone");
    catalog
        .delete(tombstone.id)
        .await
        .expect("delete unrelated identity");
    let before = catalog.snapshot().await.expect("catalog snapshot");
    let filesystem = Arc::new(
        catalog
            .open_filesystem(resource.id, 1_u8)
            .await
            .expect("open created copy"),
    );
    let clone = Arc::clone(&filesystem);
    let other = catalog
        .open_filesystem(unrelated.id, 1_u8)
        .await
        .expect("open unrelated");
    filesystem
        .set_residency("", Residency::Full)
        .await
        .expect("full");
    other
        .set_residency("", Residency::Full)
        .await
        .expect("other full");
    filesystem
        .client()
        .write("file", b"target")
        .await
        .expect("target content");
    other
        .client()
        .write("file", b"keep")
        .await
        .expect("other content");
    let local_root = root
        .join("filesystems")
        .join(resource.id.as_uuid().to_string());
    fs::write(local_root.join(".data/orphan.tmp"), b"interrupted stage").expect("stage fixture");
    let saved = root.join("saved-copy");
    fs::rename(&local_root, &saved)
        .expect("preserve native copy for deterministic cleanup failure");
    fs::write(&local_root, b"not a directory").expect("cleanup obstruction");
    assert!(matches!(
        catalog.remove_managed_copy(resource.id).await,
        Err(Error::Io(_))
    ));
    assert!(matches!(
        clone.client().read("file").await,
        Err(Error::PermissionDenied)
    ));
    assert!(matches!(
        clone.client().write("new", b"blocked").await,
        Err(Error::PermissionDenied)
    ));
    assert!(matches!(clone.residency(""), Err(Error::PermissionDenied)));
    assert_eq!(catalog.snapshot().await.expect("unchanged catalog"), before);
    assert_eq!(
        other.client().read("file").await.expect("unrelated usable"),
        b"keep"
    );
    fs::remove_file(&local_root).expect("remove obstruction");
    fs::rename(&saved, &local_root).expect("restore native copy");
    // Native exclusivity proves the owner released its metadata handle despite retained filesystem Arcs.
    drop(
        redb::Database::open(local_root.join("metadata.redb"))
            .expect("native metadata handle released"),
    );
    drop(catalog);
    let reopened =
        FileSystemCatalog::open(&root).expect("reopen catalog with old filesystem handles alive");
    assert!(matches!(
        reopened.open_filesystem(resource.id, 1_u8).await,
        Err(Error::PermissionDenied)
    ));
    assert!(matches!(
        file_system::FileSystem::open(&local_root, 1_u8).await,
        Err(Error::PermissionDenied)
    ));
    reopened
        .remove_managed_copy(resource.id)
        .await
        .expect("retry cleanup");
    reopened
        .remove_managed_copy(resource.id)
        .await
        .expect("idempotent cleanup");
    assert!(!local_root.exists());
    assert_eq!(
        reopened
            .snapshot()
            .await
            .expect("identities and tombstones preserved"),
        before
    );
    assert_eq!(
        other
            .client()
            .read("file")
            .await
            .expect("other still usable"),
        b"keep"
    );
    drop(clone);
    drop(filesystem);
    drop(other);
    drop(reopened);
    let restarted = FileSystemCatalog::open(&root).expect("restart without retained handles");
    assert!(matches!(
        restarted.open_filesystem(resource.id, 1_u8).await,
        Err(Error::PermissionDenied)
    ));
    restarted
        .remove_managed_copy(resource.id)
        .await
        .expect("retry after full restart");
    let retained = restarted
        .open_filesystem(unrelated.id, 1_u8)
        .await
        .expect("reopen unrelated native store");
    assert_eq!(
        retained
            .client()
            .read("file")
            .await
            .expect("unrelated content durable"),
        b"keep"
    );
    assert_eq!(
        retained.residency("file").expect("process local policy"),
        Residency::Passthrough
    );
    assert!(matches!(
        retained.client().delete("file").await,
        Err(Error::PassthroughWrite)
    ));
    drop(retained);
    drop(restarted);
    let child = Command::new(env::current_exe().expect("test executable"))
        .args([
            "--exact",
            "created_copy_cleanup_failure_retries_after_native_reopen_without_catalog_mutation",
            "--nocapture",
        ])
        .env("OFFS_REOPEN_ROOT", &root)
        .env("OFFS_REOPEN_ID", resource.id.as_uuid().to_string())
        .env("OFFS_REOPEN_OTHER", unrelated.id.as_uuid().to_string())
        .output()
        .expect("fresh process restart probe");
    assert!(
        child.status.success(),
        "fresh process probe failed: {}{}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr)
    );
    fs::remove_dir_all(root).expect("cleanup");
}

#[tokio::test]
#[allow(clippy::too_many_lines, reason = "one scenario")]
async fn retirement_cancels_pending_sync_admission_and_invalidates_live_sessions() {
    use file_system::{FileOperation, FileSessionService, OperationControl, RemoteOperation};
    use std::{
        future::Future,
        task::{Context, Poll, Waker},
    };

    let root = env::temp_dir().join(format!("offs-retirement-sync-{}", Uuid::now_v7()));
    let catalog = FileSystemCatalog::open(&root).expect("catalog");
    let resource = catalog.create(None).await.expect("resource");
    let filesystem = catalog
        .open_filesystem(resource.id, 1_u8)
        .await
        .expect("native filesystem");
    filesystem
        .set_residency("", Residency::Full)
        .await
        .expect("full");
    filesystem
        .client()
        .write("file", b"original")
        .await
        .expect("write");
    let network = MemoryNetwork::new(32);
    let transport = network.transport(2);
    let control = OperationControl::new(|_, operation| {
        if matches!(
            operation,
            RemoteOperation::Session {
                operation: FileOperation::Write { .. },
                ..
            }
        ) {
            Box::pin(pending())
        } else {
            Box::pin(async { true })
        }
    });
    let mut server = filesystem.file_sessions(network.transport(1), control);
    let mut handle = transport
        .open(
            1,
            OpenRequest {
                path: "file".into(),
                revision: None,
            },
        )
        .await
        .expect("remote open");
    server.pump().await.expect("issue live session handle");
    let mut write = handle.write(0, bytes::Bytes::from_static(b"blocked"));
    assert!(
        write
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
    let mut pending = Box::pin(server.pump());
    assert!(matches!(
        pending
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop())),
        Poll::Pending
    ));
    catalog
        .remove_managed_copy(resource.id)
        .await
        .expect("retire while admission is pending");
    pending
        .await
        .expect("unadmitted request responds with denial");
    assert!(matches!(
        write.await,
        Err(MemoryTransportError::Service(
            file_system::FileServiceError::PermissionDenied
        ))
    ));
    assert!(matches!(
        server
            .fetch("file")
            .await
            .as_ref()
            .map_err(SyncError::cause),
        Err(Error::PermissionDenied)
    ));
    assert!(matches!(
        server
            .set_residency("file", Residency::Full)
            .await
            .as_ref()
            .map_err(SyncError::cause),
        Err(Error::PermissionDenied)
    ));
    let read = handle.read(0, 8);
    assert!(matches!(
        server.pump().await.as_ref().map_err(SyncError::cause),
        Err(Error::PermissionDenied)
    ));
    assert!(matches!(
        read.await,
        Err(MemoryTransportError::SessionClosed)
    ));
    drop(server);
    drop(filesystem);
    drop(catalog);
    fs::remove_dir_all(root).expect("cleanup");
}

#[tokio::test]
async fn retirement_wakes_idle_sync_run_and_preserves_target_tombstone() {
    use std::{
        future::Future,
        task::{Context, Waker},
    };

    let root = env::temp_dir().join(format!("offs-retirement-run-{}", Uuid::now_v7()));
    let catalog = FileSystemCatalog::open(&root).expect("catalog");
    let resource = catalog.create(None).await.expect("resource");
    let filesystem = catalog
        .open_filesystem(resource.id, 1_u8)
        .await
        .expect("native filesystem");
    let network = common::MemoryNetwork::new(32);
    let mut run = Box::pin(
        filesystem
            .file_sessions(network.transport(1), allow_all())
            .run(),
    );
    assert!(
        run.as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
    catalog.delete(resource.id).await.expect("caller tombstone");
    let before = catalog.snapshot().await.expect("tombstoned identity");
    catalog
        .remove_managed_copy(resource.id)
        .await
        .expect("retire tombstoned copy");
    assert!(matches!(
        run.await.as_ref().map_err(SyncError::cause),
        Err(Error::PermissionDenied)
    ));
    assert_eq!(
        catalog
            .snapshot()
            .await
            .expect("target tombstone preserved"),
        before
    );
    assert!(matches!(
        filesystem.client().entry("file").await,
        Err(Error::PermissionDenied)
    ));
    drop(filesystem);
    drop(catalog);
    fs::remove_dir_all(root).expect("cleanup");
}

#[tokio::test]
async fn retirement_cancels_unpublished_content_stage_without_touching_provider() {
    use std::{
        future::Future,
        task::{Context, Waker},
    };

    let root = env::temp_dir().join(format!("offs-retirement-stage-{}", Uuid::now_v7()));
    let catalog = FileSystemCatalog::open(&root).expect("catalog");
    let resource = catalog.create(None).await.expect("target resource");
    let target = catalog
        .open_filesystem(resource.id, 2_u8)
        .await
        .expect("native target");
    let source = file_system::FileSystem::open(root.join("provider"), 1_u8)
        .await
        .expect("native provider");
    source
        .set_residency("", Residency::Full)
        .await
        .expect("provider full");
    let entry = source
        .client()
        .write("file", b"provider content")
        .await
        .expect("provider content");
    let network = common::MemoryNetwork::new(32);
    let _server = source.file_sessions(network.transport(1), allow_all());
    let client = target.file_sessions(network.transport(2), allow_all());
    common::exchange_metadata(&source, 1, &target, 2).await;
    let mut fetch = Box::pin(client.fetch("file"));
    assert!(
        fetch
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
    let local_root = root
        .join("filesystems")
        .join(resource.id.as_uuid().to_string());
    assert!(
        fs::read_dir(
            local_root
                .join(".data")
                .join(entry.meta.file_id.to_string())
        )
        .expect("stage directory")
        .any(|entry| entry
            .expect("stage entry")
            .path()
            .extension()
            .is_some_and(|extension| extension == "tmp"))
    );
    let mut retirement = Box::pin(catalog.remove_managed_copy(resource.id));
    assert!(
        retirement
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
    assert!(matches!(
        fetch.await.as_ref().map_err(SyncError::cause),
        Err(Error::PermissionDenied)
    ));
    retirement.await.expect("stage unwinds and drain completes");
    assert!(!local_root.exists());
    assert_eq!(
        source
            .client()
            .read("file")
            .await
            .expect("provider unaffected"),
        b"provider content"
    );
    drop(client);
    drop(target);
    drop(source);
    drop(catalog);
    fs::remove_dir_all(root).expect("cleanup");
}

#[tokio::test]
async fn native_process_lease_blocks_cleanup_until_owner_releases() {
    use std::time::{Duration, Instant};

    fn wait_for(path: &Path) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !path.exists() {
            assert!(
                Instant::now() < deadline,
                "test-only process handshake watchdog: {}",
                path.display()
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
    if let Ok(root) = env::var("OFFS_LEASE_ROOT") {
        let root = PathBuf::from(root);
        let id = env::var("OFFS_LEASE_ID").expect("resource ID");
        let filesystem = file_system::FileSystem::open(root.join("filesystems").join(id), 1_u8)
            .await
            .expect("child native copy");
        filesystem
            .set_residency("", Residency::Full)
            .await
            .expect("child full");
        filesystem
            .client()
            .write("file", b"native process")
            .await
            .expect("child native content");
        fs::write(root.join("ready"), b"").expect("signal native ownership");
        wait_for(&root.join("release"));
        assert!(matches!(
            filesystem.client().read("file").await,
            Err(Error::PermissionDenied)
        ));
        assert!(matches!(
            filesystem.client().write("new", b"blocked").await,
            Err(Error::PermissionDenied)
        ));
        return;
    }
    let root = env::temp_dir().join(format!("offs-retirement-process-{}", Uuid::now_v7()));
    let catalog = FileSystemCatalog::open(&root).expect("catalog");
    let resource = catalog.create(None).await.expect("resource");
    let before = catalog.snapshot().await.expect("identity");
    let child = Command::new(env::current_exe().expect("test executable"))
        .args([
            "--exact",
            "native_process_lease_blocks_cleanup_until_owner_releases",
            "--nocapture",
        ])
        .env("OFFS_LEASE_ROOT", &root)
        .env("OFFS_LEASE_ID", resource.id.as_uuid().to_string())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("native owner process");
    wait_for(&root.join("ready"));
    assert!(
        matches!(catalog.remove_managed_copy(resource.id).await, Err(Error::Io(error)) if error.kind() == io::ErrorKind::WouldBlock)
    );
    let local_root = root
        .join("filesystems")
        .join(resource.id.as_uuid().to_string());
    assert!(
        local_root.join("metadata.redb").exists(),
        "cleanup cannot unlink another process's native copy"
    );
    assert!(matches!(
        catalog.open_filesystem(resource.id, 1_u8).await,
        Err(Error::PermissionDenied)
    ));
    fs::write(root.join("release"), b"").expect("release child owner");
    let child = child.wait_with_output().expect("child completion");
    assert!(
        child.status.success(),
        "child failed: {}{}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr)
    );
    catalog
        .remove_managed_copy(resource.id)
        .await
        .expect("retry after native owner releases");
    assert!(!local_root.exists());
    assert_eq!(catalog.snapshot().await.expect("catalog preserved"), before);
    drop(catalog);
    fs::remove_dir_all(root).expect("cleanup");
}

#[cfg(unix)]
#[tokio::test]
async fn live_replica_rejects_replacement_directory_on_reopen_and_removal() {
    use file_system::FileSystem;

    let directory = env::temp_dir().join(format!("offs-replacement-{}", Uuid::now_v7()));
    let root = directory.join("replica");
    let saved = directory.join("saved");
    let replacement = directory.join("replacement");
    let original = FileSystem::open(&root, 1_u8).await.expect("open Replica");
    original
        .set_residency("", Residency::Full)
        .await
        .expect("Full");
    original
        .client()
        .write("file", b"original")
        .await
        .expect("write original");

    let other = FileSystem::open(&replacement, 2_u8)
        .await
        .expect("open replacement");
    other
        .set_residency("", Residency::Full)
        .await
        .expect("Full");
    other
        .client()
        .write("file", b"replacement")
        .await
        .expect("write replacement");
    drop(other);
    fs::rename(&root, &saved).expect("move original");
    fs::rename(&replacement, &root).expect("install replacement");

    assert!(matches!(
        FileSystem::open_existing(&root, 1_u8).await,
        Err(Error::Io(_))
    ));
    assert!(matches!(
        original.client().write("new", b"stale").await,
        Err(Error::Io(_))
    ));
    assert!(matches!(
        FileSystem::<u8>::remove_replica(&root).await,
        Err(Error::Io(_))
    ));

    fs::rename(&root, &replacement).expect("move intact replacement back");
    fs::rename(&saved, &root).expect("restore original");
    FileSystem::<u8>::remove_replica(&root)
        .await
        .expect("retry removal");
    assert!(matches!(
        original.client().read("file").await,
        Err(Error::PermissionDenied)
    ));

    let other = FileSystem::open_existing(&replacement, 2_u8)
        .await
        .expect("reopen replacement");
    assert_eq!(
        other
            .client()
            .read("file")
            .await
            .expect("intact replacement"),
        b"replacement"
    );
    drop(other);
    fs::remove_dir_all(directory).expect("cleanup");
}
