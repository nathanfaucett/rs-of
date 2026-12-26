use std::{io::ErrorKind, time::Duration};

use bytes::Bytes;
use file_system::{ContentAdapter, ContentRevision, Error};
use object_store::{ObjectStoreExt, aws::AmazonS3Builder, path::Path};
use uuid::Uuid;

use file_system_s3::S3ContentAdapter;

#[tokio::test]
#[ignore = "requires a disposable S3-compatible bucket configured through AWS environment variables"]
async fn stores_distinct_revisions_and_retries_without_replacing_content() {
    let scope = Uuid::now_v7().to_string();
    let store = AmazonS3Builder::from_env().build().expect("configure S3");
    let adapter = S3ContentAdapter::new(store.clone(), &scope, 6, Duration::from_secs(5))
        .expect("configure adapter");
    let first = ContentRevision {
        file_id: Uuid::now_v7(),
        revision: Uuid::now_v7(),
        digest: [0; 32],
    };
    let second = ContentRevision {
        revision: Uuid::now_v7(),
        ..first
    };
    for (revision, data) in [(first, "first"), (second, "second"), (first, "first")] {
        adapter
            .publish(revision, Bytes::from_static(data.as_bytes()))
            .await
            .expect("publish");
    }
    assert!(matches!(
        adapter.publish(first, Bytes::from_static(b"wrong")).await,
        Err(Error::ContentIntegrity)
    ));
    assert!(matches!(
        adapter
            .publish(second, Bytes::from_static(b"too big"))
            .await,
        Err(Error::ContentTooLarge)
    ));
    assert!(matches!(
        adapter.fetch(second, 5).await,
        Err(Error::ContentTooLarge)
    ));
    assert_eq!(adapter.fetch(first, 6).await.expect("first"), "first");
    assert_eq!(adapter.fetch(second, 6).await.expect("second"), "second");
    for revision in [first, second] {
        let key = Path::from(format!(
            "{scope}/{}/{}",
            revision.file_id, revision.revision
        ));
        store.delete(&key).await.expect("delete test object");
    }
}

#[tokio::test]
#[ignore = "requires a disposable S3-compatible bucket configured through AWS environment variables"]
async fn reopened_filesystem_fetches_current_revision_and_rejects_corrupt_content() {
    use file_system::{FileSystem, OperationControl, Residency};

    let root = tempfile::tempdir().expect("replica directory");
    let fs = FileSystem::open(root.path(), 1_u8)
        .await
        .expect("open replica");
    fs.set_residency("", Residency::Full)
        .await
        .expect("full residency");
    let entry = fs.write("document", b"correct").await.expect("write");
    let revision = entry.meta.revision;
    let scope = Uuid::now_v7().to_string();
    let store = AmazonS3Builder::from_env().build().expect("configure S3");
    let adapter = S3ContentAdapter::new(store.clone(), &scope, 7, Duration::from_secs(5))
        .expect("configure adapter");
    let key = Path::from(format!("{scope}/{}/{revision}", entry.meta.file_id));
    let control = OperationControl::new(|_, _| Box::pin(async { true }));

    fs.publish_content("document", revision, &adapter, 7, &control, 2)
        .await
        .expect("publish");
    assert_eq!(
        store
            .get(&key)
            .await
            .expect("object")
            .bytes()
            .await
            .expect("bytes"),
        "correct"
    );
    fs.set_residency("", Residency::Passthrough)
        .await
        .expect("evict local bytes before closing");
    drop(fs);

    let fs = FileSystem::open_existing_with_residency(root.path(), 1_u8, Residency::Full)
        .await
        .expect("reopen persisted metadata");
    assert_eq!(
        fs.revision("document").await.expect("retained revision"),
        revision
    );
    fs.fetch_content("document", revision, &adapter, 7, &control, 2)
        .await
        .expect("restore exactly the retained revision from S3");
    assert_eq!(
        fs.read("document").await.expect("restored bytes"),
        b"correct"
    );

    store
        .put(&key, Bytes::from_static(b"corrupt").into())
        .await
        .expect("inject corruption");
    assert!(matches!(
        fs.fetch_content("document", revision, &adapter, 7, &control, 2)
            .await,
        Err(Error::ContentIntegrity)
    ));
    assert_eq!(
        fs.read("document").await.expect("retained content"),
        b"correct"
    );
    assert_eq!(
        fs.revision("document").await.expect("retained revision"),
        revision
    );
    store.delete(&key).await.expect("delete test object");
}

#[tokio::test]
#[ignore = "requires the fault-injecting Moto fixture"]
async fn interrupted_puts_and_gets_are_safe_to_retry() {
    use object_store::RetryConfig;

    let store = AmazonS3Builder::from_env()
        .with_retry(RetryConfig {
            max_retries: 0,
            ..RetryConfig::default()
        })
        .build()
        .expect("configure S3");
    let revision = ContentRevision {
        file_id: Uuid::now_v7(),
        revision: Uuid::now_v7(),
        digest: [0; 32],
    };
    let data = Bytes::from_static(b"content");
    for fault in ["abort-put", "lose-put-response", "abort-get", "stall-get"] {
        let scope = format!("{fault}/{}", Uuid::now_v7());
        let key = Path::from(format!(
            "{scope}/{}/{}",
            revision.file_id, revision.revision
        ));
        let adapter = S3ContentAdapter::new(store.clone(), &scope, 7, Duration::from_millis(700))
            .expect("configure adapter");
        let first = adapter.publish(revision, data.clone()).await;
        match fault {
            "abort-put" => {
                assert!(matches!(first, Err(Error::ContentUnavailable)));
                assert!(matches!(
                    store.head(&key).await,
                    Err(object_store::Error::NotFound { .. })
                ));
            }
            "lose-put-response" => {
                assert_timeout(first.expect_err("upload timed out"));
                store
                    .head(&key)
                    .await
                    .expect("provider committed complete object");
            }
            _ => first.expect("first upload"),
        }
        if matches!(fault, "abort-put" | "lose-put-response") {
            adapter
                .publish(revision, data.clone())
                .await
                .expect("retry upload");
        }

        match fault {
            "abort-get" => assert!(matches!(
                adapter.fetch(revision, 7).await,
                Err(Error::ContentUnavailable)
            )),
            "stall-get" => assert_timeout(
                adapter
                    .fetch(revision, 7)
                    .await
                    .expect_err("download timed out"),
            ),
            _ => {}
        }
        assert_eq!(adapter.fetch(revision, 7).await.expect("retry fetch"), data);
        store.delete(&key).await.expect("delete test object");
    }
}

fn assert_timeout(error: Error) {
    assert!(matches!(error, Error::Io(e) if e.kind() == ErrorKind::TimedOut));
}
