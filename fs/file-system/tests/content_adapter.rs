mod common;

use std::{collections::HashMap, env, fs, path::PathBuf, sync::Mutex};

use bytes::Bytes;
use file_system::{
    ContentAdapter, ContentRevision, Error, FileFuture, FileSystem, Residency, SyncError,
};
use uuid::Uuid;

#[derive(Default)]
struct Objects(Mutex<HashMap<(Uuid, Uuid), Bytes>>);

impl ContentAdapter for Objects {
    fn publish(
        &self,
        revision: ContentRevision,
        bytes: Bytes,
    ) -> FileFuture<'_, Result<(), Error>> {
        Box::pin(async move {
            self.0
                .lock()
                .expect("objects")
                .insert((revision.file_id, revision.revision), bytes);
            Ok(())
        })
    }

    fn fetch(
        &self,
        revision: ContentRevision,
        max_bytes: usize,
    ) -> FileFuture<'_, Result<Bytes, Error>> {
        Box::pin(async move {
            let bytes = self
                .0
                .lock()
                .expect("objects")
                .get(&(revision.file_id, revision.revision))
                .cloned()
                .ok_or(Error::ContentUnavailable)?;
            if bytes.len() > max_bytes {
                return Err(Error::ContentTooLarge);
            }
            Ok(bytes)
        })
    }
}

struct Root(PathBuf);

impl Root {
    fn new() -> Self {
        Self(env::temp_dir().join(format!("offs-adapter-{}", Uuid::now_v7())))
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn publishes_each_revision_at_its_own_address() {
    let root = Root::new();
    let source = FileSystem::open(&root.0, 1_u8).await.expect("open");
    source
        .set_residency("", Residency::Full)
        .await
        .expect("full");
    let objects = Objects::default();
    for bytes in [b"first".as_slice(), b"second"] {
        let entry = source.client().write("file", bytes).await.expect("write");
        source
            .publish_content(
                "file",
                entry.meta.revision,
                &objects,
                6,
                &common::allow_all(),
                2,
            )
            .await
            .expect("publish");
        assert_eq!(
            objects
                .0
                .lock()
                .expect("objects")
                .get(&(entry.meta.file_id, entry.meta.revision))
                .expect("revision object"),
            bytes
        );
    }
    assert_eq!(objects.0.lock().expect("objects").len(), 2);
}

#[tokio::test]
#[allow(clippy::too_many_lines, reason = "one scenario")]
async fn fetch_checks_content_before_retaining_it_without_changing_residency() {
    let source_root = Root::new();
    let target_root = Root::new();
    let source = FileSystem::open(&source_root.0, 1_u8)
        .await
        .expect("open source");
    let target = FileSystem::open(&target_root.0, 2_u8)
        .await
        .expect("open target");
    source
        .set_residency("", Residency::Full)
        .await
        .expect("full");
    let entry = source
        .client()
        .write("file", b"correct")
        .await
        .expect("write");
    common::exchange_metadata(&source, 1, &target, 2).await;
    let revision = entry.meta.revision;
    let key = (entry.meta.file_id, revision);
    let objects = Objects::default();
    let control = common::allow_all();

    assert_eq!(
        target
            .client()
            .revision("file")
            .await
            .expect("synced revision"),
        revision
    );
    assert!(
        !target
            .client()
            .has_content("file")
            .await
            .expect("check content")
    );
    objects
        .0
        .lock()
        .expect("objects")
        .insert(key, Bytes::from_static(b"corrupt"));
    assert!(matches!(
        target
            .fetch_content("file", revision, &objects, 7, &control, 1)
            .await
            .as_ref()
            .map_err(SyncError::cause),
        Err(Error::ContentIntegrity)
    ));
    assert!(
        !target
            .client()
            .has_content("file")
            .await
            .expect("check content")
    );

    source
        .publish_content("file", revision, &objects, 7, &control, 2)
        .await
        .expect("publish");
    assert!(matches!(
        target
            .fetch_content("file", revision, &objects, 6, &control, 1)
            .await
            .as_ref()
            .map_err(SyncError::cause),
        Err(Error::ContentTooLarge)
    ));
    target
        .fetch_content("file", revision, &objects, 7, &control, 1)
        .await
        .expect("fetch");
    assert_eq!(
        target.residency("file").expect("residency"),
        Residency::Passthrough
    );
    assert_eq!(
        target.client().read("file").await.expect("retained bytes"),
        b"correct"
    );

    objects
        .0
        .lock()
        .expect("objects")
        .insert(key, Bytes::from_static(b"corrupt"));
    assert!(matches!(
        target
            .fetch_content("file", revision, &objects, 7, &control, 1)
            .await
            .as_ref()
            .map_err(SyncError::cause),
        Err(Error::ContentIntegrity)
    ));
    assert_eq!(
        target.client().read("file").await.expect("unchanged bytes"),
        b"correct"
    );
    assert_eq!(
        target
            .client()
            .revision("file")
            .await
            .expect("unchanged revision"),
        revision
    );
}
