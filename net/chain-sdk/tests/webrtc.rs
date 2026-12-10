#![cfg(feature = "webrtc")]

use std::io;

use of_chain_sdk::webrtc::{DataChannel, MAX_FRAGMENT, WebRtcTransport};
use of_chain_sdk::{ChainTransport, SyncTransport};
use tokio::sync::mpsc;

const OFFER: &str = "v=0\r\na=fingerprint:sha-256 01:02:03:04:05:06:07:08:09:0A:0B:0C:0D:0E:0F:10:11:12:13:14:15:16:17:18:19:1A:1B:1C:1D:1E:1F:20\r\na=ice-ufrag:offer\r\na=ice-pwd:abcdefghijklmnopqrstuvwxyz\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n";
const ANSWER: &str = "v=0\r\na=fingerprint:sha-256 21:22:23:24:25:26:27:28:29:2A:2B:2C:2D:2E:2F:30:31:32:33:34:35:36:37:38:39:3A:3B:3C:3D:3E:3F:40\r\na=ice-ufrag:answer\r\na=ice-pwd:zyxwvutsrqponmlkjihgfedcba\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n";

struct Messages(mpsc::Sender<Vec<u8>>, mpsc::Receiver<Vec<u8>>);

impl DataChannel for Messages {
    async fn send_message(&mut self, message: &[u8]) -> io::Result<()> {
        assert!(message.len() <= MAX_FRAGMENT);
        self.0
            .send(message.to_vec())
            .await
            .map_err(io::Error::other)
    }

    async fn receive_message(&mut self) -> io::Result<Vec<u8>> {
        self.1
            .recv()
            .await
            .ok_or_else(|| io::ErrorKind::UnexpectedEof.into())
    }
}

fn channel() -> (Messages, Messages) {
    let (a, arx) = mpsc::channel(1);
    let (b, brx) = mpsc::channel(1);
    (Messages(a, brx), Messages(b, arx))
}

#[tokio::test]
async fn ordered_channel_fragments_canonical_frames_and_binds_sdp() {
    let (a, b) = channel();
    let mut a = WebRtcTransport::new(a, OFFER, ANSWER).expect("offerer binding");
    let mut b = WebRtcTransport::new(b, OFFER, ANSWER).expect("answerer binding");
    assert_eq!(a.channel_binding(), b.channel_binding());
    let (other, _) = channel();
    let changed = ANSWER.replace("21:22", "51:22");
    assert_ne!(
        a.channel_binding(),
        WebRtcTransport::new(other, OFFER, &changed)
            .expect("changed binding")
            .channel_binding()
    );
    let frame = vec![23; 1024 * 1024];
    let (sent, received) = tokio::join!(a.send(frame.clone()), b.receive());
    sent.expect("send fragmented frame");
    assert_eq!(received.expect("reassemble frame"), frame);
}

#[tokio::test]
async fn rejects_oversized_and_noncanonical_fragments() {
    let (mut remote, local) = channel();
    let mut local = WebRtcTransport::new(local, OFFER, ANSWER).expect("valid transport");
    let oversized = u32::MAX.to_be_bytes();
    let (sent, received) = tokio::join!(remote.send_message(&oversized), local.receive());
    sent.expect("send invalid size");
    assert_eq!(
        received.expect_err("deny oversized frame").kind(),
        io::ErrorKind::InvalidData
    );

    let (mut remote, local) = channel();
    let mut local = WebRtcTransport::new(local, OFFER, ANSWER).expect("valid transport");
    let malformed = async {
        remote
            .send_message(&2_u32.to_be_bytes())
            .await
            .expect("header");
        remote
            .send_message(&[1, 2, 3])
            .await
            .expect("invalid fragment");
    };
    let ((), received) = tokio::join!(malformed, local.receive());
    assert_eq!(
        received.expect_err("deny framing mismatch").kind(),
        io::ErrorKind::InvalidData
    );
}

#[tokio::test]
async fn changed_dtls_fingerprint_denies_mutually_approved_sql_peers() {
    use of_chain_sdk::{ChainError, ChainPeer, EndpointKey, Uuid};
    use ofdb_sql::Database;

    let chain = Uuid::new_v4();
    let id = Uuid::new_v4();
    let local = || {
        ChainPeer::new(
            chain,
            "test/webrtc",
            EndpointKey::generate().expect("identity"),
        )
        .expect("peer")
    };
    let (mut a, mut b) = (local(), local());
    a.approve(b.public_key()).expect("approve B");
    b.approve(a.public_key()).expect("approve A");
    a.register_sql(id, Database::in_memory())
        .expect("register A");
    b.register_sql(id, Database::in_memory())
        .expect("register B");
    let (left, right) = channel();
    let left = WebRtcTransport::new(left, OFFER, ANSWER).expect("binding A");
    let right =
        WebRtcTransport::new(right, OFFER, &ANSWER.replace("21:22", "78:22")).expect("binding B");
    let (left, right) = tokio::join!(
        a.synchronize(b.public_key(), id, left),
        b.synchronize(a.public_key(), id, right)
    );
    assert_eq!(
        (left, right),
        (Err(ChainError::Denied), Err(ChainError::Denied))
    );
}

#[cfg(feature = "webrtc-native")]
#[derive(serde::Deserialize)]
struct ChromiumFixture {
    path: String,
    seed: [u8; 32],
    remote: [u8; 32],
    chain: of_chain_sdk::Uuid,
    store: of_chain_sdk::Uuid,
    offer: Option<String>,
    payload: String,
    approved: bool,
    expect_success: bool,
    edit: bool,
    turn: Option<Turn>,
}

#[cfg(feature = "webrtc-native")]
#[derive(serde::Deserialize)]
struct Turn {
    urls: String,
    username: String,
    credential: String,
}

#[cfg(feature = "webrtc-native")]
#[tokio::test]
#[ignore = "external Chromium SQL gate fixture"]
async fn native_chromium_sql_fixture() {
    use of_chain_sdk::webrtc::{IceConfig, IceServer, NativeWebRtc};
    use of_chain_sdk::{ChainPeer, EndpointKey};
    use ofdb_sql::{Database, Row, SqlTranslator};
    use serde_json::json;

    let mut input = io::stdin().lines();
    let config = input.next().expect("fixture line").expect("read fixture");
    let cfg: ChromiumFixture = serde_json::from_str(&config).expect("read WebRTC fixture");
    let db = Database::open(cfg.path).expect("open native SQL");
    let client = db.client();
    if cfg.edit {
        client
            .translate_and_execute(
                "INSERT INTO items (name) VALUES ('native offline')",
                &SqlTranslator,
            )
            .await
            .expect("native offline edit");
    }
    let mut peer = ChainPeer::new(
        cfg.chain,
        "test/webrtc-sql",
        EndpointKey::from_seed(&cfg.seed),
    )
    .expect("native peer");
    if cfg.approved {
        peer.approve(cfg.remote).expect("approve browser");
    }
    peer.register_sql(cfg.store, db)
        .expect("register native SQL");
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
    let (session, sdp) = if let Some(offer) = cfg.offer {
        NativeWebRtc::answer(ice, offer)
            .await
            .expect("native answer")
    } else {
        NativeWebRtc::offer(ice).await.expect("native offer")
    };
    println!("WIRE {}", json!({"sdp": sdp}));
    let answer = initiates.then(|| {
        let line = input
            .next()
            .expect("SDP answer line")
            .expect("read SDP answer");
        serde_json::from_str::<String>(&line).expect("decode SDP answer")
    });
    drop(input);
    let result = session
        .synchronize(&peer, cfg.remote, cfg.store, answer)
        .await;
    assert_eq!(
        result.is_ok(),
        cfg.expect_success,
        "native exchange result: {result:?}"
    );
    if cfg.expect_success {
        let result = client
            .translate_and_execute("SELECT name FROM items ORDER BY name", &SqlTranslator)
            .await
            .expect("read native SQL");
        let payload = client
            .translate_and_execute("SELECT body FROM payloads", &SqlTranslator)
            .await
            .expect("read restored fragmented row");
        assert_eq!(payload[0].rows, [Row::from([cfg.payload.as_str()])]);
        println!("WIRE {}", json!({"rows": format!("{result:?}")}));
    } else {
        assert!(
            client
                .translate_and_execute("SELECT name FROM items", &SqlTranslator)
                .await
                .is_err(),
            "unapproved native SQL acquired a table"
        );
        println!("WIRE {}", json!({"denied": true}));
    }
}
