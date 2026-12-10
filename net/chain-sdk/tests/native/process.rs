use std::env;
use std::fs::create_dir;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use iroh::{EndpointAddr, EndpointId};
use of_chain_sdk::{NativeChainTrust, SecretStore, Uuid};
use ofdb_sql::{Database, Row};
use serde_json::{Value, json};
use tokio::task::spawn_blocking;

use super::{Direct, execute, loopback};

#[path = "kv_process.rs"]
mod kv_process;

#[test]
#[ignore = "requires an isolated, unlocked Linux Secret Service session"]
fn separate_processes_restart_merge_and_require_reapproval_after_key_recovery() {
    let root = tempfile::tempdir().expect("process roots");
    let left = root.path().join("left");
    let right = root.path().join("right");
    create_dir(&left).expect("left root");
    create_dir(&right).expect("right root");
    let chain = Uuid::new_v4();
    let store = Uuid::new_v4();
    let start = |path, mode| PeerProcess::start(path, mode, chain, store);
    let mut a = start(&left, "create");
    let mut b = start(&right, "create");
    let original = (a.addr.id, b.addr.id);
    approve_both(&mut a, &mut b);
    a.sql("CREATE TABLE items (id UUID PRIMARY KEY, name TEXT)");
    assert!(sync_pair(&mut a, &mut b));
    b.stop();
    a.sql("INSERT INTO items (name) VALUES ('left')");
    a.stop();

    let mut b = start(&right, "open");
    b.sql("INSERT INTO items (name) VALUES ('right')");
    b.stop();
    let mut a = start(&left, "open");
    let mut b = start(&right, "open");
    assert_eq!((a.addr.id, b.addr.id), original);
    assert_eq!(a.rows(), json!([true, false]));
    assert_eq!(b.rows(), json!([false, true]));
    assert!(sync_pair(&mut a, &mut b));
    assert_eq!(a.rows(), json!([true, true]));
    assert_eq!(b.rows(), json!([true, true]));

    a.stop();
    let mut a = start(&left, "recover");
    assert_ne!(a.addr.id, original.0);
    assert!(!sync_pair(&mut a, &mut b));
    b.send(&json!(["revoke", original.0]));
    b.send(&json!(["approve", a.addr.id]));
    assert!(sync_pair(&mut a, &mut b));
    assert_eq!(a.rows(), json!([true, true]));
    assert_eq!(b.rows(), json!([true, true]));
    a.stop();
    b.stop();
}

#[tokio::test]
#[ignore = "child of the native multiprocess test"]
async fn peer_process() {
    let root = PathBuf::from(env::var_os("CHAIN_TEST_ROOT").expect("peer root"));
    let chain: Uuid = env::var("CHAIN_TEST_ID")
        .expect("Chain UUID")
        .parse()
        .expect("parse Chain UUID");
    let store: Uuid = env::var("CHAIN_TEST_STORE")
        .expect("SQL store ID")
        .parse()
        .expect("parse store ID");
    let keys =
        SecretStore::new("of-chain-process-test", "default").expect("platform Secret Service");
    let mut trust = match env::var("CHAIN_TEST_MODE").expect("peer mode").as_str() {
        "create" => NativeChainTrust::create(&root, &keys, chain, "example/vault"),
        "recover" => NativeChainTrust::recover(&root, &keys),
        "open" => NativeChainTrust::open(&root, &keys),
        _ => panic!("unexpected peer mode"),
    }
    .expect("persisted ChainTrust");
    if let Ok(mode) = env::var("CHAIN_TEST_KV") {
        kv_process::run(trust, &root, store, &mode).await;
        return;
    }
    let db = Database::open(root.join("store.redb")).expect("durable SQL database");
    trust.register_sql(store, db.clone()).expect("register SQL");
    let peer = trust.bind(Direct).await.expect("bind Iroh");
    report(&json!(loopback(&peer)));
    while let Some((command, argument)) = next_command().await {
        match command.as_str() {
            "approve" => peer.trust().approve(key(argument)).expect("approve peer"),
            "revoke" => peer.trust().revoke(key(argument)).expect("revoke peer"),
            "sql" => {
                execute(&db, argument.as_str().expect("SQL statement")).await;
            }
            "sync" => {
                let remote = serde_json::from_value(argument).expect("peer address");
                let synced = peer.synchronize(remote, store).await.is_ok();
                report(&json!(synced));
                continue;
            }
            "rows" => {
                let rows = execute(&db, "SELECT name FROM items ORDER BY name")
                    .await
                    .rows;
                report(&json!([
                    rows.contains(&Row::from(["left"])),
                    rows.contains(&Row::from(["right"]))
                ]));
                continue;
            }
            _ => panic!("unexpected child command"),
        }
        report(&Value::Null);
    }
    peer.close().await.expect("close Iroh");
}

pub fn key(argument: Value) -> [u8; 32] {
    let id: EndpointId = serde_json::from_value(argument).expect("endpoint identity");
    *id.as_bytes()
}

pub async fn next_command() -> Option<(String, Value)> {
    let mut line = String::new();
    let size = spawn_blocking(move || {
        let size = io::stdin()
            .read_line(&mut line)
            .expect("peer command input");
        (size, line)
    })
    .await
    .expect("input task");
    (size.0 != 0).then(|| serde_json::from_str(&size.1).expect("peer command JSON"))
}

pub fn report(value: &Value) {
    println!("CHAIN {value}");
    io::stdout().flush().expect("peer report output");
}

pub fn approve_both(a: &mut PeerProcess, b: &mut PeerProcess) {
    a.send(&json!(["approve", b.addr.id]));
    b.send(&json!(["approve", a.addr.id]));
}

pub fn sync_pair(a: &mut PeerProcess, b: &mut PeerProcess) -> bool {
    let (one, other) = if a.addr.id.as_bytes() < b.addr.id.as_bytes() {
        (a, b)
    } else {
        (b, a)
    };
    one.send(&json!(["sync", other.addr]))
        .as_bool()
        .expect("sync result")
}

pub struct PeerProcess {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    pub addr: EndpointAddr,
}

impl PeerProcess {
    fn start(root: &Path, mode: &str, chain: Uuid, store: Uuid) -> Self {
        Self::spawn(root, mode, chain, store, "process::peer_process")
    }

    pub fn spawn(root: &Path, mode: &str, chain: Uuid, store: Uuid, child_test: &str) -> Self {
        Self::spawn_child(root, mode, chain, store, child_test, None)
    }

    fn start_with_kv(root: &Path, mode: &str, chain: Uuid, store: Uuid, kv: &str) -> Self {
        Self::spawn_child(root, mode, chain, store, "process::peer_process", Some(kv))
    }

    fn spawn_child(
        root: &Path,
        mode: &str,
        chain: Uuid,
        store: Uuid,
        child_test: &str,
        kv: Option<&str>,
    ) -> Self {
        let mut command = Command::new(env::current_exe().expect("peer test executable"));
        if let Some(kv) = kv {
            command.env("CHAIN_TEST_KV", kv);
        }
        let mut child = command
            .args(["--exact", child_test, "--ignored", "--nocapture"])
            .env("CHAIN_TEST_ROOT", root)
            .env("CHAIN_TEST_ID", chain.to_string())
            .env("CHAIN_TEST_STORE", store.to_string())
            .env("CHAIN_TEST_MODE", mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("start native peer process");
        let input = child.stdin.take().expect("peer stdin");
        let mut output = BufReader::new(child.stdout.take().expect("peer stdout"));
        let addr =
            serde_json::from_value(read_report(&mut output)).expect("published Iroh address");
        Self {
            child,
            input: Some(input),
            output,
            addr,
        }
    }

    pub fn send(&mut self, command: &Value) -> Value {
        writeln!(self.input.as_mut().expect("live peer process"), "{command}")
            .expect("send peer command");
        read_report(&mut self.output)
    }

    fn sql(&mut self, sql: &str) {
        assert_eq!(self.send(&json!(["sql", sql])), Value::Null);
    }

    fn rows(&mut self) -> Value {
        self.send(&json!(["rows", null]))
    }

    pub fn stop(mut self) {
        drop(self.input.take());
        assert!(self.child.wait().expect("join child process").success());
    }
}

impl Drop for PeerProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn read_report(output: &mut BufReader<ChildStdout>) -> Value {
    let mut line = String::new();
    loop {
        line.clear();
        assert_ne!(
            output.read_line(&mut line).expect("read peer response"),
            0,
            "peer exited before reporting"
        );
        if let Some((_, message)) = line.split_once("CHAIN ") {
            return serde_json::from_str(message).expect("peer response JSON");
        }
    }
}
