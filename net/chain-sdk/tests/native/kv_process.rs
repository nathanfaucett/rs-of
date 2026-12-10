use std::fs::create_dir;
use std::path::Path;

use of_chain_sdk::{NativeChainTrust, Uuid};
use ofdb_kv::{Database, Value as KvValue};
use serde_json::{Value, json};

use super::{Direct, PeerProcess, key, loopback, next_command, report, sync_pair};

#[test]
#[ignore = "requires an isolated, unlocked Linux Secret Service session"]
fn separate_processes_introduce_and_reconcile_kv_after_restart() {
    let root = tempfile::tempdir().expect("process roots");
    let left = root.path().join("left");
    let right = root.path().join("right");
    create_dir(&left).expect("left root");
    create_dir(&right).expect("right root");
    let chain = Uuid::new_v4();
    let store = Uuid::new_v4();
    let start = |path, trust, kv| PeerProcess::start_with_kv(path, trust, chain, store, Some(kv));
    let mut a = start(&left, "create", "registered");
    let mut b = start(&right, "create", "introduce");
    let ids = (a.addr.id, b.addr.id);
    let set = |peer: &mut PeerProcess, name: &str, value: &str| {
        assert_eq!(peer.send(&json!(["set", [name, value]])), Value::Null);
    };
    let get = |peer: &mut PeerProcess, name: &str| peer.send(&json!(["get", name]));
    let delete = |peer: &mut PeerProcess, name: &str| {
        assert_eq!(peer.send(&json!(["delete", name])), Value::Null);
    };
    a.send(&json!(["approve", ids.1]));
    set(&mut a, "gone", "original");
    set(&mut a, "generation", "old");
    set(&mut a, "updated", "before");
    assert!(!sync_pair(&mut a, &mut b));
    assert_eq!(b.send(&json!(["attached", null])), json!(false));
    b.send(&json!(["approve", ids.0]));
    assert!(sync_pair(&mut a, &mut b));
    assert_eq!(get(&mut b, "gone"), json!("original"));
    b.stop();
    delete(&mut a, "gone");
    delete(&mut a, "generation");
    set(&mut a, "generation", "new");
    a.stop();
    let mut b = start(&right, "open", "registered");
    assert_eq!(get(&mut b, "generation"), json!("old"));
    set(&mut b, "offline", "right");
    set(&mut b, "updated", "after");
    b.stop();
    let mut a = start(&left, "open", "registered");
    let mut b = start(&right, "open", "registered");
    assert_eq!((a.addr.id, b.addr.id), ids);
    assert_eq!(a.send(&json!(["acl", ids.1])), json!(true));
    assert_eq!(b.send(&json!(["acl", ids.0])), json!(true));
    assert_eq!(get(&mut a, "gone"), Value::Null);
    assert_eq!(get(&mut b, "offline"), json!("right"));
    for _ in 0..2 {
        assert!(sync_pair(&mut a, &mut b));
        for peer in [&mut a, &mut b] {
            assert_eq!(
                peer.send(&json!(["items", null])),
                json!([
                    ["generation", "new"],
                    ["offline", "right"],
                    ["updated", "after"]
                ])
            );
        }
    }
    a.send(&json!(["revoke", ids.1]));
    a.stop();
    let mut a = start(&left, "open", "registered");
    assert_eq!(a.send(&json!(["acl", ids.1])), json!(false));
    assert_eq!(b.send(&json!(["acl", ids.0])), json!(true));
    assert!(!sync_pair(&mut a, &mut b));
    a.stop();
    b.stop();
}

pub async fn run(mut trust: NativeChainTrust, root: &Path, store: Uuid, mode: &str) {
    let path = root.join("kv.redb");
    match mode {
        "registered" => trust.register_kv(store, Database::open(path).expect("open KV")),
        "introduce" => trust.allow_kv(store, move || Database::open(&path)),
        _ => panic!("unexpected KV mode"),
    }
    .expect("register KV policy");
    let peer = trust.bind(Direct).await.expect("bind Iroh");
    report(&json!(loopback(&peer)));
    while let Some((command, argument)) = next_command().await {
        let client = || {
            peer.trust()
                .kv_database(store)
                .expect("KV attached")
                .client()
        };
        let response = match command.as_str() {
            "approve" => {
                peer.trust().approve(key(argument)).expect("approve");
                Value::Null
            }
            "revoke" => {
                peer.trust().revoke(key(argument)).expect("revoke");
                Value::Null
            }
            "acl" => json!(peer.trust().peer_state(key(argument))),
            "sync" => {
                let remote = serde_json::from_value(argument).expect("endpoint address");
                json!(peer.synchronize_kv(remote, store).await.is_ok())
            }
            "attached" => json!(peer.trust().kv_database(store).is_some()),
            "set" => {
                let (name, value): (String, String) =
                    serde_json::from_value(argument).expect("KV entry");
                client().set(&name, value, None).await.expect("set entry");
                Value::Null
            }
            "delete" => {
                client()
                    .delete(argument.as_str().expect("KV key"))
                    .await
                    .expect("delete entry");
                Value::Null
            }
            "get" => client()
                .get(argument.as_str().expect("KV key"))
                .await
                .expect("get entry")
                .map_or(Value::Null, string_value),
            "items" => {
                let mut entries = client().scan_all().await.expect("scan KV entries");
                entries.sort_by(|a, b| a.0.cmp(&b.0));
                json!(
                    entries
                        .into_iter()
                        .map(|(name, value)| (name, string_value(value)))
                        .collect::<Vec<_>>()
                )
            }
            _ => panic!("unexpected KV command"),
        };
        report(&response);
    }
    peer.close().await.expect("close Iroh");
}

fn string_value(value: KvValue) -> Value {
    let KvValue::Text(text) = value else {
        panic!("expected KV string")
    };
    json!(text)
}
