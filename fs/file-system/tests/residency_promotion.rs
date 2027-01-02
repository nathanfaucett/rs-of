mod common;

use std::{env, fs, time::Duration};

use common::{MemoryNetwork, allow_all, exchange_metadata};
use file_system::{
    Error, FileOperation, FileSystem, OperationControl, RemoteOperation, Residency, SyncError,
};
use tokio::time::timeout;
use uuid::Uuid;

#[tokio::test]
async fn promotes_nested_subtree_and_retries_without_a_provider() {
    let root = env::temp_dir().join(format!("file-system-{}", Uuid::now_v7()));
    let source = FileSystem::open(root.join("source"), 1_u8).await.unwrap();
    let replica = FileSystem::open(root.join("replica"), 2_u8).await.unwrap();
    source.set_residency("", Residency::Full).await.unwrap();
    source.client().create_dir("tree/empty").await.unwrap();
    let files = [
        ("tree/a", b"first".as_slice()),
        ("tree/nested/b", b"second".as_slice()),
    ];
    for (path, bytes) in files {
        source.client().write(path, bytes).await.unwrap();
    }
    source
        .client()
        .write("tree-neighbor/c", b"outside")
        .await
        .unwrap();
    Box::pin(exchange_metadata(&source, 1, &replica, 2)).await;

    let unreachable = MemoryNetwork::new(16);
    let _unrelated_peer = unreachable.transport(3);
    let offline = replica.file_sessions(unreachable.transport(2), allow_all());
    offline
        .set_residency("tree/empty", Residency::Full)
        .await
        .unwrap();
    assert!(matches!(
        offline
            .set_residency("tree", Residency::Full)
            .await
            .as_ref()
            .map_err(SyncError::cause),
        Err(Error::NoReachableProvider)
    ));
    assert_eq!(replica.residency("tree").unwrap(), Residency::Passthrough);

    let network = MemoryNetwork::new(16);
    let sender = source.file_sessions(network.transport(1), allow_all());
    let receiver = replica.file_sessions(network.transport(2), allow_all());
    tokio::select! {
        result = sender.run() => panic!("provider stopped: {result:?}"),
        result = timeout(Duration::from_secs(5), receiver.set_residency("tree", Residency::Full)) => result.unwrap().unwrap(),
    }
    assert_eq!(replica.residency("tree/nested").unwrap(), Residency::Full);
    for (path, bytes) in files {
        assert_eq!(replica.client().read(path).await.unwrap(), bytes);
    }
    assert!(
        !replica
            .client()
            .has_content("tree-neighbor/c")
            .await
            .unwrap()
    );
    offline
        .set_residency("tree", Residency::Full)
        .await
        .unwrap();
    receiver
        .set_residency("tree/nested/b", Residency::Passthrough)
        .await
        .unwrap();
    assert!(!replica.client().has_content("tree/nested/b").await.unwrap());
    assert_eq!(replica.residency("tree/nested").unwrap(), Residency::Full);
    tokio::select! {
        result = source.file_sessions(network.transport(1), allow_all()).run() => panic!("provider stopped: {result:?}"),
        result = timeout(Duration::from_secs(5), receiver.set_residency("tree/nested/b", Residency::Full)) => result.unwrap().unwrap(),
    }
    assert_eq!(
        replica.client().read("tree/nested/b").await.unwrap(),
        b"second"
    );
    fs::remove_dir_all(root).unwrap();
}

#[derive(Clone, Copy, Debug)]
enum Interruption {
    DenyPublish,
    FailRead,
    ChangeProvider,
    ChangeReplica,
}

#[tokio::test]
async fn interrupted_promotion_keeps_the_previous_rule() {
    for interruption in [
        Interruption::DenyPublish,
        Interruption::FailRead,
        Interruption::ChangeProvider,
        Interruption::ChangeReplica,
    ] {
        check_interruption(interruption).await;
    }
}

#[allow(clippy::too_many_lines, reason = "one scenario")]
async fn check_interruption(interruption: Interruption) {
    let root = env::temp_dir().join(format!("file-system-{}", Uuid::now_v7()));
    let source = FileSystem::open(root.join("source"), 1_u8).await.unwrap();
    let replica = FileSystem::open(root.join("replica"), 2_u8).await.unwrap();
    source.set_residency("", Residency::Full).await.unwrap();
    let first = source.client().write("tree/a", b"first").await.unwrap();
    let second = source.client().write("tree/b", b"second").await.unwrap();
    Box::pin(exchange_metadata(&source, 1, &replica, 2)).await;
    replica
        .set_residency("tree/local", Residency::Full)
        .await
        .unwrap();

    let requester_policy = OperationControl::new({
        let source = source.clone();
        move |_, operation| {
            let source = source.clone();
            Box::pin(async move {
                let RemoteOperation::PublishContent { file_id, .. } = operation else {
                    return true;
                };
                if matches!(interruption, Interruption::ChangeProvider)
                    && file_id == first.meta.file_id
                {
                    source
                        .client()
                        .write("tree/b", b"new revision")
                        .await
                        .unwrap();
                }
                !matches!(interruption, Interruption::DenyPublish) || file_id != second.meta.file_id
            })
        }
    });
    let updates = FileSystem::open(root.join("updates"), 3_u8).await.unwrap();
    updates.set_residency("", Residency::Full).await.unwrap();
    updates
        .client()
        .write("tree/local", b"concurrent entry")
        .await
        .unwrap();
    let provider_policy = OperationControl::new({
        let replica = replica.clone();
        move |_, operation| {
            let replica = replica.clone();
            let updates = updates.clone();
            Box::pin(async move {
                match operation {
                    RemoteOperation::Session {
                        operation: FileOperation::Read { .. },
                        path: Some(path),
                    } if path == "tree/b" && matches!(interruption, Interruption::FailRead) => {
                        false
                    }
                    RemoteOperation::Session {
                        operation: FileOperation::Close { .. },
                        path: Some(path),
                    } if path == "tree/b"
                        && matches!(interruption, Interruption::ChangeReplica) =>
                    {
                        Box::pin(exchange_metadata(&updates, 3, &replica, 2)).await;
                        true
                    }
                    _ => true,
                }
            })
        }
    });
    let network = MemoryNetwork::new(16);
    let sender = source.file_sessions(network.transport(1), provider_policy);
    let receiver = replica.file_sessions(network.transport(2), requester_policy);
    let result = tokio::select! {
        result = sender.run() => panic!("provider stopped: {result:?}"),
        result = timeout(Duration::from_secs(5), receiver.set_residency("tree", Residency::Full)) => result.unwrap(),
    };
    assert!(
        match interruption {
            Interruption::DenyPublish => matches!(
                result.as_ref().map_err(SyncError::cause),
                Err(Error::PermissionDenied)
            ),
            Interruption::FailRead | Interruption::ChangeProvider => matches!(
                result.as_ref().map_err(SyncError::cause),
                Err(Error::Offline)
            ),
            Interruption::ChangeReplica => matches!(
                result.as_ref().map_err(SyncError::cause),
                Err(Error::StaleRevision)
            ),
        },
        "{interruption:?}: {result:?}"
    );
    assert_eq!(replica.residency("tree").unwrap(), Residency::Passthrough);
    assert_eq!(replica.residency("tree/local").unwrap(), Residency::Full);
    assert_eq!(replica.client().entry("tree/a").await.unwrap(), first);
    assert_eq!(replica.client().entry("tree/b").await.unwrap(), second);
    assert_eq!(replica.client().read("tree/a").await.unwrap(), b"first");
    assert_eq!(
        replica.client().has_content("tree/b").await.unwrap(),
        matches!(interruption, Interruption::ChangeReplica)
    );
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn content_no_peer_holds_does_not_block_other_files() {
    let root = env::temp_dir().join(format!("file-system-{}", Uuid::now_v7()));
    let mut systems = Vec::new();
    for id in 1_u8..=3 {
        let system = FileSystem::open(root.join(id.to_string()), id)
            .await
            .unwrap();
        system.set_residency("", Residency::Full).await.unwrap();
        systems.push(system);
    }
    let [source, replica, absent] = &*systems else {
        unreachable!()
    };
    absent.client().write("a", b"lost").await.unwrap();
    Box::pin(exchange_metadata(absent, 3, source, 1)).await;
    source.client().write("b", b"held").await.unwrap();
    Box::pin(exchange_metadata(source, 1, replica, 2)).await;

    let network = MemoryNetwork::new(16);
    let sender = source.file_sessions(network.transport(1), allow_all());
    let receiver = replica.file_sessions(network.transport(2), allow_all());
    let result = tokio::select! {
        result = sender.run() => panic!("provider stopped: {result:?}"),
        result = timeout(Duration::from_secs(5), receiver.materialize_content("")) => result.unwrap(),
    };
    assert!(result.is_err());
    assert_eq!(replica.client().read("b").await.unwrap(), b"held");
    fs::remove_dir_all(root).unwrap();
}
