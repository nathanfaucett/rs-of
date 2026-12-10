use file_system::{FILESYSTEM_SYNC_PROTOCOL_VERSION, FileSystem};
use of_chain_sdk::{FilesystemRegistration, NativeChainTrust, Uuid};

use super::{Direct, loopback, test_keys};

#[tokio::test]
async fn metadata_introduces_replica_without_materializing_content() {
    let a = tempfile::tempdir().expect("left root");
    let b = tempfile::tempdir().expect("right root");
    let keys = test_keys();
    let chain = Uuid::new_v4();
    let store = Uuid::new_v4();
    let protocol = "example/files";
    let left = NativeChainTrust::create(a.path(), &keys, chain, protocol).expect("trust");
    let right = NativeChainTrust::create(b.path(), &keys, chain, protocol).expect("trust");
    left.approve(right.public_key()).expect("approve");
    right.approve(left.public_key()).expect("approve");
    let (mut left, mut right, a, b) = if left.public_key() < right.public_key() {
        (left, right, &a, &b)
    } else {
        (right, left, &b, &a)
    };
    let registration = FilesystemRegistration {
        chain,
        protocol: protocol.into(),
        store,
        version: FILESYSTEM_SYNC_PROTOCOL_VERSION,
    };
    let source = FileSystem::open_replica(
        a.path().join("files"),
        iroh::EndpointId::from_bytes(&left.public_key()).expect("key"),
    )
    .await
    .expect("open source");
    source
        .set_residency("", file_system::Residency::Full)
        .await
        .expect("Full source");
    source.write("note", b"hello").await.expect("write");
    left.register_filesystem(&registration, &a.path().join("files"))
        .expect("register source");
    right
        .register_filesystem(&registration, &b.path().join("files"))
        .expect("register destination");
    let left = left.bind(Direct).await.expect("bind source");
    let right = right.bind(Direct).await.expect("bind destination");
    left.synchronize_filesystem(loopback(&right), store)
        .await
        .expect("exchange metadata");
    let replica = right
        .filesystem(store)
        .await
        .expect("introduced filesystem");
    assert_eq!(
        replica.entry("note").await.expect("entry").meta.file_id,
        source.entry("note").await.expect("entry").meta.file_id
    );
    replica
        .local_content_len("note")
        .await
        .expect_err("content must not be resident");
    right
        .materialize_file(loopback(&left), store, "note")
        .await
        .expect("fetch content");
    assert_eq!(replica.read("note").await.expect("local bytes"), b"hello");
    left.close().await.expect("close source");
    right.close().await.expect("close destination");
}

#[cfg(target_os = "linux")]
#[path = "filesystem/mount_process.rs"]
mod mount_process;

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "one ACL lifecycle covers import, remote reads, and local publication"
)]
async fn revocation_fences_active_metadata_import_and_content_publication() {
    use std::future::{pending, ready};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU8, Ordering};

    use file_system::{FileOperation, RemoteOperation};
    use tokio::sync::Notify;
    use tokio::time::{Duration, timeout};

    let a = tempfile::tempdir().expect("source root");
    let b = tempfile::tempdir().expect("destination root");
    let keys = test_keys();
    let chain = Uuid::new_v4();
    let store = Uuid::new_v4();
    let protocol = "example/files";
    let mut left = NativeChainTrust::create(a.path(), &keys, chain, protocol).expect("trust");
    let mut right = NativeChainTrust::create(b.path(), &keys, chain, protocol).expect("trust");
    left.approve(right.public_key()).expect("approve");
    right.approve(left.public_key()).expect("approve");
    let claim = FilesystemRegistration {
        chain,
        protocol: protocol.into(),
        store,
        version: FILESYSTEM_SYNC_PROTOCOL_VERSION,
    };
    let mut wrong = claim.clone();
    wrong.version += 1;
    assert!(
        left.register_filesystem(&wrong, &a.path().join("wrong"))
            .is_err()
    );
    let mut wrong = claim.clone();
    wrong.store = Uuid::new_v4();
    // Register the unknown claim on the lower key so that the remote must reject it.
    if left.public_key() < right.public_key() {
        left.register_filesystem(&wrong, &a.path().join("unshared"))
            .expect("register unshared");
    } else {
        right
            .register_filesystem(&wrong, &b.path().join("unshared"))
            .expect("register unshared");
    }
    let source = FileSystem::open_replica(
        a.path().join("files"),
        iroh::EndpointId::from_bytes(&left.public_key()).expect("key"),
    )
    .await
    .expect("source");
    source
        .set_residency("", file_system::Residency::Full)
        .await
        .expect("Full source");
    source.write("note", b"new").await.expect("write");
    let phase = Arc::new(AtomicU8::new(1));
    let reached = Arc::new(Notify::new());
    left.register_filesystem_with_policy(&claim, &a.path().join("files"), {
        let phase = Arc::clone(&phase);
        let reached = Arc::clone(&reached);
        move |_, op| {
            if phase.load(Ordering::Acquire) == 2
                && matches!(
                    op,
                    RemoteOperation::Session {
                        operation: FileOperation::Read { .. },
                        ..
                    }
                )
            {
                reached.notify_one();
                Box::pin(pending())
            } else {
                Box::pin(ready(true))
            }
        }
    })
    .expect("register source");
    right
        .register_filesystem_with_policy(&claim, &b.path().join("files"), {
            let phase = Arc::clone(&phase);
            let reached = Arc::clone(&reached);
            move |_, op| {
                if matches!(
                    (phase.load(Ordering::Acquire), op),
                    (1, RemoteOperation::ImportSnapshots)
                        | (3, RemoteOperation::PublishContent { .. })
                ) {
                    reached.notify_one();
                    Box::pin(pending())
                } else {
                    Box::pin(ready(true))
                }
            }
        })
        .expect("register replica");
    let left = left.bind(Direct).await.expect("bind source");
    let right = right.bind(Direct).await.expect("bind destination");
    let left_key = left.trust().public_key();
    let right_key = right.trust().public_key();
    let (initiator, responder) = if left_key < right_key {
        (&left, &right)
    } else {
        (&right, &left)
    };
    assert!(
        initiator
            .synchronize_filesystem(loopback(responder), wrong.store)
            .await
            .is_err()
    );
    assert!(!a.path().join("unshared").exists() && !b.path().join("unshared").exists());
    let (result, ()) = tokio::join!(
        initiator.synchronize_filesystem(loopback(responder), store),
        async {
            timeout(Duration::from_secs(5), reached.notified())
                .await
                .expect("active import");
            right
                .trust()
                .revoke(left_key)
                .expect("revoke before import");
        }
    );
    assert!(result.is_err());
    let replica = right.filesystem(store).await.expect("introduced replica");
    replica
        .entry("note")
        .await
        .expect_err("revoked import must not apply");
    assert!(
        initiator
            .synchronize_filesystem(loopback(responder), store)
            .await
            .is_err()
    );
    phase.store(2, Ordering::Release);
    right.trust().approve(left_key).expect("reapprove");
    initiator
        .synchronize_filesystem(loopback(responder), store)
        .await
        .expect("metadata after fresh approval");
    let (result, ()) = tokio::join!(
        right.materialize_file(loopback(&left), store, "note"),
        async {
            timeout(Duration::from_secs(5), reached.notified())
                .await
                .expect("active read");
            left.trust().revoke(right_key).expect("revoke before read");
        }
    );
    assert!(result.is_err());
    replica
        .local_content_len("note")
        .await
        .expect_err("content must not be resident");
    assert!(
        right
            .materialize_file(loopback(&left), store, "note")
            .await
            .is_err()
    );
    left.trust().approve(right_key).expect("reapprove");
    phase.store(3, Ordering::Release);
    let (result, ()) = tokio::join!(
        right.materialize_file(loopback(&left), store, "note"),
        async {
            timeout(Duration::from_secs(5), reached.notified())
                .await
                .expect("active publication");
            right
                .trust()
                .revoke(left_key)
                .expect("revoke before publication");
        }
    );
    assert!(result.is_err());
    replica
        .local_content_len("note")
        .await
        .expect_err("content must not be resident");
    assert_eq!(source.read("note").await.expect("source retained"), b"new");
    left.close().await.expect("close source");
    right.close().await.expect("close destination");
}
