use std::io;
use std::sync::Arc;
use std::time::Duration;

use btree::{BTree, BTreeError, BTreeResult};
use kv::KvStore;
use redis_protocol::resp2::types::OwnedFrame as Frame;
use tokio::io::BufReader;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;
use tokio::time::timeout;

use crate::redis_command::{Command, error, execute, parse, simple};
use crate::redis_frame;
use crate::server::{current_time_millis, storage_error_kind};

const MAX_CONNECTIONS: usize = 32;
const MAX_REQUESTS: usize = 4096;
const MAX_QUEUED: usize = 8;
const IO_TIMEOUT: Duration = Duration::from_secs(30);

/// Serves the RESP2 KV subset on a loopback TCP listener.
///
/// The caller configures cumulative backend work limits before each transaction.
///
/// # Errors
///
/// Returns an error if the listener is not on loopback or cannot accept connections.
pub async fn serve_redis<S>(
    listener: TcpListener,
    store: KvStore<S>,
    configure: impl Fn(&mut S::Transaction) -> BTreeResult<()> + Copy + Send + Sync + 'static,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> io::Result<()>
where
    S: BTree<Vec<u8>, Vec<u8>> + Send + Sync + 'static,
{
    if !listener.local_addr()?.ip().is_loopback() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Redis requires a loopback listener",
        ));
    }
    let store = Arc::new(store);
    let mut connections = JoinSet::new();
    tokio::pin!(shutdown);
    loop {
        tokio::select! {
            biased;
            () = &mut shutdown => break,
            _ = connections.join_next(), if !connections.is_empty() => {}
            accepted = listener.accept() => {
                let (socket, _) = accepted?;
                if connections.len() < MAX_CONNECTIONS {
                    let store = Arc::clone(&store);
                    connections.spawn(async move { connection(socket, &store, configure).await });
                }
            }
        }
    }
    connections.shutdown().await;
    Ok(())
}

async fn connection<S>(
    mut socket: TcpStream,
    store: &KvStore<S>,
    configure: impl Fn(&mut S::Transaction) -> BTreeResult<()> + Copy,
) -> io::Result<()>
where
    S: BTree<Vec<u8>, Vec<u8>>,
{
    let (read, mut write) = socket.split();
    let mut reader = BufReader::new(read);
    let mut queue = None;
    for _ in 0..MAX_REQUESTS {
        let fields = match timeout(IO_TIMEOUT, redis_frame::read(&mut reader)).await? {
            Ok(Some(fields)) => fields,
            Ok(None) => break,
            Err(_) => {
                timeout(
                    IO_TIMEOUT,
                    redis_frame::write(&mut write, error("ERR invalid or oversized RESP2 request")),
                )
                .await??;
                break;
            }
        };
        let reply = dispatch(store, configure, &mut queue, parse(fields)).await;
        timeout(IO_TIMEOUT, redis_frame::write(&mut write, reply)).await??;
    }
    Ok(())
}

#[derive(Default)]
struct Queue {
    commands: Vec<Command>,
    failed: bool,
}

async fn dispatch<S>(
    store: &KvStore<S>,
    configure: impl Fn(&mut S::Transaction) -> BTreeResult<()>,
    queue: &mut Option<Queue>,
    command: Result<Command, &'static str>,
) -> Frame
where
    S: BTree<Vec<u8>, Vec<u8>>,
{
    match command {
        Ok(Command::Multi) if queue.is_some() => error("ERR MULTI calls cannot be nested"),
        Ok(Command::Multi) => {
            *queue = Some(Queue::default());
            simple("OK")
        }
        Ok(Command::Discard) => match queue.take() {
            Some(_) => simple("OK"),
            None => error("ERR DISCARD without MULTI"),
        },
        Ok(Command::Exec) => match queue.take() {
            Some(queue) if queue.failed => error("EXECABORT transaction discarded"),
            Some(queue) => run(store, configure, queue.commands, true).await,
            None => error("ERR EXEC without MULTI"),
        },
        Err(message) => {
            if let Some(queue) = queue {
                queue.failed = true;
            }
            error(message)
        }
        Ok(command) => {
            if let Some(queue) = queue {
                if queue.commands.len() == MAX_QUEUED {
                    queue.failed = true;
                    return error("LIMIT transaction exceeds 8 commands");
                }
                queue.commands.push(command);
                simple("QUEUED")
            } else if let Command::Ping(message) = command {
                crate::redis_command::pong(message)
            } else {
                run(store, configure, vec![command], false).await
            }
        }
    }
}

async fn run<S>(
    store: &KvStore<S>,
    configure: impl FnOnce(&mut S::Transaction) -> BTreeResult<()>,
    commands: Vec<Command>,
    batch: bool,
) -> Frame
where
    S: BTree<Vec<u8>, Vec<u8>>,
{
    let mut tx = match store.transaction_with(configure).await {
        Ok(tx) => tx,
        Err(error) => return storage_error(&error),
    };
    let Ok(now) = current_time_millis() else {
        return match tx.rollback().await {
            Ok(()) => error("KVERR Internal clock unavailable"),
            Err(_) => error("KVERR RollbackFailed rollback failed"),
        };
    };
    let mut replies = Vec::with_capacity(commands.len());
    for command in commands {
        match execute(&mut tx, command, now).await {
            Ok(reply) => replies.push(reply),
            Err(err) => {
                return match tx.rollback().await {
                    Ok(()) => storage_error(&err),
                    Err(_) => error("KVERR RollbackFailed rollback failed"),
                };
            }
        }
    }
    if let Err(err) = tx.commit().await {
        if matches!(err, BTreeError::Conflict) {
            return storage_error(&err);
        }
        return error(&format!(
            "KVERR {:?} commit outcome unknown",
            storage_error_kind(&err)
        ));
    }
    if batch {
        Frame::Array(replies)
    } else {
        replies.pop().expect("single command has one reply")
    }
}

fn storage_error(err: &BTreeError) -> Frame {
    error(&format!(
        "KVERR {:?} storage operation failed",
        storage_error_kind(err)
    ))
}
