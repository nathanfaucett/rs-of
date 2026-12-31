#![cfg(feature = "shared-stage")]

use std::{
    env, fs,
    sync::{Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

static TEST_LOCK: Mutex<()> = Mutex::new(());

use btree_redb::{SharedHost, internal};
use futures::executor::block_on;
use history::{NativeSyncStageFactory, SyncStage, SyncStageFactory};

#[test]
#[allow(
    clippy::significant_drop_tightening,
    reason = "commit consumes and releases the writer"
)]
fn shared_stages_store_ordered_records_in_the_host_only() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    block_on(async {
        let path = env::temp_dir().join(format!("shared-stage-{}", uuid::Uuid::now_v7()));
        let host = SharedHost::create(&path).expect("host");
        let factory = NativeSyncStageFactory::shared(
            internal::namespace(&host, "sql:resource").expect("namespace"),
        );
        let mut stage = factory.create().await.expect("stage");
        stage.append(b"first".to_vec()).await.expect("first record");
        stage
            .append(b"second".to_vec())
            .await
            .expect("second record");
        stage.finish().await.expect("finish");
        assert!(stage.append(vec![]).await.is_err());
        assert_eq!(
            stage.next_record().await.expect("first"),
            Some(b"first".to_vec())
        );
        assert_eq!(
            stage.next_record().await.expect("second"),
            Some(b"second".to_vec())
        );
        assert_eq!(stage.next_record().await.expect("end"), None);
        let mut stages = Vec::new();
        for _ in 1..128 {
            stages.push(factory.create().await.expect("available shared stage slot"));
        }
        factory.create().await.expect_err("the stage limit is full");
        let writer = internal::namespace(&host, "writer")
            .expect("writer namespace")
            .database();
        let transaction = writer.transaction().await.expect("writer transaction");
        transaction
            .create_table::<u64, u64>("write")
            .expect("force physical writer");
        transaction
            .commit_checked(|| async {
                drop(stage);
                factory
                    .create()
                    .await
                    .expect_err("queued cleanup keeps its slot");
                Ok::<(), ()>(())
            })
            .await
            .expect("commit writer")
            .expect("drop did not wait for writer");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if factory.create().await.is_ok() {
                break;
            }
            assert!(Instant::now() < deadline, "cleanup released its slot");
            thread::sleep(Duration::from_millis(10));
        }
        drop(stages);
        drop(factory);
        drop(host);
        fs::remove_file(path).expect("remove single host file");
    });
}

#[test]
fn shared_stage_batches_writes_and_skips_commit_when_dropped_unflushed() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    block_on(async {
        let path = env::temp_dir().join(format!("shared-stage-batch-{}", uuid::Uuid::now_v7()));
        let host = SharedHost::create(&path).expect("host");
        let namespace = internal::namespace(&host, "sql:batch").expect("namespace");
        let before_rev = namespace.database().change_revision();
        let factory = NativeSyncStageFactory::shared(namespace.clone());

        let mut unused = factory.create().await.expect("unused stage");
        unused.append(vec![1; 16]).await.expect("buffered only");
        drop(unused);
        assert_eq!(namespace.database().change_revision(), before_rev);

        let mut stage = factory.create().await.expect("batched stage");
        let mut expected = Vec::new();
        for index in 0u32..150 {
            let record = index.to_be_bytes().to_vec();
            expected.push(record.clone());
            stage.append(record).await.expect("append small");
        }
        let large = vec![0xAB; 300 * 1024];
        expected.push(large.clone());
        stage.append(large).await.expect("append large");
        stage.finish().await.expect("finish");

        let commits = namespace.database().change_revision() - before_rev;
        assert!(
            commits <= 4,
            "expected batched commits <= 4 for 150 small + 1 large record, got {commits}"
        );

        let mut actual = Vec::new();
        while let Some(record) = stage.next_record().await.expect("next record") {
            actual.push(record);
        }
        assert_eq!(actual, expected);

        drop(stage);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let mut probe = Vec::new();
            let mut ok = true;
            for _ in 0..128 {
                if let Ok(slot) = factory.create().await {
                    probe.push(slot);
                } else {
                    ok = false;
                    break;
                }
            }
            drop(probe);
            if ok {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "batched cleanup released its slot"
            );
            thread::sleep(Duration::from_millis(10));
        }
        drop(factory);
        drop(host);
        fs::remove_file(path).expect("remove batch host file");
    });
}
