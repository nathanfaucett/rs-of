use std::env;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use file_system::{FILESYSTEM_SYNC_PROTOCOL_VERSION, FileSystem, Residency};
use file_system_fuse::mount;
use iroh::EndpointId;
use of_chain_sdk::{FilesystemRegistration, NativeChainTrust, SecretStore, Uuid};
use serde_json::{Value, json};
use tokio::task::spawn_blocking;

use super::super::process::{PeerProcess, approve_both, key, next_command, report, sync_pair};
use super::{Direct, loopback};

const PROTOCOL: &str = "example/files";

#[test]
#[ignore = "requires Linux FUSE and an isolated, unlocked Secret Service session"]
fn full_mounts_converge_after_process_restart_and_offline_mutations() {
    let root = tempfile::tempdir().expect("process roots");
    let left = root.path().join("left");
    let right = root.path().join("right");
    for path in [&left, &right] {
        fs::create_dir(path).expect("process root");
        fs::create_dir(path.join("mount")).expect("mountpoint");
    }
    let chain = Uuid::new_v4();
    let store = Uuid::new_v4();
    let start = |root: &Path, mode: &str| {
        PeerProcess::spawn(
            root,
            mode,
            chain,
            store,
            "filesystem::mount_process::filesystem_process",
        )
    };
    let mut a = start(&left, "create");
    let mut b = start(&right, "create");
    let original = (a.addr.id, b.addr.id);
    approve_both(&mut a, &mut b);
    assert_eq!(a.send(&json!(["seed", null])), Value::Null);
    let file_id = a.send(&json!(["identity", "file"]));
    assert!(sync_pair(&mut a, &mut b));
    assert_eq!(b.send(&json!(["identity", "file"])), file_id);
    assert_eq!(b.send(&json!(["resident", "file"])), json!(false));
    assert_eq!(b.send(&json!(["full", null])), json!(false));
    for path in ["file", "delete"] {
        assert_eq!(b.send(&json!(["fetch", [a.addr, path]])), json!(true));
    }
    assert_eq!(b.send(&json!(["full", null])), json!(true));
    a.stop();
    b.stop();

    let mut a = start(&left, "open");
    a.send(&json!(["edit-left", null]));
    a.stop();
    let mut b = start(&right, "open");
    b.send(&json!(["edit-right", null]));
    b.stop();

    let mut a = start(&left, "open");
    let mut b = start(&right, "open");
    assert_eq!((a.addr.id, b.addr.id), original);
    assert!(sync_pair(&mut a, &mut b));
    assert_eq!(a.send(&json!(["resident", "other"])), json!(false));
    assert_eq!(b.send(&json!(["resident", "renamed"])), json!(false));
    assert_eq!(a.send(&json!(["fetch", [b.addr, "other"]])), json!(true));
    for path in ["renamed", "created"] {
        assert_eq!(b.send(&json!(["fetch", [a.addr, path]])), json!(true));
    }
    for peer in [&mut a, &mut b] {
        assert_eq!(peer.send(&json!(["identity", "renamed"])), file_id);
        assert_eq!(peer.send(&json!(["verify", null])), Value::Null);
    }
    a.stop();
    b.stop();
}

#[tokio::test]
#[ignore = "child of the filesystem mount process test"]
async fn filesystem_process() {
    let root = PathBuf::from(env::var_os("CHAIN_TEST_ROOT").expect("root"));
    let chain = env::var("CHAIN_TEST_ID")
        .expect("Chain UUID")
        .parse()
        .expect("UUID");
    let store = env::var("CHAIN_TEST_STORE")
        .expect("store UUID")
        .parse()
        .expect("UUID");
    let keys = SecretStore::new("of-chain-filesystem-process", "default").expect("Secret Service");
    let mut trust = match env::var("CHAIN_TEST_MODE").expect("mode").as_str() {
        "create" => NativeChainTrust::create(&root, &keys, chain, PROTOCOL),
        "open" => NativeChainTrust::open(&root, &keys),
        _ => panic!("invalid mode"),
    }
    .expect("ChainTrust");
    let backing = root.join("files");
    trust
        .register_filesystem(
            &FilesystemRegistration {
                chain,
                protocol: PROTOCOL.into(),
                store,
                version: FILESYSTEM_SYNC_PROTOCOL_VERSION,
            },
            &backing,
        )
        .expect("register filesystem");
    let peer = trust.bind(Direct).await.expect("bind Iroh");
    report(&json!(loopback(&peer)));
    while let Some((command, argument)) = next_command().await {
        let result = match command.as_str() {
            "approve" => {
                peer.trust().approve(key(argument)).expect("approve");
                Value::Null
            }
            "sync" => json!(
                peer.synchronize_filesystem(
                    serde_json::from_value(argument).expect("address"),
                    store
                )
                .await
                .is_ok()
            ),
            "fetch" => {
                let (addr, path): (iroh::EndpointAddr, String) =
                    serde_json::from_value(argument).expect("fetch request");
                json!(peer.materialize_file(addr, store, &path).await.is_ok())
            }
            "resident" => json!(
                peer.filesystem(store)
                    .await
                    .expect("filesystem")
                    .local_content_len(argument.as_str().expect("path"))
                    .await
                    .is_ok()
            ),
            "identity" => json!(
                peer.filesystem(store)
                    .await
                    .expect("filesystem")
                    .entry(argument.as_str().expect("path"))
                    .await
                    .expect("entry")
                    .meta
                    .file_id
            ),
            "full" => json!(
                peer.filesystem(store)
                    .await
                    .expect("filesystem")
                    .set_residency("", Residency::Full)
                    .await
                    .is_ok()
            ),
            _ => {
                let filesystem = if command == "seed" {
                    FileSystem::open_replica(&backing, peer.addr().id)
                        .await
                        .expect("seed replica")
                } else {
                    peer.filesystem(store).await.expect("existing replica")
                };
                mounted(filesystem, root.join("mount"), command).await;
                Value::Null
            }
        };
        report(&result);
    }
    peer.close().await.expect("close Iroh");
}

async fn mounted(filesystem: FileSystem<EndpointId>, mountpoint: PathBuf, command: String) {
    filesystem
        .set_residency("", Residency::Full)
        .await
        .expect("Full replica");
    let guard = mount(filesystem, &mountpoint)
        .await
        .expect("real FUSE mount");
    let result = spawn_blocking(move || mount_io(&mountpoint, &command)).await;
    guard.unmount().await.expect("unmount");
    result.expect("mounted operations");
}

fn mount_io(path: &Path, command: &str) {
    match command {
        "seed" => {
            fs::write(path.join("file"), b"abcdef").expect("seed file");
            fs::write(path.join("delete"), b"gone").expect("seed tombstone target");
        }
        "edit-left" => {
            fs::write(path.join("created"), b"left").expect("create file offline");
            let mut file = OpenOptions::new()
                .write(true)
                .open(path.join("file"))
                .expect("open file");
            file.seek(SeekFrom::Start(2)).expect("seek");
            file.write_all(b"XY").expect("write in place");
            file.set_len(5).expect("truncate file");
            drop(file);
            assert_eq!(
                fs::rename(path.join("file"), path.join("created"))
                    .expect_err("no replacement")
                    .kind(),
                ErrorKind::AlreadyExists
            );
            fs::rename(path.join("file"), path.join("renamed")).expect("rename file");
            fs::remove_file(path.join("delete")).expect("remove file offline");
        }
        "edit-right" => fs::write(path.join("other"), b"right").expect("create file offline"),
        "verify" => {
            for (name, expected) in [
                ("renamed", &b"abXYe"[..]),
                ("created", b"left"),
                ("other", b"right"),
            ] {
                assert_eq!(fs::read(path.join(name)).expect("mounted bytes"), expected);
            }
            for name in ["file", "delete"] {
                assert_eq!(
                    fs::metadata(path.join(name)).expect_err("tombstone").kind(),
                    ErrorKind::NotFound
                );
            }
        }
        _ => panic!("unknown mount command"),
    }
}
