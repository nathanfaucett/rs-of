//! One suite of client semantics for every kind of File System.
//! Native-only coverage uses a multi-task Tokio runtime and temporary local storage.

#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    unused_crate_dependencies,
    reason = "scenario tests unwrap every step"
)]

mod remote;

use std::{
    env,
    fmt::Debug,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use bytes::Bytes;
use file_system::{
    Entry, Error, ErrorKind, FileHandle, FileKind, FileSystem, MAX_SCAN_LIMIT, OpenRequest,
    Residency,
};
use futures_util::StreamExt as _;
use remote::{Partition, Remote};
use uuid::Uuid;

/// An open File System under test. `far` is the owner side of a remote File System.
struct Subject {
    files: FileSystem<String>,
    far: Option<FileSystem<String>>,
    partition: Partition,
    root: Option<PathBuf>,
}

impl Subject {
    async fn all() -> Vec<(&'static str, Self)> {
        let persistent = root();
        let remote = root();
        let files = FileSystem::open(&persistent, "peer".to_owned())
            .await
            .unwrap();
        files.set_residency("", Residency::Full).await.unwrap();
        let far = FileSystem::open_local(&remote).await.unwrap();
        let partition = Partition::default();
        let adapter = Remote {
            client: far.client(),
            partition: Arc::clone(&partition),
        };
        vec![
            (
                "persistent",
                Self {
                    files,
                    far: None,
                    partition: Partition::default(),
                    root: Some(persistent),
                },
            ),
            (
                "in-memory",
                Self {
                    files: FileSystem::in_memory(),
                    far: None,
                    partition: Partition::default(),
                    root: None,
                },
            ),
            (
                "remote",
                Self {
                    files: FileSystem::connect(Arc::new(adapter)),
                    far: Some(far),
                    partition,
                    root: Some(remote),
                },
            ),
        ]
    }

    /// Content files that the owner stores, if it stores them on disk.
    fn stored(&self) -> Option<Vec<PathBuf>> {
        self.root.as_deref().map(|root| stored(&root.join(".data")))
    }

    fn remove(self) {
        self.files.close();
        drop((self.files, self.far));
        if let Some(root) = self.root {
            fs::remove_dir_all(root).unwrap();
        }
    }
}

fn root() -> PathBuf {
    env::temp_dir().join(format!("offs-conformance-{}", Uuid::now_v7()))
}

fn stored(path: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(path).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(stored(&path));
        } else {
            files.push(path);
        }
    }
    files.sort();
    files
}

fn paths(entries: &[Entry<String>]) -> Vec<&str> {
    entries.iter().map(|entry| entry.path.as_str()).collect()
}

fn kind<T: Debug>(result: Result<T, Error>) -> ErrorKind {
    result.expect_err("operation fails").kind()
}

#[tokio::test]
async fn clients_share_committed_state() {
    for (name, subject) in Subject::all().await {
        let first = subject.files.client();
        let second = subject.files.client();
        let written = first.write("a/b/note", b"hello").await.unwrap();
        assert_eq!(second.read("a/b/note").await.unwrap(), b"hello", "{name}");
        assert_eq!(second.entry("a/b/note").await.unwrap(), written, "{name}");
        assert!(second.is_directory("a/b").await.unwrap(), "{name}");
        drop(first);
        assert_eq!(
            second.local_content_len("a/b/note").await.unwrap(),
            5,
            "{name}"
        );
        drop(second);
        assert_eq!(
            subject.files.client().read("a/b/note").await.unwrap(),
            b"hello",
            "{name}"
        );
        subject.remove();
    }
}

#[tokio::test]
async fn path_operations_have_one_meaning() {
    for (name, subject) in Subject::all().await {
        let files = subject.files.client();
        files.create_dir("docs").await.unwrap();
        let created = files.create_file("docs/a").await.unwrap();
        let written = files
            .write_at("docs/a", created.meta.revision, 2, Bytes::from_static(b"x"))
            .await
            .unwrap();
        assert_eq!(files.read("docs/a").await.unwrap(), b"\0\0x", "{name}");
        let truncated = files.truncate("docs/a", written, 1).await.unwrap();
        assert_eq!(files.revision("docs/a").await.unwrap(), truncated, "{name}");
        files.append("docs/a", b"end").await.unwrap();
        assert_eq!(files.read("docs/a").await.unwrap(), b"\0end", "{name}");

        files.write("docs/b", b"b").await.unwrap();
        files.write("docs/c", b"c").await.unwrap();
        assert_eq!(
            paths(&files.list("docs").await.unwrap()),
            ["docs/a", "docs/b", "docs/c"],
            "{name}"
        );
        let page = files.scan("docs", None, 2).await.unwrap();
        assert_eq!(paths(&page.entries), ["docs/a", "docs/b"], "{name}");
        let rest = files.scan("docs", page.next.as_deref(), 2).await.unwrap();
        assert_eq!(paths(&rest.entries), ["docs/c"], "{name}");
        assert_eq!(rest.next, None, "{name}");

        files.rename("docs", "moved").await.unwrap();
        assert!(!files.has_content("docs/b").await.unwrap(), "{name}");
        assert!(files.has_content("moved/b").await.unwrap(), "{name}");
        files.delete("moved/b").await.unwrap();
        files.retire_file("moved/c").await.unwrap();
        assert_eq!(
            paths(&files.list("moved").await.unwrap()),
            ["moved/a"],
            "{name}"
        );

        let mut stream = files.stream("moved/a", 3).await.unwrap();
        let mut streamed = Vec::new();
        while let Some(chunk) = stream.next().await {
            streamed.extend_from_slice(&chunk.unwrap());
        }
        assert_eq!(streamed, b"\0end", "{name}");
        subject.remove();
    }
}

#[tokio::test]
async fn failures_have_one_category() {
    for (name, subject) in Subject::all().await {
        let files = subject.files.client();
        let old = files.write("dir/file", b"1").await.unwrap().meta.revision;
        files.write("dir/file", b"2").await.unwrap();
        files.retire_file("dir/gone").await.unwrap();
        for (result, expected) in [
            (kind(files.read("absent").await), ErrorKind::Rejected),
            (kind(files.read("dir").await), ErrorKind::Rejected),
            (kind(files.delete("dir").await), ErrorKind::Rejected),
            (
                kind(files.create_file("dir/file").await),
                ErrorKind::Rejected,
            ),
            (
                kind(files.truncate("dir/file", old, 0).await),
                ErrorKind::Rejected,
            ),
            (
                kind(files.write("dir/gone", b"again").await),
                ErrorKind::Denied,
            ),
            (
                kind(files.write("../escape", b"").await),
                ErrorKind::Validation,
            ),
            (
                kind(files.scan("dir", None, MAX_SCAN_LIMIT + 1).await),
                ErrorKind::LimitExceeded,
            ),
        ] {
            assert_eq!(result, expected, "{name}");
        }
        subject.remove();
    }
}

#[tokio::test]
async fn close_ends_every_handle() {
    for (name, subject) in Subject::all().await {
        let clone = subject.files.clone();
        let files = subject.files.client();
        files.write("file", b"kept").await.unwrap();
        let mut open = files
            .open_handle(OpenRequest {
                path: "file".into(),
                revision: None,
            })
            .await
            .unwrap();
        let mut stream = files.stream("file", 1).await.unwrap();
        let mut staged = files.transaction().await.unwrap();
        staged.write("staged", b"lost").await.unwrap();
        let abandoned = files.transaction().await.unwrap();

        subject.files.close();
        subject.files.close();

        assert!(
            matches!(files.read("file").await, Err(Error::Closed)),
            "{name}"
        );
        assert!(
            matches!(
                clone.client().write("file", b"late").await,
                Err(Error::Closed)
            ),
            "{name}"
        );
        assert!(matches!(clone.residency(""), Err(Error::Closed)), "{name}");
        assert!(
            matches!(open.read(0, 1).await, Err(Error::Closed)),
            "{name}"
        );
        assert!(
            matches!(stream.next().await, Some(Err(Error::Closed))),
            "{name}"
        );
        assert!(
            matches!(staged.read("file").await, Err(Error::Closed)),
            "{name}"
        );
        assert!(
            matches!(staged.commit().await, Err(Error::Closed)),
            "{name}"
        );
        assert!(
            matches!(files.transaction().await, Err(Error::Closed)),
            "{name}"
        );
        drop(abandoned);
        subject.remove();
    }
}

#[tokio::test]
async fn open_handle_reads_one_revision() {
    for (name, subject) in Subject::all().await {
        let files = subject.files.client();
        let entry = files.write("file", b"content").await.unwrap();
        let mut open = files
            .open_handle(OpenRequest {
                path: "file".into(),
                revision: Some(entry.meta.revision),
            })
            .await
            .unwrap();
        let data = open.read(3, 2).await.unwrap();
        assert_eq!(*data, *b"te", "{name}");
        open.close().await.unwrap();
        assert!(
            matches!(
                files
                    .open_handle(OpenRequest {
                        path: "file".into(),
                        revision: Some(Uuid::now_v7()),
                    })
                    .await,
                Err(Error::StaleRevision)
            ),
            "{name}"
        );
        subject.remove();
    }
}

#[tokio::test]
async fn transaction_commits_together_and_reads_its_writes() {
    for (name, subject) in Subject::all().await {
        let files = subject.files.client();
        files.write("old/file", b"old").await.unwrap();
        files.write("old/drop", b"drop").await.unwrap();
        files.write("old/burn", b"burn").await.unwrap();

        let mut transaction = files.transaction().await.unwrap();
        transaction.create_dir("empty").await.unwrap();
        let created = transaction.create_file("new/file").await.unwrap();
        let revision = transaction
            .write_at(
                "new/file",
                created.meta.revision,
                0,
                Bytes::from_static(b"abcdef"),
            )
            .await
            .unwrap();
        transaction.truncate("new/file", revision, 3).await.unwrap();
        transaction.append("new/file", b"!").await.unwrap();
        transaction.write("old/file", b"first").await.unwrap();
        transaction.write("old/file", b"second").await.unwrap();
        transaction.delete("old/drop").await.unwrap();
        transaction.retire_file("old/burn").await.unwrap();
        transaction.rename("old", "moved").await.unwrap();
        transaction.write("moved/file", b"third").await.unwrap();

        assert_eq!(
            transaction.read("new/file").await.unwrap(),
            b"abc!",
            "{name}"
        );
        assert_eq!(
            transaction.read("moved/file").await.unwrap(),
            b"third",
            "{name}"
        );
        assert!(
            !transaction.has_content("old/file").await.unwrap(),
            "{name}"
        );
        assert_eq!(
            paths(&transaction.list("").await.unwrap()),
            ["empty", "moved", "new"],
            "{name}"
        );
        assert_eq!(
            paths(&transaction.scan("moved", None, 10).await.unwrap().entries),
            ["moved/file"],
            "{name}"
        );
        let staged = transaction.entry("moved/file").await.unwrap();

        assert_eq!(files.read("old/file").await.unwrap(), b"old", "{name}");
        assert_eq!(
            paths(&files.list("").await.unwrap()),
            ["old"],
            "{name}: staged writes stay private"
        );

        transaction.commit().await.unwrap();
        assert_eq!(files.entry("moved/file").await.unwrap(), staged, "{name}");
        assert_eq!(files.read("moved/file").await.unwrap(), b"third", "{name}");
        assert_eq!(files.read("new/file").await.unwrap(), b"abc!", "{name}");
        assert_eq!(
            paths(&files.list("").await.unwrap()),
            ["empty", "moved", "new"],
            "{name}"
        );
        assert_eq!(
            paths(&files.list("moved").await.unwrap()),
            ["moved/file"],
            "{name}"
        );
        assert_eq!(
            kind(files.write("old/burn", b"again").await),
            ErrorKind::Denied,
            "{name}"
        );
        files.write("moved/file", b"later").await.unwrap();
        files.rename("moved", "old").await.unwrap();
        assert_eq!(files.read("old/file").await.unwrap(), b"later", "{name}");
        subject.remove();
    }
}

#[tokio::test]
async fn transaction_rollback_removes_every_staged_mutation() {
    for (name, subject) in Subject::all().await {
        let files = subject.files.client();
        files.write("file", b"kept").await.unwrap();
        let before = subject.stored();

        let mut transaction = files.transaction().await.unwrap();
        transaction.write("file", b"staged").await.unwrap();
        transaction.write("other", b"staged").await.unwrap();
        transaction.rollback().await.unwrap();
        assert_eq!(subject.stored(), before, "{name}: rollback");

        let mut transaction = files.transaction().await.unwrap();
        transaction.write("file", b"staged").await.unwrap();
        drop(transaction);
        assert_eq!(subject.stored(), before, "{name}: drop");

        let mut stale = files.transaction().await.unwrap();
        stale.write("file", b"staged").await.unwrap();
        files.create_dir("winner").await.unwrap();
        assert!(
            matches!(stale.commit().await, Err(Error::StaleRevision)),
            "{name}"
        );
        assert_eq!(subject.stored(), before, "{name}: failed commit");

        assert_eq!(files.read("file").await.unwrap(), b"kept", "{name}");
        assert_eq!(
            paths(&files.list("").await.unwrap()),
            ["file", "winner"],
            "{name}"
        );
        subject.remove();
    }
}

#[tokio::test]
async fn failed_operation_keeps_earlier_operations() {
    for (name, subject) in Subject::all().await {
        let files = subject.files.client();
        files.write("dir/file", b"kept").await.unwrap();
        let mut transaction = files.transaction().await.unwrap();
        transaction.write("first", b"1").await.unwrap();
        assert_eq!(
            kind(transaction.write("dir/file/child", b"2").await),
            ErrorKind::Rejected,
            "{name}"
        );
        assert_eq!(
            kind(transaction.delete("dir").await),
            ErrorKind::Rejected,
            "{name}"
        );
        transaction.write("second", b"3").await.unwrap();
        transaction.commit().await.unwrap();
        assert_eq!(
            paths(&files.list("").await.unwrap()),
            ["dir", "first", "second"],
            "{name}"
        );
        subject.remove();
    }
}

#[tokio::test]
async fn open_transaction_does_not_block_other_writers() {
    for (name, subject) in Subject::all().await {
        let files = subject.files.client();
        files.write("file", b"1").await.unwrap();
        let mut first = files.transaction().await.unwrap();
        let mut second = files.transaction().await.unwrap();
        first.write("file", b"first").await.unwrap();
        second.write("file", b"second").await.unwrap();
        second.commit().await.unwrap();
        assert!(
            matches!(first.read("file").await, Err(Error::StaleRevision)),
            "{name}: reads stay on the pinned revision"
        );
        assert!(
            matches!(first.write("other", b"").await, Err(Error::StaleRevision)),
            "{name}"
        );
        assert!(
            matches!(first.commit().await, Err(Error::StaleRevision)),
            "{name}"
        );
        assert_eq!(files.read("file").await.unwrap(), b"second", "{name}");
        subject.remove();
    }
}

#[tokio::test]
async fn transaction_without_changes_commits() {
    for (name, subject) in Subject::all().await {
        let files = subject.files.client();
        let mut transaction = files.transaction().await.unwrap();
        assert!(!transaction.has_content("absent").await.unwrap(), "{name}");
        transaction.commit().await.unwrap();
        subject.remove();
    }
}

#[tokio::test]
async fn deadline_limits_remote_waits_only() {
    for (name, subject) in Subject::all().await {
        let files = subject.files.client();
        files.write("file", b"before").await.unwrap();
        subject.partition.store(true, Ordering::SeqCst);
        let limited = files.clone().with_deadline(Duration::from_millis(20));
        let written = limited.write("file", b"after").await;
        let read = limited.read("file").await;
        if let Some(far) = &subject.far {
            assert!(matches!(written, Err(Error::Timeout)), "{name}");
            assert_eq!(written.unwrap_err().kind(), ErrorKind::Timeout, "{name}");
            assert!(matches!(read, Err(Error::Timeout)), "{name}");
            // The far side applied the write that timed out.
            assert_eq!(far.client().read("file").await.unwrap(), b"after");

            subject.partition.store(false, Ordering::SeqCst);
            let mut transaction = limited.transaction().await.unwrap();
            transaction.write("file", b"committed").await.unwrap();
            subject.partition.store(true, Ordering::SeqCst);
            assert!(matches!(transaction.commit().await, Err(Error::Timeout)));
            subject.partition.store(false, Ordering::SeqCst);
            assert_eq!(files.read("file").await.unwrap(), b"committed");
        } else {
            written.unwrap();
            assert_eq!(read.unwrap(), b"after", "{name}");
        }
        subject.remove();
    }
}

#[tokio::test]
async fn embedded_ignores_an_expired_deadline() {
    let files = FileSystem::in_memory();
    let client = files.client().with_deadline(Duration::ZERO);
    client.write("file", b"done").await.unwrap();
    assert_eq!(client.read("file").await.unwrap(), b"done");
}

#[tokio::test]
async fn local_control_is_unsupported_on_a_remote_file_system() {
    for (name, subject) in Subject::all().await {
        let files = &subject.files;
        let synchronizes = name == "persistent";
        let remote = subject.far.is_some();
        let sync = files.content_changes().await;
        assert_eq!(sync.is_ok(), synchronizes, "{name}");
        if let Err(error) = sync {
            assert_eq!(error.kind(), ErrorKind::Unsupported, "{name}");
            assert!(!error.is_retryable(), "{name}");
        }
        for result in [
            files.residency("").map(drop),
            files.set_residency("", Residency::Full).await,
            files.inspect_offline_readiness().await.map(drop),
            files.subscribe_metadata_changes().map(drop),
        ] {
            if remote {
                assert_eq!(kind(result), ErrorKind::Unsupported, "{name}");
            } else {
                result.unwrap();
            }
        }
        subject.remove();
    }
}

#[tokio::test]
async fn independent_open_survives_close() {
    let root = root();
    let first = FileSystem::open_local(&root).await.unwrap();
    first.client().write("file", b"shared").await.unwrap();
    let second = FileSystem::open_local(&root).await.unwrap();
    first.close();
    assert_eq!(second.client().read("file").await.unwrap(), b"shared");
    second.client().write("file", b"again").await.unwrap();
    second.close();
    let reopened = FileSystem::open_local(&root).await.unwrap();
    assert_eq!(reopened.client().read("file").await.unwrap(), b"again");
    drop(reopened);
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn removed_replica_rejects_operation_handles() {
    let root = root();
    let files = FileSystem::open(&root, "peer".to_owned()).await.unwrap();
    files.set_residency("", Residency::Full).await.unwrap();
    let client = files.client();
    client.write("file", b"data").await.unwrap();
    let mut transaction = client.transaction().await.unwrap();
    transaction.write("file", b"staged").await.unwrap();
    FileSystem::<String>::remove_replica(&root).await.unwrap();
    assert_eq!(kind(client.read("file").await), ErrorKind::Denied);
    assert_eq!(kind(client.write("file", b"late").await), ErrorKind::Denied);
    assert_eq!(kind(transaction.commit().await), ErrorKind::Denied);
    assert!(!root.exists());
}

#[tokio::test]
async fn commit_checks_residency_again() {
    let root = root();
    let files = FileSystem::open(&root, "peer".to_owned()).await.unwrap();
    files.set_residency("", Residency::Full).await.unwrap();
    let client = files.client();
    client.write("full/file", b"kept").await.unwrap();
    let mut transaction = client.transaction().await.unwrap();
    transaction.write("full/file", b"staged").await.unwrap();
    files
        .set_residency("full", Residency::Passthrough)
        .await
        .unwrap();
    assert!(matches!(
        transaction.commit().await,
        Err(Error::PassthroughWrite | Error::StaleRevision)
    ));
    assert_eq!(
        client.entry("full/file").await.unwrap().meta.kind,
        FileKind::File
    );
    drop((client, files));
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn commit_needs_every_staged_byte() {
    let root = root();
    let files = FileSystem::open_local(&root).await.unwrap();
    let client = files.client();
    client.write("file", b"kept").await.unwrap();
    let before = stored(&root.join(".data"));
    let mut transaction = client.transaction().await.unwrap();
    transaction.write("other", b"1").await.unwrap();
    transaction.write("file", b"lost").await.unwrap();
    let staged: Vec<_> = stored(&root.join(".data"))
        .into_iter()
        .filter(|path| !before.contains(path))
        .collect();
    assert_eq!(staged.len(), 2);
    fs::remove_file(&staged[1]).unwrap();
    assert_eq!(kind(transaction.commit().await), ErrorKind::Storage);
    assert_eq!(client.read("file").await.unwrap(), b"kept");
    assert!(!client.has_content("other").await.unwrap());
    assert_eq!(stored(&root.join(".data")), before);
    drop((client, files));
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn commit_rejects_changed_staged_bytes() {
    let root = root();
    let files = FileSystem::open_local(&root).await.unwrap();
    let client = files.client();
    let mut transaction = client.transaction().await.unwrap();
    transaction.write("file", b"good").await.unwrap();
    let staged = stored(&root.join(".data"));
    fs::write(staged.first().expect("one staged revision"), b"evil").unwrap();
    assert!(matches!(
        transaction.commit().await,
        Err(Error::ContentIntegrity)
    ));
    assert!(!client.has_content("file").await.unwrap());
    assert!(stored(&root.join(".data")).is_empty());
    drop((client, files));
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn failed_delete_does_not_require_full_residency_at_commit() {
    let root = root();
    let files = FileSystem::open(&root, "peer".to_owned()).await.unwrap();
    files.set_residency("", Residency::Full).await.unwrap();
    let client = files.client();
    let mut transaction = client.transaction().await.unwrap();
    transaction.write("a", b"kept").await.unwrap();
    assert!(matches!(
        transaction.delete("b").await,
        Err(Error::NotFound)
    ));
    files
        .set_residency("b", Residency::Passthrough)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    assert_eq!(client.read("a").await.unwrap(), b"kept");
    drop((client, files));
    fs::remove_dir_all(root).unwrap();
}
