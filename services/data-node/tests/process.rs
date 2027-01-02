#![cfg(unix)]

use std::{
    fs,
    io::{BufRead, BufReader},
    net::{SocketAddr, UdpSocket},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};

use db::device_group::{Change, Device, Group, protocol};
use file_system::FileSystemId;
use iroh::{Endpoint, EndpointAddr, EndpointId, SecretKey, endpoint::presets};
use ofdb_sql::{Database, Migration};
use storage_service::{
    ResourceOwner, database_runtime::DatabaseRuntime, scoped_file_system::ScopedFileSystemRuntime,
};
use tokio::{
    runtime::Builder,
    time::{sleep, timeout},
};
use uuid::Uuid;

fn identity(root: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_data-node"))
        .arg("identity")
        .arg(root)
        .output()
        .expect("start Node");
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .expect("key")
        .trim()
        .to_owned()
}
#[test]
fn restart_retains_only_a_device_identity() {
    let root = tempfile::tempdir().expect("directory");
    let key = identity(root.path());
    key.parse::<EndpointId>().expect("public key");
    assert_eq!(key, identity(root.path()));
    assert_eq!(root.path().read_dir().expect("files").count(), 1);
}

/// Debug builds of the SQL futures need more than the default test stack.
fn on_large_stack(test: impl Future<Output = ()> + Send + 'static) {
    const STACK: usize = 16 * 1024 * 1024;
    thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || {
            Builder::new_multi_thread()
                .worker_threads(2)
                .thread_stack_size(STACK)
                .enable_all()
                .build()
                .expect("runtime")
                .block_on(test);
        })
        .expect("test thread")
        .join()
        .expect("test");
}

fn stores(root: &Path, key: &str) -> (DatabaseRuntime, ScopedFileSystemRuntime<EndpointId>) {
    let replicas = root.join("replicas");
    fs::create_dir_all(&replicas).expect("replicas");
    (
        DatabaseRuntime::new(&root.join("databases"), &replicas).expect("databases"),
        ScopedFileSystemRuntime::new(
            root.join("filesystems"),
            &replicas,
            key.parse().expect("key"),
        )
        .expect("files"),
    )
}

struct Node(Child);

impl Node {
    fn start(root: &Path) -> Self {
        let mut node = Self(
            Command::new(env!("CARGO_BIN_EXE_data-node"))
                .arg("run")
                .arg(root)
                .env_remove("RUST_MIN_STACK")
                .stdout(Stdio::piped())
                .spawn()
                .expect("start Node"),
        );
        let mut line = String::new();
        BufReader::new(node.0.stdout.take().expect("stdout"))
            .read_line(&mut line)
            .expect("ready");
        assert!(line.starts_with("Ready"), "{line}");
        node
    }

    fn stop(mut self) {
        assert!(
            Command::new("kill")
                .args(["-TERM", &self.0.id().to_string()])
                .status()
                .expect("signal")
                .success()
        );
        assert!(self.0.wait().expect("stop").success());
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Runs both Nodes long enough for a trusted pair to exchange every store.
async fn run_pair(roots: [&Path; 2]) {
    let children = roots.map(Node::start);
    sleep(Duration::from_secs(12)).await;
    for child in children {
        child.stop();
    }
}

async fn create_schema(group: &Database) {
    let migrations = Migration::from_files(protocol().migrations).expect("migrations");
    group.client().migrate(&migrations).await.expect("schema");
}

async fn approve(group: &Database, service: &str, key: &str) {
    Group::change(
        group,
        service,
        key,
        Change::Add(Device {
            key: key.to_owned(),
            name: key.to_owned(),
            applications: Vec::new(),
            users: Vec::new(),
        }),
    )
    .await
    .expect("approve");
}

#[test]
fn nodes_converge_without_services() {
    on_large_stack(converge_case());
}

/// Gives both Nodes the same group history and each other's address.
async fn provision(roots: [&Path; 2], keys: &[String; 2], group: &Database) {
    let sockets = roots.map(|_| UdpSocket::bind("127.0.0.1:0").expect("bind"));
    let addresses = sockets.each_ref().map(|s| s.local_addr().expect("address"));
    for i in 0..2 {
        let config = serde_json::json!({
            "bind": addresses[i],
            "peers": {(keys[1 - i].clone()): [addresses[1 - i]]},
        });
        fs::write(roots[i].join("network.json"), config.to_string()).expect("network");
        Database::open(roots[i].join("group.redb"))
            .expect("group")
            .import_history(group.export_history().await.expect("export"))
            .await
            .expect("seed");
    }
}

async fn group_of(keys: &[&str]) -> Database {
    let group = Database::in_memory();
    create_schema(&group).await;
    for key in keys {
        approve(&group, keys[0], key).await;
    }
    group
}

struct Resources {
    owner: ResourceOwner,
    sql: Uuid,
    kv: Uuid,
    files: FileSystemId,
}

impl Resources {
    async fn create(root: &Path, key: &str) -> Self {
        let owner = ResourceOwner {
            user_sub: Uuid::now_v7().to_string(),
            application_id: Uuid::now_v7(),
        };
        let (db, fs) = stores(root, key);
        let (sql, store) = db.create(&owner, None).expect("sql");
        store
            .client()
            .execute_sql("CREATE TABLE notes (id TEXT PRIMARY KEY)", None)
            .await
            .expect("table");
        let (kv, _) = db.create_kv(&owner, None).expect("kv");
        let files = fs.create_resource(&owner, None).await.expect("filesystem");
        Self {
            owner,
            sql: sql.id,
            kv: kv.id,
            files: files.id,
        }
    }

    async fn edit(&self, root: &Path, key: &str, marker: &str) {
        let (db, fs) = stores(root, key);
        db.open_existing(&self.owner, self.sql)
            .expect("sql")
            .expect("local sql")
            .client()
            .execute_sql(&format!("INSERT INTO notes (id) VALUES ('{marker}')"), None)
            .await
            .expect("write sql");
        db.open_kv_existing(&self.owner, self.kv)
            .expect("kv")
            .expect("local kv")
            .client()
            .set(marker, true, None)
            .await
            .expect("write kv");
        fs.open_resource(&self.owner, self.files)
            .await
            .expect("open files")
            .client()
            .write(marker, marker.as_bytes())
            .await
            .expect("write files");
    }

    /// Reports which stores hold every marker: SQL, KV, then File System content.
    async fn held(&self, root: &Path, key: &str, markers: &[&str]) -> [bool; 3] {
        let (db, fs) = stores(root, key);
        let sql = db.open_existing(&self.owner, self.sql).expect("sql");
        let kv = db.open_kv_existing(&self.owner, self.kv).expect("kv");
        let files = fs
            .open_existing_resource(&self.owner, self.files)
            .await
            .expect("files");
        let mut held = [sql.is_some(), kv.is_some(), files.is_some()];
        for marker in markers {
            if let Some(sql) = &sql {
                let query = format!("SELECT id FROM notes WHERE id = '{marker}'");
                let result = sql.client().execute_sql(&query, None).await;
                held[0] &= result.is_ok_and(|result| result[0].rows.len() == 1);
            }
            if let Some(kv) = &kv {
                let value = kv.client().get(marker).await.expect("read kv");
                held[1] &= value == Some(ofdb_kv::Value::Bool(true));
            }
            if let Some(files) = &files {
                let content = files.client().read(marker).await;
                held[2] &= content.is_ok_and(|content| content == marker.as_bytes());
            }
        }
        held
    }
}

async fn converge_case() {
    let dirs = [
        tempfile::tempdir().expect("left"),
        tempfile::tempdir().expect("right"),
    ];
    let roots = dirs.each_ref().map(tempfile::TempDir::path);
    let keys = roots.map(identity);
    let removed = SecretKey::generate().public().to_string();
    let group = group_of(&[&keys[0], &keys[1], &removed]).await;
    provision(roots, &keys, &group).await;
    let left = Database::open_existing(roots[0].join("group.redb")).expect("group");
    Group::change(&left, &keys[0], &removed, Change::Remove)
        .await
        .expect("remove");
    drop(left);
    let resources = Resources::create(roots[0], &keys[0]).await;
    resources.edit(roots[0], &keys[0], "seed").await;
    converge(roots, &keys, &resources, &["seed"]).await;
    let right = Database::open_existing(roots[1].join("group.redb")).expect("right group");
    let learned = Group::read(&right).await.expect("valid group");
    assert!(learned.trusted(&removed).is_none());
    drop(right);

    resources.edit(roots[0], &keys[0], "left").await;
    resources.edit(roots[1], &keys[1], "right").await;
    converge(roots, &keys, &resources, &["seed", "left", "right"]).await;
}

/// Restarts both Nodes until each holds every marker. Their stores are readable only when stopped.
async fn converge(roots: [&Path; 2], keys: &[String; 2], resources: &Resources, markers: &[&str]) {
    let mut held = [[false; 3]; 2];
    for _ in 0..3 {
        run_pair(roots).await;
        for i in 0..2 {
            held[i] = resources.held(roots[i], &keys[i], markers).await;
        }
        if held == [[true; 3]; 2] {
            return;
        }
    }
    panic!("no convergence on {markers:?}: {held:?}");
}

#[test]
fn unknown_and_removed_nodes_receive_no_data() {
    on_large_stack(async {
        for removed in [false, true] {
            data_denial_case(removed).await;
        }
    });
}

/// The rejected Node still trusts the holder, so only the holder's own check protects the data.
async fn data_denial_case(removed: bool) {
    let dirs = [
        tempfile::tempdir().expect("holder"),
        tempfile::tempdir().expect("rejected"),
    ];
    let roots = dirs.each_ref().map(tempfile::TempDir::path);
    let keys = roots.map(identity);
    provision(roots, &keys, &group_of(&[&keys[0], &keys[1]]).await).await;
    let holder = roots[0].join("group.redb");
    if removed {
        let group = Database::open_existing(holder).expect("group");
        Group::change(&group, &keys[0], &keys[1], Change::Remove)
            .await
            .expect("remove");
    } else {
        fs::remove_file(&holder).expect("replace group");
        let group = group_of(&[&keys[0]]).await;
        Database::open(holder)
            .expect("group")
            .import_history(group.export_history().await.expect("export"))
            .await
            .expect("seed");
    }
    let resources = Resources::create(roots[0], &keys[0]).await;
    resources.edit(roots[0], &keys[0], "secret").await;
    run_pair(roots).await;
    let markers = ["secret"];
    let holder = resources.held(roots[0], &keys[0], &markers).await;
    assert_eq!(holder, [true; 3]);
    let rejected = resources.held(roots[1], &keys[1], &markers).await;
    assert_eq!(rejected, [false; 3], "removed: {removed}");
}

async fn receives_revision(secret: SecretKey, address: SocketAddr, key: &str) -> bool {
    let endpoint = Endpoint::builder(presets::Minimal)
        .secret_key(secret)
        .bind()
        .await
        .expect("probe");
    let target = EndpointAddr::new(key.parse().expect("public key")).with_ip_addr(address);
    let received = timeout(Duration::from_secs(5), async {
        let connection = endpoint.connect(target, iroh_chain::DATA_ALPN).await.ok()?;
        let (mut send, mut recv) = connection.open_bi().await.ok()?;
        send.write_all(&[3]).await.ok()?;
        let mut frame = [0; 36];
        recv.read_exact(&mut frame).await.ok()?;
        Some(frame)
    })
    .await;
    endpoint.close().await;
    matches!(received, Ok(Some(_)))
}

#[test]
fn configured_unknown_and_removed_keys_receive_no_group_history() {
    on_large_stack(group_denial_case());
}

async fn group_denial_case() {
    let dir = tempfile::tempdir().expect("Node root");
    let root = dir.path();
    let local = identity(root);
    let trusted = SecretKey::generate();
    let removed = SecretKey::generate();
    let unknown = SecretKey::generate();
    let address = UdpSocket::bind("127.0.0.1:0")
        .expect("bind")
        .local_addr()
        .expect("address");
    let config = serde_json::json!({"bind":address,"peers":{
        (trusted.public().to_string()):["127.0.0.1:1"],
        (removed.public().to_string()):["127.0.0.1:2"],
        (unknown.public().to_string()):["127.0.0.1:3"]
    }});
    fs::write(root.join("network.json"), config.to_string()).expect("network");
    let group = Database::open(root.join("group.redb")).expect("group");
    create_schema(&group).await;
    approve(&group, &local, &local).await;
    approve(&group, &local, &trusted.public().to_string()).await;
    approve(&group, &local, &removed.public().to_string()).await;
    Group::change(
        &group,
        &local,
        &removed.public().to_string(),
        Change::Remove,
    )
    .await
    .expect("remove");
    drop(group);
    let node = Node::start(root);
    assert!(receives_revision(trusted, address, &local).await);
    assert!(!receives_revision(unknown, address, &local).await);
    assert!(!receives_revision(removed, address, &local).await);
    node.stop();
}
