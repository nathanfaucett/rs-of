use std::{env, io, path::Path};

use cli::shutdown_signal;
use data_node::device_key;
use env_logger::Env;
use tokio::runtime::Builder;
use tokio_util::sync::CancellationToken;

fn main() -> io::Result<()> {
    env_logger::Builder::from_env(Env::default().default_filter_or("warn,data_node=info")).init();
    let args = env::args().collect::<Vec<_>>();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [_, "run", root] => {
            let key = device_key(Path::new(root), false)?;
            let root = root.to_owned();
            block_on(async move {
                let shutdown = CancellationToken::new();
                tokio::spawn(shutdown_signal(shutdown.clone()));
                data_node::run(Path::new(&root), key, shutdown).await
            })
        }
        [_, "join", root, invitation, name] => {
            let key = device_key(Path::new(root), true)?;
            println!("Public key {}", key.public());
            println!("Compare this key in Management, then confirm the device there.");
            let (root, invitation, name) =
                (root.to_owned(), invitation.to_owned(), name.to_owned());
            block_on(
                async move { data_node::join(Path::new(&root), key, &invitation, &name).await },
            )?;
            println!("Pairing complete");
            Ok(())
        }
        [_, "status", root] => {
            print!("{}", data_node::status(Path::new(root))?);
            Ok(())
        }
        [_, "identity", root] => {
            println!("{}", device_key(Path::new(root), true)?.public());
            Ok(())
        }
        _ => Err(io::Error::other(
            "usage: data-node (identity ROOT | join ROOT INVITATION NAME | run ROOT | status ROOT)",
        )),
    }
}

/// Embedded SQL needs more than Tokio's default stack, so the Node runs on a worker.
fn block_on(work: impl Future<Output = io::Result<()>> + Send + 'static) -> io::Result<()> {
    Builder::new_multi_thread()
        .worker_threads(2)
        .thread_stack_size(64 * 1024 * 1024)
        .enable_all()
        .build()?
        .block_on(async { tokio::spawn(work).await.map_err(io::Error::other)? })
}
