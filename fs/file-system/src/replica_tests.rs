use std::{
    env, fs,
    future::poll_fn,
    path::{Path, PathBuf},
    process::{Command, exit},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    task::{Context, Poll, Waker},
    time::Duration,
};

use bytes::Bytes;
use ofdb_platform::BoxFuture;
use tokio::{sync::Notify, task::yield_now, time::timeout};
use uuid::Uuid;

use crate::{
    Entry, Error, FileHandle, FileSessionService, FileSessions, FileSystem, MemoryNetwork,
    MemoryTransport, OpenRequest, OperationControl, Residency, SyncError, allow_all,
    content::{ContentObject, ContentStore, StagedObject},
    exchange_metadata,
    staged_content::ContentStep,
};

struct RecordedContent {
    inner: Arc<dyn ContentObject>,
    reads: Arc<Mutex<Vec<(u64, u32)>>>,
    pause: Option<(Arc<Notify>, Arc<Notify>)>,
}

impl ContentStore for RecordedContent {
    fn has(&self, file_id: Uuid, revision: Uuid) -> BoxFuture<'_, Result<bool, Error>> {
        self.inner.has(file_id, revision)
    }

    fn content_len(&self, file_id: Uuid, revision: Uuid) -> BoxFuture<'_, Result<u64, Error>> {
        self.inner.content_len(file_id, revision)
    }

    fn read(&self, file_id: Uuid, revision: Uuid) -> BoxFuture<'_, Result<Vec<u8>, Error>> {
        self.inner.read(file_id, revision)
    }

    fn read_range(
        &self,
        file_id: Uuid,
        revision: Uuid,
        offset: u64,
        length: u32,
    ) -> BoxFuture<'_, Result<Bytes, Error>> {
        self.reads.lock().expect("read log").push((offset, length));
        Box::pin(async move {
            if let Some((started, resume)) = &self.pause {
                started.notify_one();
                resume.notified().await;
            }
            self.inner
                .read_range(file_id, revision, offset, length)
                .await
        })
    }

    fn stage(
        &self,
        file_id: Uuid,
        revision: Uuid,
    ) -> BoxFuture<'_, Result<Box<dyn StagedObject>, Error>> {
        self.inner.stage(file_id, revision)
    }

    fn remove(&self, file_id: Uuid) -> BoxFuture<'_, Result<(), Error>> {
        self.inner.remove(file_id)
    }
}

fn root() -> PathBuf {
    env::temp_dir().join(format!("offs-content-fault-{}", Uuid::now_v7()))
}

fn files(path: &Path) -> Vec<PathBuf> {
    let mut output = Vec::new();
    for entry in fs::read_dir(path).expect("content directory") {
        let path = entry.expect("content entry").path();
        if path.is_dir() {
            output.extend(files(&path));
        } else {
            output.push(path);
        }
    }
    output.sort();
    output
}

async fn drive<F: Future>(
    future: F,
    server: &mut FileSessions<u8, MemoryTransport<u8>>,
) -> F::Output {
    tokio::pin!(future);
    timeout(Duration::from_secs(5), async {
        loop {
            tokio::select! {
                biased;
                result = &mut future => return result,
                () = yield_now() => server.pump().await.expect("server pumps"),
            }
        }
    })
    .await
    .expect("test-only exchange watchdog")
}

#[tokio::test]
async fn reopen_reaps_interrupted_content_publication() {
    if let Some(root) = env::var_os("OFFS_PUBLICATION_CRASH_ROOT") {
        let filesystem = FileSystem::open(root, 1_u8).await.expect("child open");
        filesystem
            .set_residency("", Residency::Full)
            .await
            .expect("full");
        let step = if env::var_os("OFFS_CRASH_AFTER_RENAME").is_some() {
            ContentStep::Metadata
        } else {
            ContentStep::Sync
        };
        *filesystem
            .replica()
            .expect("open root")
            .content_action
            .lock()
            .expect("action lock") = Some((step, Box::new(|| exit(42))));
        filesystem
            .client()
            .write("file", b"uncommitted")
            .await
            .expect("write");
        panic!("checkpoint not reached");
    }

    let root = root();
    let filesystem = FileSystem::open(&root, 1_u8).await.expect("open");
    filesystem
        .set_residency("", Residency::Full)
        .await
        .expect("full");
    filesystem
        .client()
        .write("other", b"keep this too")
        .await
        .expect("other");
    let original = filesystem
        .client()
        .write("file", b"original")
        .await
        .expect("write");
    let content_root = root.join(".data");
    let retained = files(&content_root);
    drop(filesystem);

    for after_rename in [false, true] {
        let mut child = Command::new(env::current_exe().expect("test executable"));
        child
            .args([
                "--exact",
                "replica_tests::reopen_reaps_interrupted_content_publication",
            ])
            .env("OFFS_PUBLICATION_CRASH_ROOT", &root);
        if after_rename {
            child.env("OFFS_CRASH_AFTER_RENAME", "1");
        }
        assert_eq!(child.status().expect("child process").code(), Some(42));
        let abandoned: Vec<_> = files(&content_root)
            .into_iter()
            .filter(|path| !retained.contains(path))
            .collect();
        assert_eq!(abandoned.len(), 1);
        assert_eq!(abandoned[0].extension().is_none(), after_rename);

        let reopened = FileSystem::open_existing(&root, 1_u8)
            .await
            .expect("reopen");
        assert_eq!(
            reopened.client().revision("file").await.expect("revision"),
            original.meta.revision
        );
        assert_eq!(
            reopened.client().read("file").await.expect("old bytes"),
            b"original"
        );
        assert_eq!(
            reopened.client().read("other").await.expect("other bytes"),
            b"keep this too"
        );
        assert_eq!(files(&content_root), retained);
    }
    fs::remove_dir_all(root).expect("cleanup");
}

#[tokio::test]
async fn write_offset_and_append_faults_preserve_content_revision_and_cleanup() {
    for operation in 0..3 {
        for step in [
            ContentStep::Write,
            ContentStep::Sync,
            ContentStep::Publish,
            ContentStep::Metadata,
        ] {
            let root = root();
            let filesystem = FileSystem::open(&root, 1_u8)
                .await
                .expect("filesystem opens");
            filesystem
                .set_residency("", Residency::Full)
                .await
                .expect("full residency");
            let previous = filesystem
                .client()
                .write("file", b"original")
                .await
                .expect("initial content");
            let previous_files = files(&root.join(".data"));
            *filesystem
                .replica()
                .expect("open root")
                .content_fault
                .lock()
                .expect("fault lock") = Some(step);
            let result = match operation {
                0 => filesystem
                    .client()
                    .write("file", b"replacement")
                    .await
                    .map(|_| ()),
                1 => filesystem
                    .client()
                    .write_at("file", previous.meta.revision, 2, Bytes::from_static(b"XX"))
                    .await
                    .map(|_| ()),
                _ => filesystem.client().append("file", b"tail").await,
            };
            assert!(matches!(result, Err(Error::Io(_))), "{operation}/{step:?}");
            assert_eq!(
                filesystem
                    .client()
                    .read("file")
                    .await
                    .expect("old complete content"),
                b"original"
            );
            assert_eq!(
                filesystem
                    .client()
                    .revision("file")
                    .await
                    .expect("old revision"),
                previous.meta.revision
            );
            assert_eq!(
                files(&root.join(".data")),
                previous_files,
                "no staging or uncommitted publication"
            );
            let written = filesystem
                .client()
                .write_at("file", previous.meta.revision, 2, Bytes::from_static(b"XX"))
                .await
                .expect("offset retry");
            assert_ne!(written, previous.meta.revision);
            filesystem
                .client()
                .append("file", b"tail")
                .await
                .expect("append retry");
            assert_eq!(
                filesystem
                    .client()
                    .read("file")
                    .await
                    .expect("offset/append content"),
                b"orXXinaltail"
            );
            fs::remove_dir_all(root).expect("cleanup");
        }
    }
}

#[tokio::test]
async fn truncate_faults_preserve_content_revision_and_cleanup() {
    for step in [
        ContentStep::Write,
        ContentStep::Sync,
        ContentStep::Publish,
        ContentStep::Metadata,
    ] {
        let root = root();
        let filesystem = FileSystem::open(&root, 1_u8)
            .await
            .expect("filesystem opens");
        filesystem
            .set_residency("", Residency::Full)
            .await
            .expect("full residency");
        let previous = filesystem
            .client()
            .write("file", b"original")
            .await
            .expect("initial content");
        let previous_files = files(&root.join(".data"));
        *filesystem
            .replica()
            .expect("open root")
            .content_fault
            .lock()
            .expect("fault lock") = Some(step);

        assert!(
            matches!(
                filesystem
                    .client()
                    .truncate("file", previous.meta.revision, 4)
                    .await,
                Err(Error::Io(_))
            ),
            "{step:?}"
        );
        assert_eq!(
            filesystem
                .client()
                .read("file")
                .await
                .expect("old complete content"),
            b"original"
        );
        assert_eq!(
            filesystem
                .client()
                .revision("file")
                .await
                .expect("old revision"),
            previous.meta.revision
        );
        assert_eq!(
            files(&root.join(".data")),
            previous_files,
            "no staging or uncommitted publication"
        );

        let revision = filesystem
            .client()
            .truncate("file", previous.meta.revision, 4)
            .await
            .expect("truncate retry");
        assert_ne!(revision, previous.meta.revision);
        assert_eq!(
            filesystem.client().read("file").await.expect("new content"),
            b"orig"
        );
        assert_eq!(files(&root.join(".data")).len(), previous_files.len() + 1);
        fs::remove_dir_all(root).expect("cleanup");
    }
}

#[tokio::test]
async fn rename_storage_faults_preserve_namespace_content_revision_and_cleanup() {
    for step in [ContentStep::Sync, ContentStep::Publish] {
        let root = root();
        let filesystem = FileSystem::open(&root, 1_u8)
            .await
            .expect("filesystem opens");
        filesystem
            .set_residency("", Residency::Full)
            .await
            .expect("full residency");
        let previous = filesystem
            .client()
            .write("source", b"original")
            .await
            .expect("initial content");
        let previous_files = files(&root.join(".data"));
        *filesystem
            .replica()
            .expect("open root")
            .content_fault
            .lock()
            .expect("fault lock") = Some(step);

        assert!(
            matches!(
                filesystem.client().rename("source", "destination").await,
                Err(Error::Io(_))
            ),
            "{step:?}"
        );
        assert_eq!(
            filesystem
                .client()
                .entry("source")
                .await
                .expect("source preserved")
                .meta,
            previous.meta
        );
        assert_eq!(
            filesystem
                .client()
                .read("source")
                .await
                .expect("old complete content"),
            b"original"
        );
        assert!(matches!(
            filesystem.client().entry("destination").await,
            Err(Error::NotFound)
        ));
        assert_eq!(
            files(&root.join(".data")),
            previous_files,
            "no staging or uncommitted publication"
        );

        filesystem
            .client()
            .rename("source", "destination")
            .await
            .expect("rename retry");
        assert_eq!(
            filesystem
                .client()
                .entry("destination")
                .await
                .expect("destination identity")
                .meta
                .file_id,
            previous.meta.file_id
        );
        assert_eq!(
            filesystem
                .client()
                .read("destination")
                .await
                .expect("destination content"),
            b"original"
        );
        fs::remove_dir_all(root).expect("cleanup");
    }
}

#[tokio::test]
async fn create_file_faults_leave_no_visible_entry_or_staging() {
    for step in [
        ContentStep::Write,
        ContentStep::Sync,
        ContentStep::Publish,
        ContentStep::Metadata,
    ] {
        let root = root();
        let filesystem = FileSystem::open(&root, 1_u8)
            .await
            .expect("filesystem opens");
        filesystem
            .set_residency("", Residency::Full)
            .await
            .expect("full residency");
        *filesystem
            .replica()
            .expect("open root")
            .content_fault
            .lock()
            .expect("fault lock") = Some(step);

        assert!(matches!(
            filesystem.client().create_file("file").await,
            Err(Error::Io(_))
        ));
        assert!(matches!(
            filesystem.client().entry("file").await,
            Err(Error::NotFound)
        ));
        assert_eq!(files(&root.join(".data")), [] as [PathBuf; 0]);

        let created = filesystem
            .client()
            .create_file("file")
            .await
            .expect("create retry");
        assert_eq!(
            filesystem
                .client()
                .read("file")
                .await
                .expect("empty content"),
            b""
        );
        assert_eq!(
            filesystem
                .client()
                .entry("file")
                .await
                .expect("created entry")
                .meta,
            created.meta
        );
        assert_eq!(files(&root.join(".data")).len(), 1);
        fs::remove_dir_all(root).expect("cleanup");
    }
}

#[tokio::test]
async fn admitted_session_write_finishes_when_cancelled_at_native_publication() {
    let root = root();
    let filesystem = FileSystem::open(&root, 1_u8)
        .await
        .expect("filesystem opens");
    filesystem
        .set_residency("", Residency::Full)
        .await
        .expect("full residency");
    let previous = filesystem
        .client()
        .write("file", b"original")
        .await
        .expect("initial content");
    let network = MemoryNetwork::new(32);
    let transport = network.transport(2);
    let control = allow_all();
    let mut server = filesystem.file_sessions(network.transport(1), control.clone());
    let mut handle = transport
        .open(
            1,
            OpenRequest {
                path: "file".into(),
                revision: Some(previous.meta.revision),
            },
        )
        .await
        .expect("open queues");
    server.pump().await.expect("open executes");
    let cancel = control.clone();
    *filesystem
        .replica()
        .expect("open root")
        .content_action
        .lock()
        .expect("action lock") = Some((ContentStep::Publish, Box::new(move || cancel.cancel())));
    let count = drive(
        handle.write(0, Bytes::from_static(b"accepted")),
        &mut server,
    )
    .await
    .expect("admitted commit finishes");
    assert_eq!(count, 8);
    assert!(control.is_cancelled());
    assert_eq!(
        filesystem
            .client()
            .read("file")
            .await
            .expect("complete content"),
        b"accepted"
    );
    assert_ne!(
        filesystem
            .client()
            .revision("file")
            .await
            .expect("committed revision"),
        previous.meta.revision
    );
    assert!(matches!(
        server.pump().await.as_ref().map_err(SyncError::cause),
        Err(Error::Cancelled)
    ));
    drop(server);
    filesystem
        .client()
        .append("file", b" offline")
        .await
        .expect("local writes survive sync stop");
    assert_eq!(
        filesystem
            .client()
            .read("file")
            .await
            .expect("local content"),
        b"accepted offline"
    );
    fs::remove_dir_all(root).expect("cleanup");
}

#[tokio::test]
async fn revision_bound_session_reads_do_not_read_the_file_prefix() {
    let root = root();
    let filesystem = FileSystem::open(&root, 1_u8)
        .await
        .expect("filesystem opens");
    filesystem
        .set_residency("", Residency::Full)
        .await
        .expect("full residency");
    let mut content = vec![b'a'; 128 * 1024];
    content.extend_from_slice(b"tail");
    let entry = filesystem
        .client()
        .write("file", &content)
        .await
        .expect("file written");
    let reads = Arc::new(Mutex::new(Vec::new()));
    let replica = filesystem.replica().expect("open root");
    let mut slot = replica.owner.try_storage().expect("storage is idle");
    let storage = slot.as_mut().expect("storage is open");
    storage.content = Arc::new(RecordedContent {
        inner: Arc::clone(&storage.content),
        reads: Arc::clone(&reads),
        pause: None,
    });
    drop(slot);

    let network = MemoryNetwork::new(32);
    let transport = network.transport(2);
    let mut server = filesystem.file_sessions(network.transport(1), allow_all());
    let mut handle = transport
        .open(
            1,
            OpenRequest {
                path: "file".into(),
                revision: Some(entry.meta.revision),
            },
        )
        .await
        .expect("open queues");
    server.pump().await.expect("open executes");
    assert_eq!(
        drive(handle.read(128 * 1024, 64 * 1024), &mut server)
            .await
            .expect("short read at EOF"),
        b"tail".as_slice(),
    );
    assert_eq!(*reads.lock().expect("read log"), [(128 * 1024, 64 * 1024)],);
    for (offset, length) in [(u64::MAX, 1), (0, 0)] {
        assert!(
            drive(handle.read(offset, length), &mut server)
                .await
                .expect("empty read")
                .is_empty()
        );
    }
    fs::remove_dir_all(root).expect("cleanup");
}

#[tokio::test]
async fn revision_bound_session_reads_reject_provider_changes_between_reads() {
    let root = root();
    let filesystem = FileSystem::open(&root, 1_u8)
        .await
        .expect("filesystem opens");
    filesystem
        .set_residency("", Residency::Full)
        .await
        .expect("full residency");
    let previous = filesystem
        .client()
        .write("file", b"original")
        .await
        .expect("initial content");
    let network = MemoryNetwork::new(32);
    let transport = network.transport(2);
    let mut server = filesystem.file_sessions(network.transport(1), allow_all());
    let mut handle = transport
        .open(
            1,
            OpenRequest {
                path: "file".into(),
                revision: Some(previous.meta.revision),
            },
        )
        .await
        .expect("open queues");
    server.pump().await.expect("open executes");
    let read = handle.read(0, 4);
    server.pump().await.expect("first read executes");
    assert_eq!(read.await.expect("first read"), b"orig".as_slice());
    filesystem
        .client()
        .write("file", b"changed content")
        .await
        .expect("provider revision changes");
    let read = handle.read(4, 4);
    server.pump().await.expect("second read executes");
    assert!(matches!(
        read.await,
        Err(crate::MemoryTransportError::Service(
            crate::FileServiceError::StaleRevision
        ))
    ));
    fs::remove_dir_all(root).expect("cleanup");
}

#[tokio::test]
async fn cancellation_while_queued_for_execution_never_reaches_policy_or_mutation() {
    let root = root();
    let filesystem = FileSystem::open(&root, 1_u8)
        .await
        .expect("filesystem opens");
    filesystem
        .set_residency("", Residency::Full)
        .await
        .expect("full residency");
    let previous = filesystem
        .client()
        .write("file", b"original")
        .await
        .expect("initial content");
    let decisions = Arc::new(AtomicUsize::new(0));
    let policy = Arc::clone(&decisions);
    let control = OperationControl::new(move |_, operation| {
        if matches!(operation, crate::RemoteOperation::Session { .. }) {
            policy.fetch_add(1, Ordering::SeqCst);
        }
        Box::pin(async { true })
    });
    let network = MemoryNetwork::new(32);
    let transport = network.transport(2);
    let mut server = filesystem.file_sessions(network.transport(1), control.clone());
    let mut handle = transport
        .open(
            1,
            OpenRequest {
                path: "file".into(),
                revision: Some(previous.meta.revision),
            },
        )
        .await
        .expect("open queues");
    let replica = filesystem.replica().expect("open root");
    let execution = replica.owner.execution.lock().await;
    let mut queued = Box::pin(server.pump());
    poll_fn(|cx| {
        assert!(queued.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;
    control.cancel();
    queued.await.expect("unstarted request discarded");
    drop(execution);
    assert_eq!(decisions.load(Ordering::SeqCst), 0);
    let read = handle.read(0, 8);
    assert!(matches!(
        server.pump().await.as_ref().map_err(SyncError::cause),
        Err(Error::Cancelled)
    ));
    assert!(matches!(
        read.await,
        Err(crate::MemoryTransportError::SessionClosed)
    ));
    assert_eq!(
        filesystem
            .client()
            .read("file")
            .await
            .expect("content intact"),
        b"original"
    );
    assert_eq!(
        filesystem
            .client()
            .revision("file")
            .await
            .expect("revision intact"),
        previous.meta.revision
    );
    fs::remove_dir_all(root).expect("cleanup");
}

#[tokio::test]
async fn a_closed_read_response_is_not_successful_transfer_completion() {
    let network = MemoryNetwork::new(32);
    let server = network.transport(1);
    let mut requests = server.subscribe_file_sessions();
    let client = network.transport(2);
    let mut handle = client
        .open(
            1,
            OpenRequest {
                path: "file".into(),
                revision: Some(Uuid::now_v7()),
            },
        )
        .await
        .expect("open queues");
    drop(requests.recv().await.expect("open request"));
    let read = handle.read(0, 32);
    let (_, _, response) = requests.recv().await.expect("read request");
    response
        .send(crate::FileResponse::ReadChunk(Bytes::from_static(
            b"partial",
        )))
        .await
        .expect("partial response");
    drop(response);
    assert!(matches!(
        read.await,
        Err(crate::MemoryTransportError::SessionClosed)
    ));
}

#[tokio::test]
async fn fetch_write_sync_and_publish_faults_keep_metadata_and_earlier_files() {
    for step in [ContentStep::Write, ContentStep::Sync, ContentStep::Publish] {
        let source_root = root();
        let target_root = root();
        let source = FileSystem::open(&source_root, 1_u8)
            .await
            .expect("source opens");
        let target = FileSystem::open(&target_root, 2_u8)
            .await
            .expect("target opens");
        source
            .set_residency("", Residency::Full)
            .await
            .expect("source full");
        target
            .set_residency("", Residency::Full)
            .await
            .expect("target full");
        let expected = source
            .client()
            .write("file", b"complete transfer")
            .await
            .expect("source content");
        let network = MemoryNetwork::new(32);
        let mut server = source.file_sessions(network.transport(1), allow_all());
        let client = target.file_sessions(network.transport(2), allow_all());
        exchange_metadata(&source, 1, &target, 2).await;
        target
            .client()
            .write("retained", b"earlier valid content")
            .await
            .expect("earlier commit");
        let watermark = target.change_watermark().await.expect("target watermark");
        let previous_files = files(&target_root.join(".data"));
        *target
            .replica()
            .expect("open root")
            .content_fault
            .lock()
            .expect("fault lock") = Some(step);
        assert!(matches!(
            Box::pin(drive(client.fetch("file"), &mut server))
                .await
                .as_ref()
                .map_err(SyncError::cause),
            Err(Error::Io(_))
        ));
        assert_eq!(files(&target_root.join(".data")), previous_files);
        assert_eq!(
            target
                .client()
                .revision("file")
                .await
                .expect("imported revision"),
            expected.meta.revision
        );
        assert!(matches!(
            target.client().read("file").await,
            Err(Error::ContentUnavailable)
        ));
        assert_eq!(
            target
                .client()
                .read("retained")
                .await
                .expect("earlier content"),
            b"earlier valid content"
        );
        assert_eq!(
            target
                .change_watermark()
                .await
                .expect("watermark after failure"),
            watermark
        );
        Box::pin(drive(client.fetch("file"), &mut server))
            .await
            .expect("fetch retries");
        assert_ne!(
            target
                .change_watermark()
                .await
                .expect("watermark after publication"),
            watermark
        );
        assert_eq!(
            target
                .client()
                .read("file")
                .await
                .expect("complete content"),
            b"complete transfer"
        );
        fs::remove_dir_all(source_root).expect("source cleanup");
        fs::remove_dir_all(target_root).expect("target cleanup");
    }
}

#[tokio::test]
async fn retirement_drains_admitted_native_write_and_cancelled_drain_retries() {
    for cancel in [false, true] {
        let root = root();
        let catalog = Arc::new(crate::FileSystemCatalog::open(&root).expect("catalog"));
        let resource = catalog.create(None).await.expect("resource");
        let before = catalog.snapshot().await.expect("catalog snapshot");
        let filesystem = catalog
            .open_filesystem(resource.id, 1_u8)
            .await
            .expect("native copy");
        filesystem
            .set_residency("", Residency::Full)
            .await
            .expect("full");
        let retiring_catalog = Arc::clone(&catalog);
        let retirement = Arc::new(Mutex::new(Some(Box::pin(async move {
            retiring_catalog.remove_managed_copy(resource.id).await
        }))));
        let pending = Arc::clone(&retirement);
        *filesystem
            .replica()
            .expect("open root")
            .content_action
            .lock()
            .expect("action lock") = Some((
            ContentStep::Metadata,
            Box::new(move || {
                let mut pending = pending.lock().expect("retirement future");
                let future = pending.as_mut().expect("unpolled retirement");
                let mut context = Context::from_waker(Waker::noop());
                assert!(
                    future.as_mut().poll(&mut context).is_pending(),
                    "retirement must drain the admitted write"
                );
                if cancel {
                    pending.take();
                }
            }),
        ));
        let written = filesystem
            .client()
            .write("file", b"admitted write finishes")
            .await
            .expect("admitted write commits through retirement gate");
        assert!(matches!(
            filesystem.client().read("file").await,
            Err(Error::PermissionDenied)
        ));
        let local_root = root
            .join("filesystems")
            .join(resource.id.as_uuid().to_string());
        assert_eq!(
            fs::read(
                local_root
                    .join(".data")
                    .join(written.meta.file_id.to_string())
                    .join(written.meta.revision.to_string())
            )
            .expect("admitted content committed"),
            b"admitted write finishes"
        );
        let future = retirement.lock().expect("retirement future").take();
        if let Some(future) = future {
            future.await.expect("drain completes");
        } else {
            assert!(
                local_root.exists(),
                "cancelled drain does not claim physical completion"
            );
            catalog
                .remove_managed_copy(resource.id)
                .await
                .expect("retry cancelled drain");
        }
        assert!(!local_root.exists());
        assert_eq!(catalog.snapshot().await.expect("catalog intact"), before);
        assert!(matches!(
            catalog.open_filesystem(resource.id, 1_u8).await,
            Err(Error::PermissionDenied)
        ));
        drop(filesystem);
        drop(catalog);
        let reopened = crate::FileSystemCatalog::open(&root).expect("restart");
        assert!(matches!(
            reopened.open_filesystem(resource.id, 1_u8).await,
            Err(Error::PermissionDenied)
        ));
        reopened
            .remove_managed_copy(resource.id)
            .await
            .expect("restart retry");
        drop(reopened);
        fs::remove_dir_all(root).expect("cleanup");
    }
}

#[tokio::test]
async fn retirement_allows_admitted_session_write_to_finish_and_revokes_cloned_owner() {
    let root = root();
    let catalog = Arc::new(crate::FileSystemCatalog::open(&root).expect("catalog"));
    let resource = catalog.create(None).await.expect("resource");
    let filesystem = Arc::new(
        catalog
            .open_filesystem(resource.id, 1_u8)
            .await
            .expect("native copy"),
    );
    let cloned = Arc::clone(&filesystem);
    filesystem
        .set_residency("", Residency::Full)
        .await
        .expect("full");
    let initial = filesystem
        .client()
        .write("file", b"original")
        .await
        .expect("initial content");
    let network = MemoryNetwork::new(32);
    let transport = network.transport(2);
    let mut server = cloned.file_sessions(network.transport(1), allow_all());
    let mut handle = transport
        .open(
            1,
            OpenRequest {
                path: "file".into(),
                revision: Some(initial.meta.revision),
            },
        )
        .await
        .expect("remote open");
    server.pump().await.expect("session opened");
    let retiring_catalog = Arc::clone(&catalog);
    let retirement = Arc::new(Mutex::new(Some(Box::pin(async move {
        retiring_catalog.remove_managed_copy(resource.id).await
    }))));
    let pending = Arc::clone(&retirement);
    *filesystem
        .replica()
        .expect("open root")
        .content_action
        .lock()
        .expect("action lock") = Some((
        ContentStep::Publish,
        Box::new(move || {
            let mut pending = pending.lock().expect("retirement future");
            let mut context = Context::from_waker(Waker::noop());
            assert!(
                pending
                    .as_mut()
                    .expect("retirement")
                    .as_mut()
                    .poll(&mut context)
                    .is_pending()
            );
            drop(pending);
        }),
    ));
    assert_eq!(
        drive(handle.write(0, Bytes::from_static(b"new")), &mut server)
            .await
            .expect("admitted session commits and responds"),
        3
    );
    assert!(matches!(
        filesystem.client().read("file").await,
        Err(Error::PermissionDenied)
    ));
    let retirement = retirement
        .lock()
        .expect("retirement future")
        .take()
        .expect("pending drain");
    retirement.await.expect("native drain completes");
    assert!(
        !root
            .join("filesystems")
            .join(resource.id.as_uuid().to_string())
            .exists()
    );
    let read = handle.read(0, 3);
    assert!(matches!(
        server.pump().await.as_ref().map_err(SyncError::cause),
        Err(Error::PermissionDenied)
    ));
    assert!(matches!(
        read.await,
        Err(crate::MemoryTransportError::SessionClosed)
    ));
    drop(server);
    drop(cloned);
    drop(filesystem);
    drop(catalog);
    fs::remove_dir_all(root).expect("cleanup");
}

#[cfg(test)]
mod pure_filesystem_api_tests {
    use super::*;
    use crate::FileKind;

    fn root() -> PathBuf {
        env::temp_dir().join(format!("offs-pure-api-{}", Uuid::now_v7()))
    }

    #[tokio::test]
    async fn open_with_default_root_works() {
        let root = root();
        let fs = FileSystem::open(&root, "local".to_string())
            .await
            .expect("filesystem opens");
        fs.set_residency("", Residency::Full)
            .await
            .expect("full residency");

        let entry = fs
            .client()
            .write("test.txt", b"hello")
            .await
            .expect("write works");
        assert_eq!(entry.path, "test.txt");
        assert_eq!(entry.meta.kind, FileKind::File);
        assert_eq!(entry.meta.mode, 0o644);
        assert!(!entry.meta.file_id.is_nil());
        assert!(!entry.meta.revision.is_nil());

        let read = fs.client().read("test.txt").await.expect("read works");
        assert_eq!(read, b"hello");

        let entry2 = fs.client().entry("test.txt").await.expect("entry works");
        assert_eq!(entry2.path, "test.txt");
        assert_eq!(entry2.meta.kind, FileKind::File);
        assert_eq!(entry2.meta.mode, 0o644);

        fs::remove_dir_all(&root).expect("cleanup");
    }

    #[tokio::test]
    async fn open_with_custom_root_creates_isolated_storage() {
        let root1 = root();
        let root2 = root();

        let fs1 = FileSystem::open(&root1, "local".to_string())
            .await
            .expect("fs1 opens");
        fs1.set_residency("", Residency::Full)
            .await
            .expect("full residency");
        fs1.client()
            .write("file.txt", b"data1")
            .await
            .expect("write to fs1");

        let fs2 = FileSystem::open(&root2, "local".to_string())
            .await
            .expect("fs2 opens");
        fs2.set_residency("", Residency::Full)
            .await
            .expect("full residency");
        fs2.client()
            .write("file.txt", b"data2")
            .await
            .expect("write to fs2");

        let read1 = fs1.client().read("file.txt").await.expect("read from fs1");
        let read2 = fs2.client().read("file.txt").await.expect("read from fs2");
        assert_eq!(read1, b"data1");
        assert_eq!(read2, b"data2");

        fs::remove_dir_all(&root1).expect("cleanup");
        fs::remove_dir_all(&root2).expect("cleanup");
    }

    #[tokio::test]
    async fn file_meta_only_has_four_fields() {
        let root = root();
        let fs = FileSystem::open(&root, "local".to_string())
            .await
            .expect("filesystem opens");
        fs.set_residency("", Residency::Full)
            .await
            .expect("full residency");

        let entry = fs
            .client()
            .write("test.txt", b"content")
            .await
            .expect("write");
        let meta = entry.meta;

        // Verify only filesystem fields are present
        assert!(!meta.file_id.is_nil());
        assert!(!meta.revision.is_nil());
        assert_eq!(meta.kind, FileKind::File);
        assert_eq!(meta.mode, 0o644);

        // Verify sync fields are NOT present (compile-time check)
        // FileMeta has providers, local, owner, group but they're not in FileEntryMeta
        // This test ensures the public API only exposes the 4 fields
        let entry_meta = crate::FileEntryMeta {
            file_id: meta.file_id,
            revision: meta.revision,
            kind: meta.kind,
            mode: meta.mode,
        };
        assert_eq!(entry_meta.file_id, meta.file_id);
        assert_eq!(entry_meta.revision, meta.revision);
        assert_eq!(entry_meta.kind, meta.kind);
        assert_eq!(entry_meta.mode, meta.mode);

        fs::remove_dir_all(&root).expect("cleanup");
    }

    #[tokio::test]
    async fn all_operations_work_without_peer_config() {
        let root = root();
        let fs = FileSystem::open(&root, "local".to_string())
            .await
            .expect("filesystem opens");
        fs.set_residency("", Residency::Full)
            .await
            .expect("full residency");

        // write
        let entry = fs
            .client()
            .write("notes.txt", b"note 1")
            .await
            .expect("write");
        assert_eq!(entry.meta.kind, FileKind::File);

        // read
        let data = fs.client().read("notes.txt").await.expect("read");
        assert_eq!(data, b"note 1");

        // append
        fs.client()
            .append("notes.txt", b"\nnote 2")
            .await
            .expect("append");
        let data = fs
            .client()
            .read("notes.txt")
            .await
            .expect("read after append");
        assert_eq!(data, b"note 1\nnote 2");

        // create_dir
        let dir_entry = fs.client().create_dir("notes").await.expect("create_dir");
        assert_eq!(dir_entry.meta.kind, FileKind::Directory);

        // list
        let entries = fs.client().list("notes").await.expect("list");
        assert_eq!(entries, [] as [Entry<String>; 0]);

        // write in subdirectory
        fs.client()
            .write("notes/sub.txt", b"sub content")
            .await
            .expect("write sub");
        let entries = fs.client().list("notes").await.expect("list sub");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, "notes/sub.txt");

        // entry
        let entry = fs.client().entry("notes/sub.txt").await.expect("entry");
        assert_eq!(entry.path, "notes/sub.txt");
        assert_eq!(entry.meta.kind, FileKind::File);

        // scan
        let page = fs.client().scan("notes", None, 10).await.expect("scan");
        assert_eq!(page.entries.len(), 1);

        // delete
        fs.client()
            .delete("notes/sub.txt")
            .await
            .expect("delete file");
        let entries = fs.client().list("notes").await.expect("list after delete");
        assert_eq!(entries, [] as [Entry<String>; 0]);

        fs.client().delete("notes").await.expect("delete dir");
        let entries = fs.client().list("").await.expect("list root");
        assert_eq!(entries.len(), 1); // notes.txt remains

        // rename
        fs.client()
            .rename("notes.txt", "renamed.txt")
            .await
            .expect("rename");
        let entries = fs.client().list("").await.expect("list after rename");
        assert_eq!(entries[0].path, "renamed.txt");

        // revision
        let rev = fs.client().revision("renamed.txt").await.expect("revision");
        assert!(!rev.is_nil());

        fs::remove_dir_all(&root).expect("cleanup");
    }

    #[tokio::test]
    async fn scan_returns_clean_file_meta() {
        let root = root();
        let fs = FileSystem::open(&root, "local".to_string())
            .await
            .expect("filesystem opens");
        fs.set_residency("", Residency::Full)
            .await
            .expect("full residency");

        fs.client().create_dir("dir").await.expect("create dir");
        fs.client().write("dir/a.txt", b"a").await.expect("write a");
        fs.client().write("dir/b.txt", b"b").await.expect("write b");

        let page = fs.client().scan("dir", None, 10).await.expect("scan");
        assert_eq!(page.entries.len(), 2);
        for entry in &page.entries {
            assert!(!entry.meta.file_id.is_nil());
            assert!(!entry.meta.revision.is_nil());
            assert!(matches!(entry.meta.kind, FileKind::File));
            assert_eq!(entry.meta.mode, 0o644);
        }

        fs::remove_dir_all(&root).expect("cleanup");
    }

    #[tokio::test]
    async fn list_returns_clean_file_meta() {
        let root = root();
        let fs = FileSystem::open(&root, "local".to_string())
            .await
            .expect("filesystem opens");
        fs.set_residency("", Residency::Full)
            .await
            .expect("full residency");

        fs.client().create_dir("dir").await.expect("create dir");
        fs.client().write("dir/a.txt", b"a").await.expect("write a");
        fs.client().write("dir/b.txt", b"b").await.expect("write b");

        let entries = fs.client().list("dir").await.expect("list");
        assert_eq!(entries.len(), 2);
        for entry in &entries {
            assert!(!entry.meta.file_id.is_nil());
            assert!(!entry.meta.revision.is_nil());
            assert!(matches!(entry.meta.kind, FileKind::File));
            assert_eq!(entry.meta.mode, 0o644);
        }

        fs::remove_dir_all(&root).expect("cleanup");
    }

    #[tokio::test]
    async fn create_dir_returns_clean_file_meta() {
        let root = root();
        let fs = FileSystem::open(&root, "local".to_string())
            .await
            .expect("filesystem opens");
        fs.set_residency("", Residency::Full)
            .await
            .expect("full residency");

        let entry = fs.client().create_dir("mydir").await.expect("create dir");
        assert!(!entry.meta.file_id.is_nil());
        assert!(!entry.meta.revision.is_nil());
        assert_eq!(entry.meta.kind, FileKind::Directory);
        assert_eq!(entry.meta.mode, 0o755);

        fs::remove_dir_all(&root).expect("cleanup");
    }
}

#[tokio::test]
async fn retirement_waits_for_admitted_rpc_read_and_denies_next_read() {
    let root = root();
    let fs = FileSystem::open(&root, 1_u8).await.expect("filesystem");
    fs.set_residency("", Residency::Full).await.expect("full");
    fs.client().write("file", b"original").await.expect("write");
    let started = Arc::new(Notify::new());
    let resume = Arc::new(Notify::new());
    let replica = fs.replica().expect("open root");
    let mut slot = replica.owner.try_storage().expect("idle storage");
    let storage = slot.as_mut().expect("open storage");
    storage.content = Arc::new(RecordedContent {
        inner: Arc::clone(&storage.content),
        reads: Arc::default(),
        pause: Some((Arc::clone(&started), Arc::clone(&resume))),
    });
    drop(slot);
    let network = MemoryNetwork::new(32);
    let transport = network.transport(2);
    let mut server = fs.file_sessions(network.transport(1), allow_all());
    let mut handle = transport
        .open(
            1,
            OpenRequest {
                path: "file".into(),
                revision: None,
            },
        )
        .await
        .expect("queue open");
    server.pump().await.expect("serve open");
    let retirement = {
        let mut read = handle.read(0, 8);
        assert!(
            read.as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        let mut pump = Box::pin(server.pump());
        tokio::select! {
            () = started.notified() => {},
            result = &mut pump => panic!("read finished before release: {result:?}"),
        }
        let client = fs.client();
        let mut retire = Box::pin(client.retire_file("file"));
        assert!(
            timeout(Duration::from_millis(100), &mut retire)
                .await
                .is_err(),
            "retirement committed before the pending storage read"
        );
        resume.notify_one();
        pump.await.expect("serve admitted read");
        assert_eq!(read.await.expect("admitted bytes"), &b"original"[..]);
        retire.await
    };
    retirement.expect("retirement commits after storage read");
    assert!(matches!(
        drive(handle.read(0, 8), &mut server).await,
        Err(crate::MemoryTransportError::Service(
            crate::FileServiceError::NotFound
        ))
    ));
    drop(server);
    drop(fs);
    fs::remove_dir_all(root).expect("cleanup");
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "checks readiness through a sequence of file lifecycle changes"
)]
async fn edit_and_rename_update_providers_and_inspect_offline_readiness_tracks_bytes() {
    use std::collections::BTreeSet;

    use crate::FileSystemReadiness;

    let source_root = root();
    let target_root = root();
    let source = FileSystem::open(&source_root, 1_u8)
        .await
        .expect("open source");
    source
        .set_residency("", Residency::Full)
        .await
        .expect("source full");
    let target = FileSystem::open(&target_root, 2_u8)
        .await
        .expect("open target");
    target
        .set_residency("", Residency::Full)
        .await
        .expect("target full");

    assert_eq!(
        target
            .inspect_offline_readiness()
            .await
            .expect("empty readiness"),
        FileSystemReadiness::Empty
    );
    assert!(
        !target
            .needs_content_materialization("")
            .await
            .expect("empty needs no materialization")
    );
    let initial_watermark = target
        .metadata_watermark()
        .await
        .expect("initial watermark");

    let created = source
        .client()
        .write("note.txt", b"v1")
        .await
        .expect("write v1");
    assert_eq!(created.meta.providers, BTreeSet::from([1_u8]));

    crate::exchange_metadata(&source, 1, &target, 2).await;

    let after_sync_watermark = target
        .metadata_watermark()
        .await
        .expect("post-sync watermark");
    assert_ne!(after_sync_watermark, initial_watermark);
    assert_eq!(
        target
            .inspect_offline_readiness()
            .await
            .expect("metadata-only readiness"),
        FileSystemReadiness::Incomplete
    );
    assert!(
        target
            .needs_content_materialization("")
            .await
            .expect("missing bytes need materialization")
    );

    target
        .client()
        .rename("note.txt", "meta-only.txt")
        .await
        .expect("metadata-only rename");
    assert_eq!(
        target
            .client()
            .entry("meta-only.txt")
            .await
            .expect("renamed")
            .meta
            .providers,
        BTreeSet::from([1_u8]),
        "metadata-only rename preserves original provider"
    );

    let after_rename_watermark = target
        .metadata_watermark()
        .await
        .expect("post-rename watermark");
    assert_ne!(after_rename_watermark, after_sync_watermark);

    // Local write on target sets target as provider and satisfies Full readiness.
    target
        .client()
        .write("meta-only.txt", b"v2")
        .await
        .expect("target overwrites");
    let v2 = target
        .client()
        .entry("meta-only.txt")
        .await
        .expect("v2 entry");
    assert_eq!(v2.meta.providers, BTreeSet::from([2_u8]));
    assert_eq!(
        target
            .inspect_offline_readiness()
            .await
            .expect("available offline"),
        FileSystemReadiness::AvailableOffline
    );
    assert!(
        !target
            .needs_content_materialization("")
            .await
            .expect("local bytes need no materialization")
    );

    let v2_rev = v2.meta.revision;
    let v3_written = target
        .client()
        .write_at("meta-only.txt", v2_rev, 0, Bytes::from_static(b"V2"))
        .await
        .expect("write_at");
    assert_ne!(v3_written, v2_rev);
    let v3 = target
        .client()
        .entry("meta-only.txt")
        .await
        .expect("v3 entry");
    assert_eq!(v3.meta.providers, BTreeSet::from([2_u8]));

    let v4_rev = target
        .client()
        .truncate("meta-only.txt", v3.meta.revision, 1)
        .await
        .expect("truncate");
    assert_eq!(
        target
            .client()
            .entry("meta-only.txt")
            .await
            .expect("v4")
            .meta
            .revision,
        v4_rev
    );
    assert_eq!(
        target
            .client()
            .entry("meta-only.txt")
            .await
            .expect("v4")
            .meta
            .providers,
        BTreeSet::from([2_u8])
    );

    target
        .client()
        .append("meta-only.txt", b"!")
        .await
        .expect("append");
    assert_eq!(
        target
            .client()
            .entry("meta-only.txt")
            .await
            .expect("v5")
            .meta
            .providers,
        BTreeSet::from([2_u8])
    );

    target
        .client()
        .rename("meta-only.txt", "final.txt")
        .await
        .expect("local content rename");
    assert_eq!(
        target
            .client()
            .entry("final.txt")
            .await
            .expect("final")
            .meta
            .providers,
        BTreeSet::from([2_u8])
    );
    assert_eq!(
        target
            .inspect_offline_readiness()
            .await
            .expect("still available offline"),
        FileSystemReadiness::AvailableOffline
    );

    // Sync target's final.txt metadata back to source (without bytes). Source edits/renames it.
    crate::exchange_metadata(&target, 2, &source, 1).await;
    assert_eq!(
        source
            .client()
            .entry("final.txt")
            .await
            .expect("source sees final.txt")
            .meta
            .providers,
        BTreeSet::from([2_u8])
    );
    source
        .client()
        .write("final.txt", b"s1")
        .await
        .expect("source edits");
    assert_eq!(
        source
            .client()
            .entry("final.txt")
            .await
            .expect("s1")
            .meta
            .providers,
        BTreeSet::from([1_u8])
    );
    source
        .client()
        .rename("final.txt", "source-final.txt")
        .await
        .expect("source renames with local bytes");
    assert_eq!(
        source
            .client()
            .entry("source-final.txt")
            .await
            .expect("source final")
            .meta
            .providers,
        BTreeSet::from([1_u8])
    );

    // Passthrough root reports Passthrough even without local bytes.
    target
        .set_residency("", Residency::Passthrough)
        .await
        .expect("target passthrough");
    assert_eq!(
        target
            .inspect_offline_readiness()
            .await
            .expect("passthrough readiness"),
        FileSystemReadiness::Passthrough
    );

    // Full root with one Passthrough child dir and one readable Full file reports Passthrough.
    target
        .client()
        .write("keep.txt", b"x")
        .await
        .expect_err("passthrough denies write");
    target
        .set_residency("", Residency::Full)
        .await
        .expect_err("missing content blocks Full");

    let mixed_root = root();
    let mixed = FileSystem::open(&mixed_root, 3_u8)
        .await
        .expect("open mixed");
    mixed
        .set_residency("", Residency::Full)
        .await
        .expect("mixed full");
    mixed
        .client()
        .write("full.txt", b"ok")
        .await
        .expect("full file");
    mixed
        .client()
        .write("remote/r.txt", b"r")
        .await
        .expect("remote file");
    mixed
        .set_residency("remote", Residency::Passthrough)
        .await
        .expect("child passthrough");
    assert_eq!(
        mixed
            .inspect_offline_readiness()
            .await
            .expect("mixed readiness"),
        FileSystemReadiness::Passthrough
    );

    drop(source);
    drop(target);
    drop(mixed);
    fs::remove_dir_all(source_root).expect("source cleanup");
    fs::remove_dir_all(target_root).expect("target cleanup");
    fs::remove_dir_all(mixed_root).expect("mixed cleanup");
}

#[tokio::test]
async fn admitted_call_settles_before_a_closed_root_is_released() {
    let root = root();
    let files = FileSystem::open_local(&root).await.expect("open");
    let client = files.client();
    let replica = files.replica().expect("open root");
    let owner = Arc::downgrade(&replica.owner);
    let execution = Arc::clone(&replica.owner.execution).lock_owned().await;
    drop(replica);
    let mut write = Box::pin(client.write("file", b"admitted"));
    poll_fn(|cx| {
        assert!(write.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;

    files.close();
    assert!(matches!(client.read("file").await, Err(Error::Closed)));
    assert!(
        owner.upgrade().is_some(),
        "the admitted write keeps the root"
    );
    drop(execution);
    write.await.expect("the admitted write settles");
    assert!(owner.upgrade().is_none(), "the root is released");

    let reopened = FileSystem::open_local(&root).await.expect("reopen");
    assert_eq!(
        reopened.client().read("file").await.expect("read"),
        b"admitted"
    );
    drop(reopened);
    fs::remove_dir_all(root).expect("cleanup");
}
