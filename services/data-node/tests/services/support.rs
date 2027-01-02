//! A Node process and the certificates of its services. The including test supplies
//! `node_command`.

use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader},
    net::{SocketAddr, UdpSocket},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
};

use db::{
    NodeConnection,
    device_group::{Change, Device, Group, protocol},
};
use iroh::{EndpointAddr, SecretKey};
use ofdb_sql::{Database, Migration};
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
use tokio::runtime::Builder;

use super::node_command;

pub struct Node(Child);

impl Node {
    pub fn start(root: &Path) -> Self {
        let mut node = Self(
            node_command()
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

    pub fn stop(mut self) {
        assert!(
            Command::new("kill")
                .args(["-INT", &self.0.id().to_string()])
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

/// Debug builds of the SQL futures need more than the default test stack.
pub fn on_large_stack(test: impl Future<Output = ()> + Send + 'static) {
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

pub const SERVICES: [&str; 4] = ["idp", "management", "device", "storage"];

/// One operator's certificates, kept outside the Node root.
pub struct Credentials {
    pub directory: PathBuf,
    issuer: Issuer<'static, KeyPair>,
}

impl Credentials {
    pub fn issue(directory: &Path) -> Self {
        let ca_key = KeyPair::generate().expect("CA key");
        let mut params = CertificateParams::default();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let ca = params.self_signed(&ca_key).expect("CA");
        fs::write(directory.join("ca.pem"), ca.pem()).expect("CA file");
        let credentials = Self {
            directory: directory.to_owned(),
            issuer: Issuer::new(params, ca_key),
        };
        for name in SERVICES.into_iter().chain(["node", "unlisted"]) {
            credentials.certify(name, &KeyPair::generate().expect("key"));
        }
        credentials
    }

    fn certify(&self, name: &str, key: &KeyPair) {
        let certificate = CertificateParams::new(vec!["localhost".to_owned()])
            .expect("name")
            .signed_by(key, &self.issuer)
            .expect("certificate");
        let file = |extension| self.directory.join(name).with_extension(extension);
        fs::write(file("pem"), certificate.pem()).expect("PEM");
        fs::write(file("key"), key.serialize_pem()).expect("key");
    }

    /// Certifies the key of an Iroh endpoint.
    pub fn certify_endpoint(&self, name: &str, secret: &SecretKey) {
        let mut pkcs8 = vec![
            0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22,
            0x04, 0x20,
        ];
        pkcs8.extend(secret.to_bytes());
        self.certify(name, &KeyPair::try_from(pkcs8).expect("Ed25519 key"));
    }

    pub fn connection(&self, service: &str, address: SocketAddr) -> NodeConnection {
        NodeConnection {
            endpoint: format!("https://localhost:{}", address.port()),
            ca_certificate: self.directory.join("ca.pem"),
            client_certificate: self.directory.join(format!("{service}.pem")),
            client_key: self.directory.join(format!("{service}.key")),
            deadline_ms: 10_000,
        }
    }
}

/// Prepares a Node that starts its own group and accepts all four services.
pub async fn provision(root: &Path, credentials: &Credentials) -> SocketAddr {
    provision_with_peer(root, credentials, None).await.1
}

/// Returns the Node's Iroh address and its service address.
pub async fn provision_with_peer(
    root: &Path,
    credentials: &Credentials,
    peer: Option<&str>,
) -> (EndpointAddr, SocketAddr) {
    let output = node_command()
        .arg("identity")
        .arg(root)
        .output()
        .expect("start Node");
    let key = String::from_utf8(output.stdout).expect("key");
    let key = key.trim();
    if let Some(peer) = peer {
        trust(root, [key, peer]).await;
    }
    let free = || {
        UdpSocket::bind("127.0.0.1:0")
            .and_then(|socket| socket.local_addr())
            .expect("address")
    };
    let bind = free();
    let peers = peer
        .map(|peer| (peer, ["127.0.0.1:1"]))
        .into_iter()
        .collect::<BTreeMap<_, _>>();
    let network = serde_json::json!({"bind": bind, "peers": peers});
    fs::write(root.join("network.json"), network.to_string()).expect("network");
    let node = EndpointAddr::new(key.parse().expect("public key")).with_ip_addr(bind);
    (
        node,
        configure_services(root, credentials, free(), &SERVICES),
    )
}

async fn trust(root: &Path, members: [&str; 2]) {
    let group = Database::open(root.join("group.redb")).expect("group");
    let migrations = Migration::from_files(protocol().migrations).expect("migrations");
    group.client().migrate(&migrations).await.expect("schema");
    // Member IDs are in the order of their creation.
    for (id, member) in ["1", "2"].into_iter().zip(members) {
        let device = Device {
            key: member.to_owned(),
            name: member.to_owned(),
            applications: Vec::new(),
            users: Vec::new(),
        };
        Group::change(&group, members[0], id, Change::Add(device))
            .await
            .expect("approve");
    }
}

pub fn configure_services(
    root: &Path,
    credentials: &Credentials,
    address: SocketAddr,
    services: &[&str],
) -> SocketAddr {
    let file = |name: &str| credentials.directory.join(name);
    let services = services
        .iter()
        .map(|name| ((*name).to_owned(), file(&format!("{name}.pem"))))
        .collect::<BTreeMap<_, _>>();
    let config = serde_json::json!({
        "bind": address,
        "certificate": file("node.pem"),
        "private_key": file("node.key"),
        "client_ca": file("ca.pem"),
        "services": services,
    });
    fs::write(root.join("services.json"), config.to_string()).expect("services");
    address
}
