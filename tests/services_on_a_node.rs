//! Real service processes that keep their data on a separate Node process.
//!
//! This test has no harness. The same executable runs each service and the Node, so the test
//! needs no separately built binary.
#![allow(
    clippy::large_futures,
    reason = "system test drives whole service run futures and client paths"
)]
#![cfg(unix)]

#[allow(dead_code, reason = "shared fixtures of the data-node service tests")]
#[path = "../services/data-node/tests/services/support.rs"]
mod node;
#[path = "services_on_a_node/scenario.rs"]
mod scenario;
#[path = "services_on_a_node/signed_in.rs"]
mod signed_in;
#[allow(
    dead_code,
    unused_imports,
    unreachable_pub,
    reason = "shared fixtures of the owner boundary tests"
)]
mod support;

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{self, Command},
};

use cli::shutdown_signal;
use data_node::device_key;
use device_server::cli::run as device;
use idp_server::cli::run as idp;
use iroh::SecretKey;
use management_server::cli as management;
use storage_server::cli as storage;
use tokio::runtime::Builder;
use tokio_util::sync::CancellationToken;

pub const PROCESS: &str = "OF_TEST_PROCESS";
const STACK: usize = 64 * 1024 * 1024;

fn executable() -> PathBuf {
    env::current_exe().expect("test executable")
}

#[must_use]
pub fn node_command() -> Command {
    let mut command = Command::new(executable());
    command.env(PROCESS, "node");
    command
}

fn main() -> io::Result<()> {
    let Ok(process) = env::var(PROCESS) else {
        if env::args().any(|argument| argument == "--list") {
            return Ok(());
        }
        node::on_large_stack(scenario::services_keep_their_data_on_a_node());
        println!("test services_keep_their_data_on_a_node ... ok");
        return Ok(());
    };
    if process == "deployment" {
        node::on_large_stack(scenario::serve_a_browser());
        return Ok(());
    }
    Builder::new_multi_thread()
        .worker_threads(2)
        .thread_stack_size(STACK)
        .enable_all()
        .build()?
        .block_on(async move { tokio::spawn(run(process)).await.map_err(io::Error::other)? })
}

async fn run(process: String) -> io::Result<()> {
    match process.as_str() {
        "idp" => idp::run().await,
        "management" => management::run().await,
        "device" => device::run().await,
        "storage" => storage::run().await,
        "node" => run_node().await,
        _ => process::exit(2),
    }
}

async fn run_node() -> io::Result<()> {
    let args = env::args().collect::<Vec<_>>();
    let root = Path::new(&args[2]);
    let key = root.join("device.key");
    if args[1] == "identity" {
        fs::create_dir_all(root)?;
        let secret = SecretKey::generate();
        fs::write(&key, secret.to_bytes())?;
        println!("{}", secret.public());
        return Ok(());
    }
    if args[1] == "join" {
        let secret = device_key(root, true)?;
        println!("{}", secret.public());
        return data_node::join(root, secret, &args[3], &args[4]).await;
    }
    let key = SecretKey::try_from(&*fs::read(&key)?).map_err(io::Error::other)?;
    let shutdown = CancellationToken::new();
    tokio::spawn(shutdown_signal(shutdown.clone()));
    data_node::run(root, key, shutdown).await
}
