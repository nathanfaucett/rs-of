use std::{
    env, fs,
    io::{self, Write},
    path::Path,
};

use env_logger::Env;
use iroh::SecretKey;
use tokio::{runtime::Builder, signal::ctrl_c};
use tokio_util::sync::CancellationToken;

fn identity(root: &Path, create: bool) -> io::Result<SecretKey> {
    if create {
        fs::create_dir_all(root)?;
    }
    let path = root.join("device.key");
    if create && !path.try_exists()? {
        let key = SecretKey::generate();
        let mut options = fs::OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600)
        };
        let mut file = options.write(true).create_new(true).open(&path)?;
        file.write_all(&key.to_bytes())?;
        file.sync_all()?;
    }
    let bytes = fs::read(path)?.try_into().map_err(|bytes: Vec<u8>| {
        io::Error::other(format!("device key has {} bytes, expected 32", bytes.len()))
    })?;
    Ok(SecretKey::from_bytes(&bytes))
}

fn main() -> io::Result<()> {
    let args = env::args().collect::<Vec<_>>();
    match args.as_slice() {
        [_, action, root] if action == "run" => run(Path::new(root)),
        [_, action, root] if action == "identity" => {
            println!("{}", identity(Path::new(root), true)?.public());
            Ok(())
        }
        _ => Err(io::Error::other("usage: data-node (identity|run) ROOT")),
    }
}

fn run(root: &Path) -> io::Result<()> {
    env_logger::Builder::from_env(Env::default().default_filter_or("info")).init();
    let key = identity(root, false)?;
    let root = root.to_owned();
    // Embedded SQL needs more than Tokio's default stack, so the Node also runs on a worker.
    let runtime = Builder::new_multi_thread()
        .worker_threads(2)
        .thread_stack_size(64 * 1024 * 1024)
        .enable_all()
        .build()?;
    runtime.block_on(async move {
        let shutdown = CancellationToken::new();
        let signal = shutdown.clone();
        tokio::spawn(async move {
            let _ = ctrl_c().await;
            signal.cancel();
        });
        tokio::spawn(async move { data_node::run(&root, key, shutdown).await })
            .await
            .map_err(io::Error::other)?
    })
}
