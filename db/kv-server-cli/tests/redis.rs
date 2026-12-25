use std::env::{temp_dir, var_os};
use std::fs::remove_file;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio, id};
use std::thread::sleep;
use std::time::Duration;

struct Server(Child);

struct DatabaseFile(PathBuf);

impl Drop for DatabaseFile {
    fn drop(&mut self) {
        let _ = remove_file(&self.0);
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test]
#[ignore = "requires OF_TEST_REDIS_CLI and local TCP sockets"]
async fn redis_cli_uses_the_kv_subset() {
    let cli = var_os("OF_TEST_REDIS_CLI").expect("set OF_TEST_REDIS_CLI");
    let port = TcpListener::bind("127.0.0.1:0")
        .expect("reserve a local port")
        .local_addr()
        .expect("read the local port")
        .port()
        .to_string();
    let database = DatabaseFile(temp_dir().join(format!("ofdb-redis-{}.redb", id())));
    let _ = remove_file(&database.0);
    seed_database(&database.0).await;
    let mut server = start_server(&database.0, &port);
    let run = |commands: &str| {
        let mut child = Command::new(&cli)
            .args(["-p", &port, "--raw"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start redis-cli");
        child
            .stdin
            .take()
            .expect("CLI stdin")
            .write_all(commands.as_bytes())
            .expect("send commands");
        let output = child.wait_with_output().expect("wait for redis-cli");
        String::from_utf8(output.stdout).expect("read redis-cli output")
    };
    for _ in 0..100 {
        if run("PING\n") == "PONG\n" || server.0.try_wait().expect("check server").is_some() {
            break;
        }
        sleep(Duration::from_millis(20));
    }
    assert_eq!(run("PING\n"), "PONG\n");
    check_commands(run);
    check_request_limits(&port);
    drop(server);

    verify_persisted_values_and_seed_scan(&database.0).await;
    let _server = start_server(&database.0, &port);
    let mut scan = String::new();
    for _ in 0..100 {
        scan = run("SCAN 0\n");
        if !scan.is_empty() {
            break;
        }
        sleep(Duration::from_millis(20));
    }
    assert!(
        scan.contains("LIMIT scan exceeds 128 generations"),
        "{scan:?}"
    );
}

async fn seed_database(database: &Path) {
    let db = ofdb_kv::Database::open(database).expect("open the seed database");
    let client = db.client();
    client
        .set("text", "public KV", None)
        .await
        .expect("seed a text value");
    client
        .set("integer", 7_i64, None)
        .await
        .expect("seed a typed value");
}

fn start_server(database: &Path, port: &str) -> Server {
    Server(
        Command::new(env!("CARGO_BIN_EXE_kv-server-cli"))
            .arg("--database")
            .arg(database)
            .args(["--address", &format!("127.0.0.1:{port}"), "--redis"])
            .spawn()
            .expect("start the KV server"),
    )
}

fn check_commands(run: impl Fn(&str) -> String) {
    assert_eq!(run("GET text\n"), "public KV\n");
    assert!(run("GET integer\n").contains("WRONGTYPE"));
    assert_eq!(run("SET key value\nGET key\n"), "OK\nvalue\n");
    assert_eq!(run("SCAN 0\n"), "0\ninteger\nkey\ntext\n");
    assert_eq!(run("DEL key key missing\nDEL key\nGET key\n"), "1\n0\n\n");
    assert_eq!(run("SET key again\n"), "OK\n");
    assert_eq!(run("SET exp short PX 150\n"), "OK\n");
    sleep(Duration::from_millis(200));
    assert_eq!(run("GET exp\n"), "\n");
    assert!(run("SET exp invalid EX 2592001\n").contains("ERR expiry"));
    assert_eq!(
        run("SET cleared short PX 150\nSET cleared persistent\n"),
        "OK\nOK\n"
    );
    sleep(Duration::from_millis(200));
    assert_eq!(run("GET cleared\n"), "persistent\n");
    assert_eq!(
        run("MULTI\nSET batch committed\nGET batch\nEXEC\n"),
        "OK\nQUEUED\nQUEUED\nOK\ncommitted\n"
    );
    assert_eq!(
        run("MULTI\nDEL batch\nDISCARD\nGET batch\n"),
        "OK\nQUEUED\nOK\ncommitted\n"
    );
    assert_eq!(run("MULTI\nSET batch abandoned\n"), "OK\nQUEUED\n");
    assert_eq!(run("GET batch\n"), "committed\n");
    let aborted = run("MULTI\nSET batch invalid\nLPUSH batch value\nEXEC\nGET batch\n");
    assert!(aborted.contains("ERR unsupported command"), "{aborted:?}");
    assert!(aborted.contains("EXECABORT"), "{aborted:?}");
    assert!(aborted.ends_with("committed\n"), "{aborted:?}");
    let too_many = run(&format!("MULTI\n{}EXEC\n", "SET batch excess\n".repeat(9)));
    assert!(too_many.contains("LIMIT"), "{too_many:?}");
    assert!(too_many.contains("EXECABORT"), "{too_many:?}");
    assert_eq!(run("GET batch\n"), "committed\n");

    assert_eq!(run(r#"SET binary "\x00\xff\r\n""#), "OK\n");
    assert!(run(&format!("GET {}\n", "x".repeat(1025))).contains("LIMIT"));
}

fn check_request_limits(port: &str) {
    for bytes in [
        b"*999999999\r\n".as_slice(),
        b"*2\r\n$3\r\nGET\r\n$65537\r\n",
        b"*1\r\n*1\r\n",
    ] {
        let mut socket =
            TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect to RESP2 server");
        socket
            .set_read_timeout(Some(Duration::from_secs(2)))
            .expect("set read timeout");
        socket.write_all(bytes).expect("send bad frame");
        let mut reply = String::new();
        socket
            .read_to_string(&mut reply)
            .expect("server closes invalid frame");
        assert!(reply.starts_with("-ERR"), "{reply:?}");
    }
    let mut socket =
        TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect to RESP2 server");
    socket
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("set read timeout");
    socket
        .write_all(b"*1\r\n$4\r\nPING\r\n".repeat(4096).as_slice())
        .expect("send maximum requests");
    let mut replies = String::new();
    socket
        .read_to_string(&mut replies)
        .expect("server closes after the request limit");
    assert_eq!(replies, "+PONG\r\n".repeat(4096));
}

#[allow(
    clippy::significant_drop_tightening,
    reason = "commit consumes the transaction"
)]
async fn verify_persisted_values_and_seed_scan(database: &Path) {
    let db = ofdb_kv::Database::open(database).expect("reopen the Redis database");
    let client = db.client();
    assert_eq!(
        client.get("batch").await.expect("read the committed value"),
        Some(ofdb_kv::Value::Blob(b"committed".to_vec()))
    );
    assert_eq!(
        client.get("binary").await.expect("read the binary value"),
        Some(ofdb_kv::Value::Blob(vec![0, 255, 13, 10]))
    );
    let mut transaction = client.transaction().await.expect("start seed transaction");
    for n in 0..129 {
        transaction
            .set(&format!("scan:{n:03}"), "", None)
            .await
            .expect("seed scan entries");
    }
    transaction.commit().await.expect("commit scan entries");
}
