#![cfg(all(
    feature = "webrtc-native",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
))]

use std::io;
use std::path::PathBuf;

use of_chain_sdk::webrtc::{IceConfig, IceServer, NativeWebRtc};
use of_chain_sdk::{ChainPeer, EndpointKey, Uuid};
use ofdb_kv::{Database, Value};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
struct Fixture {
    path: PathBuf,
    seed: [u8; 32],
    remote: [u8; 32],
    chain: Uuid,
    store: Uuid,
    approved: bool,
    edit: bool,
    offer: Option<String>,
    turn: Option<Turn>,
}

#[derive(Deserialize)]
struct Turn {
    urls: String,
    username: String,
    credential: String,
}

#[tokio::test]
#[ignore = "run with the Chromium KV acceptance driver"]
async fn native_chromium_kv_fixture() {
    let mut input = io::stdin().lines();
    let cfg: Fixture =
        serde_json::from_str(&input.next().expect("fixture line").expect("read fixture"))
            .expect("decode fixture");
    let database = Database::open(cfg.path).expect("open native KV");
    let client = database.client();
    if cfg.edit {
        client.delete("deleted").await.expect("delete offline");
        client
            .set("native", "native:offline", None)
            .await
            .expect("write offline");
    }
    let mut peer = ChainPeer::new(
        cfg.chain,
        "test/webrtc-kv",
        EndpointKey::from_seed(&cfg.seed),
    )
    .expect("native peer");
    if cfg.approved {
        peer.approve(cfg.remote).expect("approve browser");
    }
    peer.register_kv(cfg.store, database).expect("register KV");
    let ice = IceConfig {
        relay_only: cfg.turn.is_some(),
        servers: cfg
            .turn
            .into_iter()
            .map(|turn| IceServer {
                urls: vec![turn.urls],
                username: turn.username,
                credential: turn.credential,
            })
            .collect(),
    };
    let initiates = cfg.offer.is_none();
    let (session, sdp) = match cfg.offer {
        Some(offer) => NativeWebRtc::answer(ice, offer).await,
        None => NativeWebRtc::offer(ice).await,
    }
    .expect("gather native SDP");
    println!("WIRE {}", json!({ "sdp": sdp }));
    let answer = initiates.then(|| {
        serde_json::from_str::<String>(&input.next().expect("answer line").expect("read answer"))
            .expect("decode answer")
    });
    drop(input);
    let result = session
        .synchronize_kv(&peer, cfg.remote, cfg.store, answer)
        .await;
    for key in [
        "retained",
        "deleted",
        "generation",
        "updated",
        "native",
        "blocked",
    ] {
        let value = client.get(key).await.expect("read native KV");
        println!(
            "WIRE {}",
            json!({ "key": key, "value": match value { Some(Value::Text(text)) => Some(text), None => None, other => panic!("expected text: {other:?}") } })
        );
    }
    println!(
        "WIRE {}",
        json!({ "success": result.is_ok(), "error": result.err().map(|error| error.to_string()) })
    );
}
