use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread::{JoinHandle, spawn};
use std::time::Duration;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::{TcpSocket, TcpStream};
use tokio::time::timeout;
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, client_async, connect_async,
    tungstenite::{
        Error, Message,
        client::IntoClientRequest,
        http::StatusCode,
        protocol::{CloseFrame, frame::coding::CloseCode},
    },
};

const ROOM: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const PAIRING: &str = "3f1d9c4e-7a2b-4e58-9c11-2d6f0a8b47e5";
const WAIT: Duration = Duration::from_secs(5);
type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct Server(
    Child,
    String,
    Option<JoinHandle<String>>,
    Option<JoinHandle<String>>,
);

impl Server {
    fn start(settings: &[(&str, &str)]) -> Self {
        let child = Command::new(env!("CARGO_BIN_EXE_signaling-server"))
            .env_clear()
            .env("HOST", "127.0.0.1")
            .env("PORT", "0")
            .envs(settings.iter().copied())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start signaling process");
        let mut server = Self(child, String::new(), None, None);
        let stdout = server.0.stdout.take().expect("capture stdout");
        let (tx, rx) = mpsc::channel();
        server.2 = Some(spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            reader.read_line(&mut line).expect("read startup line");
            let _ = tx.send(line.clone());
            reader.read_to_string(&mut line).expect("read stdout");
            line
        }));
        let mut stderr = server.0.stderr.take().expect("capture stderr");
        server.3 = Some(spawn(move || {
            let mut text = String::new();
            stderr.read_to_string(&mut text).expect("read stderr");
            text
        }));
        let line = rx.recv_timeout(WAIT).expect("process reports listener");
        let address = line
            .trim()
            .strip_prefix("listening on ")
            .expect("listener address");
        server.1 = format!("ws://{address}/v1/ws");
        server
    }

    fn logs(mut self) -> String {
        let _ = self.0.kill();
        self.0.wait().expect("reap server");
        [self.2.take(), self.3.take()]
            .into_iter()
            .flatten()
            .map(|reader| reader.join().expect("read logs"))
            .collect()
    }

    async fn upgrade(&self, authorization: Option<&str>) -> Result<Socket, Error> {
        let mut request = self
            .1
            .as_str()
            .into_client_request()
            .expect("upgrade request");
        if let Some(authorization) = authorization {
            request.headers_mut().insert(
                "authorization",
                authorization.parse().expect("authorization header"),
            );
        }
        timeout(WAIT, connect_async(request))
            .await
            .expect("upgrade deadline")
            .map(|(socket, _response)| socket)
    }

    async fn forwarded(&self, client: &str) -> Result<Socket, Error> {
        let mut request = self
            .1
            .as_str()
            .into_client_request()
            .expect("upgrade request");
        request
            .headers_mut()
            .insert("x-forwarded-for", client.parse().expect("forwarded header"));
        timeout(WAIT, connect_async(request))
            .await
            .expect("upgrade deadline")
            .map(|(socket, _response)| socket)
    }

    async fn connect(&self) -> Socket {
        self.upgrade(None).await.expect("upgrade")
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn send(socket: &mut Socket, value: Value) {
    socket
        .send(Message::Text(value.to_string().into()))
        .await
        .expect("send JSON");
}

async fn receive(socket: &mut Socket) -> Value {
    timeout(WAIT, async {
        loop {
            match socket
                .next()
                .await
                .expect("server frame")
                .expect("valid frame")
            {
                Message::Text(text) => return serde_json::from_str(&text).expect("server JSON"),
                Message::Ping(_) => socket.flush().await.expect("flush pong"),
                other => panic!("unexpected frame: {other:?}"),
            }
        }
    })
    .await
    .expect("receive deadline")
}

async fn join(socket: &mut Socket, room: &str, metadata: Value) -> Value {
    send(
        socket,
        json!({"type":"join","room":room,"metadata":metadata}),
    )
    .await;
    receive(socket).await
}

#[test]
fn rejects_partial_credentials() {
    let output = Command::new(env!("CARGO_BIN_EXE_signaling-server"))
        .env_clear()
        .env("SIGNAL_USERNAME", "owner")
        .output()
        .expect("run signaling process");
    assert!(!output.status.success());
    assert!(
        String::from_utf8(output.stderr)
            .expect("UTF-8 error")
            .contains("invalid SIGNAL_USERNAME/SIGNAL_PASSWORD")
    );
}

#[tokio::test]
async fn optional_credentials_gate_the_socket_upgrade() {
    let server = Server::start(&[
        ("SIGNAL_USERNAME", "owner"),
        ("SIGNAL_PASSWORD", "p@ss:word"),
    ]);
    let Err(Error::Http(response)) = server.upgrade(None).await else {
        panic!("upgrade without credentials succeeded");
    };
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        response
            .headers()
            .get("www-authenticate")
            .expect("challenge"),
        "Basic realm=\"signaling\", charset=\"UTF-8\""
    );

    let wrong = format!("Basic {}", STANDARD.encode("owner:wrong"));
    let Err(Error::Http(response)) = server.upgrade(Some(&wrong)).await else {
        panic!("upgrade with incorrect credentials succeeded");
    };
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let authorization = format!("Basic {}", STANDARD.encode("owner:p@ss:word"));
    let mut peer = server
        .upgrade(Some(&authorization))
        .await
        .expect("authenticated upgrade");
    let roster = join(&mut peer, ROOM, json!({})).await;
    assert_eq!(roster["type"], "joined");
    assert_eq!(roster["peers"], json!([]));
}

#[tokio::test]
async fn one_time_pairing_uuid_room_joins_and_bad_room_ids_are_rejected() {
    let server = Server::start(&[]);
    let mut pairer = server.connect().await;
    let roster = join(&mut pairer, PAIRING, json!({"label":"pairing"})).await;
    assert_eq!(roster["peers"], json!([]));
    let mut other = server.connect().await;
    let roster = join(&mut other, PAIRING, json!({"label":"joined"})).await;
    assert_eq!(roster["peers"].as_array().expect("roster").len(), 1);

    let mut bad = server.connect().await;
    assert_eq!(
        join(&mut bad, "not-a-room", json!({})).await,
        json!({"type":"error","code":"invalid_join"})
    );
    disconnected(&mut bad).await;
    let mut upper = server.connect().await;
    assert_eq!(
        join(&mut upper, &ROOM.to_uppercase(), json!({})).await,
        json!({"type":"error","code":"invalid_join"})
    );
    disconnected(&mut upper).await;
}

#[tokio::test]
async fn room_roster_and_addressed_messages() {
    let server = Server::start(&[]);
    let mut a = server.connect().await;
    let mut b = server.connect().await;
    let mut c = server.connect().await;
    let a_roster = join(&mut a, ROOM, json!({"label":"first"})).await;
    let a_id = &a_roster["id"];
    assert!(a_id.is_string());
    assert_eq!(a_roster, json!({"type":"joined","id":a_id,"peers":[]}));
    let b_roster = join(&mut b, ROOM, json!({"label":"second"})).await;
    let b_id = &b_roster["id"];
    assert_eq!(
        b_roster,
        json!({"type":"joined","id":b_id,"peers":[{"id":a_id,"metadata":{"label":"first"}}]})
    );
    assert_eq!(
        receive(&mut a).await,
        json!({"type":"peer_joined","peer":{"id":b_id,"metadata":{"label":"second"}}})
    );
    let c_roster = join(&mut c, OTHER, json!({})).await;
    assert_eq!(c_roster["peers"], json!([]));
    for payload in [json!({"key":"sample public key"}), json!({"sdp":"v=0\r\n"})] {
        send(&mut a, json!({"type":"send","to":b_id,"payload":payload})).await;
        assert_eq!(
            receive(&mut b).await,
            json!({"type":"message","from":a_id,"payload":payload})
        );
    }
    send(
        &mut a,
        json!({"type":"send","to":c_roster["id"],"payload":"private"}),
    )
    .await;
    assert_eq!(
        receive(&mut a).await,
        json!({"type":"error","code":"unavailable"})
    );
    timeout(Duration::from_millis(100), c.next())
        .await
        .expect_err("other room receives no messages");
    b.close(None).await.expect("close peer");
    assert_eq!(receive(&mut a).await, json!({"type":"peer_left","id":b_id}));
    send(&mut a, json!({"type":"send","to":b_id,"payload":null})).await;
    assert_eq!(
        receive(&mut a).await,
        json!({"type":"error","code":"unavailable"})
    );
    let mut b = server.connect().await;
    assert_ne!(join(&mut b, ROOM, json!({})).await["id"], *b_id);
    let logs = server.logs();
    for secret in ["first", "second", "sample public key", "v=0", "private"] {
        assert!(!logs.contains(secret), "private content in process logs");
    }
}

async fn disconnected(socket: &mut Socket) {
    let result = timeout(WAIT, socket.next())
        .await
        .expect("disconnect deadline");
    assert!(matches!(
        result,
        None | Some(Err(_) | Ok(Message::Close(_)))
    ));
}

#[tokio::test]
async fn rejects_capacity_excess_and_reclaims_empty_rooms() {
    let server = Server::start(&[("SIGNAL_CONNECTIONS", "2"), ("SIGNAL_ROOMS", "1")]);
    let mut a = server.connect().await;
    assert_eq!(join(&mut a, ROOM, json!({})).await["type"], "joined");
    let mut b = server.connect().await;
    let err = timeout(WAIT, connect_async(&server.1))
        .await
        .expect("upgrade deadline")
        .expect_err("connection cap");
    assert!(matches!(err, Error::Http(response) if response.status() == 503));
    assert_eq!(
        join(&mut b, OTHER, json!({})).await,
        json!({"type":"error","code":"capacity"})
    );
    disconnected(&mut b).await;
    a.close(None).await.expect("close room owner");
    disconnected(&mut a).await;
    let mut b = server.connect().await;
    assert_eq!(join(&mut b, OTHER, json!({})).await["type"], "joined");
}

#[tokio::test]
async fn one_client_cannot_use_the_capacity_of_others() {
    let server = Server::start(&[("SIGNAL_CONNECTIONS_PER_CLIENT", "2")]);
    let mut a = server.forwarded("203.0.113.9").await.expect("first tab");
    // A forged entry stays to the left of the address that the proxy added.
    let mut b = server
        .forwarded("198.51.100.7, 203.0.113.9")
        .await
        .expect("second device behind the same address");
    assert_eq!(join(&mut a, ROOM, json!({})).await["type"], "joined");
    assert_eq!(join(&mut b, ROOM, json!({})).await["type"], "joined");
    for forged in ["203.0.113.9", "192.0.2.44, 203.0.113.9"] {
        let error = server.forwarded(forged).await.expect_err("client limit");
        assert!(matches!(error, Error::Http(response) if response.status() == 429));
    }
    let mut other = server
        .forwarded("203.0.113.10")
        .await
        .expect("other client");
    assert_eq!(join(&mut other, OTHER, json!({})).await["type"], "joined");
    drop(a);
    timeout(WAIT, async {
        while server.forwarded("203.0.113.9").await.is_err() {}
    })
    .await
    .expect("released slot");
}

#[tokio::test]
async fn an_untrusted_peer_cannot_name_another_client() {
    let server = Server::start(&[
        ("SIGNAL_CONNECTIONS_PER_CLIENT", "1"),
        ("SIGNAL_TRUSTED_PROXIES", "192.0.2.1"),
    ]);
    let _open = server.forwarded("203.0.113.9").await.expect("first socket");
    let error = server
        .forwarded("203.0.113.10")
        .await
        .expect_err("same socket address");
    assert!(matches!(error, Error::Http(response) if response.status() == 429));
}

#[tokio::test]
async fn validates_messages_and_evicts_recipient_over_byte_budget() {
    let server = Server::start(&[
        ("SIGNAL_FRAME_BYTES", "768"),
        ("SIGNAL_QUEUE_BYTES", "192"),
        ("SIGNAL_METADATA_BYTES", "32"),
        ("SIGNAL_PAYLOAD_BYTES", "512"),
    ]);
    let mut invalid = server.connect().await;
    assert_eq!(
        join(&mut invalid, ROOM, json!({"too_large":"x".repeat(32)})).await,
        json!({"type":"error","code":"invalid_join"})
    );
    disconnected(&mut invalid).await;
    let mut a = server.connect().await;
    let a_id = join(&mut a, ROOM, json!({})).await["id"].clone();
    let mut b = server.connect().await;
    let b_id = join(&mut b, ROOM, json!({})).await["id"].clone();
    assert_eq!(receive(&mut a).await["type"], "peer_joined");
    a.send(Message::Text("{broken".into()))
        .await
        .expect("send malformed JSON");
    assert_eq!(
        receive(&mut a).await,
        json!({"type":"error","code":"invalid_message"})
    );
    let escaped_id = b_id
        .as_str()
        .expect("connection ID")
        .replace('-', r"\u002d");
    let raw = r#"{ "z": 1.00, "a": "\u0041" }"#;
    a.send(Message::Text(
        format!(r#"{{"type":"s\u0065nd","to":"{escaped_id}","from":"forged","payload":{raw}}}"#)
            .into(),
    ))
    .await
    .expect("send raw payload");
    let frame = timeout(WAIT, b.next())
        .await
        .expect("receive deadline")
        .expect("message")
        .expect("frame");
    assert_eq!(
        frame,
        Message::Text(format!(r#"{{"type":"message","from":{a_id},"payload":{raw}}}"#).into())
    );
    send(
        &mut a,
        json!({"type":"send","to":b_id,"payload":"x".repeat(512)}),
    )
    .await;
    assert_eq!(
        receive(&mut a).await,
        json!({"type":"error","code":"payload_too_large"})
    );
    send(
        &mut a,
        json!({"type":"send","to":b_id,"payload":"x".repeat(192)}),
    )
    .await;
    assert_eq!(
        receive(&mut a).await,
        json!({"type":"error","code":"unavailable"})
    );
    assert_eq!(receive(&mut a).await, json!({"type":"peer_left","id":b_id}));
    disconnected(&mut b).await;
    a.send(Message::Text("x".repeat(769).into()))
        .await
        .expect("send oversized frame");
    disconnected(&mut a).await;
}

#[tokio::test]
async fn heartbeat_evicts_a_silent_peer_and_rate_limit_disconnects() {
    let server = Server::start(&[
        ("SIGNAL_HEARTBEAT_MS", "500"),
        ("SIGNAL_SENDS_PER_SECOND", "1"),
    ]);
    let mut a = server.connect().await;
    assert_eq!(join(&mut a, ROOM, json!({})).await["type"], "joined");
    let mut b = server.connect().await;
    let b_id = join(&mut b, ROOM, json!({})).await["id"].clone();
    assert_eq!(receive(&mut a).await["type"], "peer_joined");
    assert_eq!(receive(&mut a).await, json!({"type":"peer_left","id":b_id}));
    send(&mut a, json!({"type":"send","to":b_id,"payload":null})).await;
    assert_eq!(
        receive(&mut a).await,
        json!({"type":"error","code":"unavailable"})
    );
    send(&mut a, json!({"type":"send","to":b_id,"payload":null})).await;
    assert_eq!(
        receive(&mut a).await,
        json!({"type":"error","code":"rate_limit"})
    );
    disconnected(&mut a).await;
}

#[tokio::test]
async fn a_non_reading_peer_is_evicted_under_backpressure() {
    let server = Server::start(&[
        ("SIGNAL_FRAME_BYTES", "65536"),
        ("SIGNAL_PAYLOAD_BYTES", "64000"),
        ("SIGNAL_QUEUE_BYTES", "131072"),
        ("SIGNAL_SENDS_PER_SECOND", "1024"),
    ]);
    let mut a = server.connect().await;
    join(&mut a, ROOM, json!({})).await;
    let mut b = server.connect().await;
    let b_id = join(&mut b, ROOM, json!({})).await["id"].clone();
    assert_eq!(receive(&mut a).await["type"], "peer_joined");

    // Keep the recipient open without reading while the sender floods its queue.
    let (mut writer, mut reader) = a.split();
    let frame = Message::Text(
        json!({"type":"send","to":b_id,"payload":"x".repeat(60_000)})
            .to_string()
            .into(),
    );
    timeout(WAIT, async {
        let flood = async {
            for _ in 0..512 {
                writer
                    .send(frame.clone())
                    .await
                    .expect("send within configured limits");
            }
        };
        let leave = async {
            loop {
                let message = reader
                    .next()
                    .await
                    .expect("server frame")
                    .expect("valid frame");
                let Message::Text(text) = message else {
                    panic!("expected JSON event");
                };
                let event: Value = serde_json::from_str(&text).expect("server JSON");
                if event["type"] == "peer_left" {
                    assert_eq!(event["id"], b_id);
                    break;
                }
                assert_eq!(event, json!({"type":"error","code":"unavailable"}));
            }
        };
        tokio::join!(flood, leave);
    })
    .await
    .expect("slow peer evicted before heartbeat timeout");
    drop(b);
}

#[tokio::test]
async fn normal_close_echoes_close_before_and_after_join() {
    let server = Server::start(&[]);
    for joined in [false, true] {
        let mut socket = server.connect().await;
        if joined {
            socket
                .send(Message::Text(
                    format!(r#"{{"type":"j\u006fin","room":"{ROOM}","metadata":{{}}}}"#).into(),
                ))
                .await
                .expect("send escaped join");
            assert_eq!(receive(&mut socket).await["type"], "joined");
        }
        let close = Message::Close(Some(CloseFrame {
            code: CloseCode::Normal,
            reason: "done".into(),
        }));
        socket.send(close.clone()).await.expect("send close");
        assert_eq!(
            timeout(WAIT, socket.next())
                .await
                .expect("close deadline")
                .expect("close response")
                .expect("valid close frame"),
            close
        );
    }
}

#[tokio::test]
async fn ping_backpressure_does_not_block_other_peers() {
    let server = Server::start(&[
        ("SIGNAL_HEARTBEAT_MS", "500"),
        ("SIGNAL_CONNECTIONS", "2"),
        ("SIGNAL_QUEUE_BYTES", "256"),
    ]);
    let mut observer = server.connect().await;
    let observer_id = join(&mut observer, ROOM, json!({})).await["id"].clone();
    let address = server
        .1
        .strip_prefix("ws://")
        .and_then(|url| url.strip_suffix("/v1/ws"))
        .expect("listener URL")
        .parse()
        .expect("socket address");
    let tcp = TcpSocket::new_v4().expect("create socket");
    // Set the receive window before connecting so the flood does not rely on autotuning.
    tcp.set_recv_buffer_size(1024)
        .expect("set small receive buffer");
    let (mut slow, _) = timeout(WAIT, async {
        client_async(&server.1, tcp.connect(address).await.expect("TCP connect")).await
    })
    .await
    .expect("upgrade deadline")
    .expect("upgrade");
    slow.send(Message::Text(
        json!({"type":"join","room":ROOM,"metadata":{}})
            .to_string()
            .into(),
    ))
    .await
    .expect("join slow peer");
    let slow_id = receive(&mut observer).await["peer"]["id"].clone();
    let ping = Message::Ping(vec![0; 125].into());
    let flood = async {
        for _ in 0..65_536 {
            if slow.send(ping.clone()).await.is_err() {
                return;
            }
        }
        let _ = slow
            .send(Message::Text(
                json!({"type":"send","to":observer_id,"payload":"past blocked pongs"})
                    .to_string()
                    .into(),
            ))
            .await;
    };
    let _ = tokio::join!(timeout(WAIT, flood), async {
        assert_eq!(
            receive(&mut observer).await,
            json!({"type":"peer_left","id":slow_id})
        );
    });
    let mut replacement = server.connect().await;
    assert_eq!(
        join(&mut replacement, ROOM, json!({})).await["type"],
        "joined"
    );
}
