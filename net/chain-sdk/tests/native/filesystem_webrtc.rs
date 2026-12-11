use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use file_system::{
    FILESYSTEM_SYNC_PROTOCOL_VERSION, FileOperation, FileSystem, RemoteOperation, Residency,
};
use iroh::EndpointId;
use of_chain_sdk::webrtc::{FilesystemExchange, IceConfig, NativeWebRtc};
use of_chain_sdk::{FilesystemRegistration, NativeChainTrust, Uuid};
use serde_json::json;

use super::{Direct, test_keys};

#[tokio::test]
#[ignore = "run with the Chromium filesystem acceptance driver"]
async fn native_chromium_filesystem_fixture() {
    let mut input = io::stdin().lines();
    let initial = input.next().expect("config").expect("read config");
    let cfg: serde_json::Value = serde_json::from_str(&initial).expect("decode config");
    let chain = serde_json::from_value::<Uuid>(cfg["chain"].clone()).expect("Chain ID");
    let store = serde_json::from_value::<Uuid>(cfg["store"].clone()).expect("filesystem ID");
    let remote = serde_json::from_value::<[u8; 32]>(cfg["remote"].clone()).expect("Remote key");
    let remote_id = EndpointId::from_bytes(&remote).expect("remote Endpoint");
    let dir = tempfile::tempdir().expect("native data root");
    let keys = test_keys();
    let mut trust = NativeChainTrust::create(dir.path(), &keys, chain, "test/webrtc-filesystem")
        .expect("native ChainTrust");
    trust.approve(remote).expect("approve browser");
    let root = dir.path().join("source");
    let fs = FileSystem::open_replica(
        &root,
        EndpointId::from_bytes(&trust.public_key()).expect("key"),
    )
    .await
    .expect("native filesystem");
    fs.set_residency("", Residency::Full)
        .await
        .expect("Full source");
    let expected = fs
        .write("example", &vec![231; 140_000])
        .await
        .expect("write source");
    let arm = Arc::new(AtomicBool::new(false));
    let armed = arm.clone();
    let gate = Arc::new(tokio::sync::Notify::new());
    let read = gate.clone();
    trust
        .register_filesystem_with_policy(
            &FilesystemRegistration {
                chain,
                store,
                version: FILESYSTEM_SYNC_PROTOCOL_VERSION,
                protocol: "test/webrtc-filesystem".into(),
            },
            &root,
            move |_, operation| {
                let read = read.clone();
                let revoke = armed.load(Ordering::Acquire)
                    && matches!(
                        operation,
                        RemoteOperation::Session {
                            operation: FileOperation::Read {
                                offset: 131_072,
                                ..
                            },
                            ..
                        }
                    );
                Box::pin(async move {
                    if revoke {
                        read.notify_one();
                        std::future::pending::<()>().await;
                    }
                    true
                })
            },
        )
        .expect("register source");
    let peer = trust.bind(Direct).await.expect("bind native peer");
    let key = peer.trust().public_key();
    println!("WIRE {}", json!({"key": key, "meta": expected.meta}));
    while let Some(line) = input.next() {
        let line = line.expect("read request");
        let request: serde_json::Value = serde_json::from_str(&line).expect("decode request");
        if request["stop"] == true {
            break;
        }
        let content = request["content"] == true;
        let exchange = if content {
            FilesystemExchange::Content
        } else {
            FilesystemExchange::Metadata
        };
        let ice = IceConfig::default();
        let (rtc, sdp) = if let Some(offer) = request["offer"].as_str() {
            NativeWebRtc::answer(ice, offer.to_owned())
                .await
                .expect("native answer")
        } else {
            NativeWebRtc::offer(ice).await.expect("native offer")
        };
        println!("WIRE {}", json!({"sdp": sdp}));
        let answer = if key < remote {
            let line = input.next().expect("answer line").expect("read answer");
            Some(serde_json::from_str::<String>(&line).expect("decode answer"))
        } else {
            None
        };
        let revoking = request["revoke"] == true;
        arm.store(revoking, Ordering::Release);
        let exchange = peer.serve_webrtc_filesystem(rtc, remote_id, store, exchange, answer);
        let result = if revoking {
            let (result, ()) = tokio::join!(exchange, async {
                tokio::time::timeout(std::time::Duration::from_secs(20), gate.notified())
                    .await
                    .expect("second read arrived");
                peer.trust().revoke(remote).expect("revoke during read");
            });
            peer.trust().approve(remote).expect("approve retry");
            result
        } else {
            exchange.await
        };
        println!(
            "WIRE {}",
            json!({"ok": result.is_ok(), "error": result.err().map(|e| e.to_string())})
        );
    }
    peer.close().await.expect("close native peer");
}
