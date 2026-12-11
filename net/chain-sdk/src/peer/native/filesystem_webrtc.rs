use file_system::{
    FileHandle, FileHandleId, FileOperation, FileResponse, FileSystem, MemoryNetwork, OpenRequest,
    OperationControl, RemoteOperation, SyncMessage, Transport,
};
use iroh::EndpointId;
use serde::{Serialize, de::DeserializeOwned};
use tokio::sync::watch;
use tokio::time::{Instant, sleep_until};

use crate::admission::{authenticate, verifying_key};
use crate::webrtc::{FilesystemExchange, NativeWebRtc};
use crate::{ChainError, ChainTransport, SyncTransport, Uuid};

use super::{NativeChainError, NativeChainPeer, RegisteredFilesystem, SESSION_TIMEOUT, transport};

const CHUNK: u32 = 128 * 1024;
const MAX_CONTENT: u64 = 64 * 1024 * 1024;
const DONE: &[u8] = b"filesystem-complete";

impl NativeChainPeer {
    /// Answers a browser filesystem exchange over a fresh WebRTC connection.
    /// The browser requests the exact registered store and either metadata or read-only content.
    ///
    /// # Errors
    /// Rejects unapproved peers, the wrong registration, disallowed operations, and failed exchanges.
    pub async fn serve_webrtc_filesystem(
        &self,
        rtc: NativeWebRtc,
        remote: EndpointId,
        store: Uuid,
        exchange: FilesystemExchange,
        answer: Option<String>,
    ) -> Result<(), NativeChainError> {
        let registration = self
            .trust
            .filesystems
            .get(&store)
            .ok_or(ChainError::Denied)?;
        let peer = &self.trust.peer;
        let key = *remote.as_bytes();
        let mut approval = peer.approval(key)?;
        let _permit = self.outbound.try_acquire().map_err(|_| ChainError::Busy)?;
        let deadline = Instant::now() + SESSION_TIMEOUT;
        let local = self.addr().id;
        let role = peer.role(key);
        let setup = async {
            let mut wire = rtc.filesystem_wire(peer, key, answer).await?;
            authenticate(
                &mut wire,
                role,
                peer.chain,
                &peer.protocol,
                &peer.key,
                &verifying_key(key)?,
            )
            .await?;
            let claim = exchange.claim(store);
            if receive(&mut wire).await? != claim {
                return Err(ChainError::Denied.into());
            }
            let fs = match exchange {
                FilesystemExchange::Metadata => {
                    FileSystem::open_replica(&registration.root, local).await
                }
                FilesystemExchange::Content => {
                    FileSystem::open_existing(&registration.root, local).await
                }
            }
            .map_err(transport)?;
            wire.send(claim.to_vec()).await.map_err(transport)?;
            Ok::<_, NativeChainError>((wire, fs))
        };
        let (mut wire, fs) = bounded(&mut approval, deadline, setup).await?;
        match exchange {
            FilesystemExchange::Metadata => {
                metadata(
                    &fs,
                    &mut wire,
                    (local, remote),
                    registration,
                    approval.clone(),
                    deadline,
                )
                .await?;
            }
            FilesystemExchange::Content => {
                let work = content(&fs, &mut wire, remote, registration, approval.clone());
                bounded(&mut approval, deadline, work).await?;
            }
        }
        bounded(&mut approval, deadline, async {
            wire.finish(role).await.map_err(transport)
        })
        .await
    }
}

async fn bounded<T>(
    approval: &mut watch::Receiver<()>,
    deadline: Instant,
    work: impl Future<Output = Result<T, NativeChainError>>,
) -> Result<T, NativeChainError> {
    tokio::select! {
        biased;
        _ = approval.changed() => Err(ChainError::Denied.into()),
        () = sleep_until(deadline) => Err(NativeChainError::Transport),
        result = work => result,
    }
}

async fn metadata(
    fs: &FileSystem<EndpointId>,
    wire: &mut impl SyncTransport<Error = std::io::Error>,
    (local, remote): (EndpointId, EndpointId),
    registration: &RegisteredFilesystem,
    mut approval: watch::Receiver<()>,
    deadline: Instant,
) -> Result<(), NativeChainError> {
    let network = MemoryNetwork::new(2);
    let ingress = network.transport(remote);
    let transport_local = network.transport(local);
    let mut outgoing = ingress.subscribe();
    let policy = registration.policy.clone();
    let active = approval.clone();
    let control = OperationControl::new(move |peer, operation| {
        let decision = policy(peer, operation);
        let approval = active.clone();
        Box::pin(async move { live(approval, decision).await })
    });
    let sync = fs
        .metadata_sync(transport_local)
        .with_operation_control(control.clone());
    let drive = async {
        for _ in 0..2 {
            let frame: SyncMessage<EndpointId> = decode(&receive(wire).await?)?;
            ingress.send(local, frame).await.map_err(transport)?;
            let (_, response) = outgoing.recv().await.map_err(transport)?;
            send(wire, &response).await?;
        }
        Ok::<_, NativeChainError>(())
    };
    // Stop network waits on denial, but do not drop an already admitted metadata commit.
    let reconcile = async {
        let result = sync.reconcile_once(remote, false).await.map_err(transport);
        if result.is_err() {
            control.cancel();
        }
        result
    };
    let drive = async {
        let result = bounded(&mut approval, deadline, async {
            tokio::select! {
                biased;
                () = control.cancelled() => Err(ChainError::Denied.into()),
                result = drive => result,
            }
        })
        .await;
        if result.is_err() {
            control.cancel();
        }
        result
    };
    let (reconciled, delivered) = tokio::join!(reconcile, drive);
    delivered.and(reconciled)
}

async fn content(
    fs: &FileSystem<EndpointId>,
    wire: &mut impl SyncTransport<Error = std::io::Error>,
    remote: EndpointId,
    registration: &RegisteredFilesystem,
    approval: watch::Receiver<()>,
) -> Result<(), NativeChainError> {
    let first = receive(wire).await?;
    if first == DONE {
        return Ok(());
    }
    let request: FileOperation = decode(&first)?;
    let FileOperation::Open(OpenRequest {
        path,
        revision: Some(revision),
    }) = &request
    else {
        return Err(ChainError::Denied.into());
    };
    let path = path.clone();
    let revision = *revision;
    admit(registration, remote, &path, request, approval.clone()).await?;
    let entry = fs.entry(&path).await.map_err(transport)?;
    if entry.meta.revision != revision
        || fs.local_content_len(&path).await.map_err(transport)? > MAX_CONTENT
    {
        return Err(ChainError::Denied.into());
    }
    let mut file = fs
        .open_handle(OpenRequest {
            path: path.clone(),
            revision: Some(revision),
        })
        .await
        .map_err(transport)?;
    let handle = FileHandleId(Uuid::new_v4());
    send(
        wire,
        &[FileResponse::Opened {
            handle: handle.clone(),
            entry,
            revision,
        }],
    )
    .await?;
    let mut position = 0;
    let mut eof = false;
    loop {
        let operation = decode(&receive(wire).await?)?;
        match &operation {
            FileOperation::Read {
                handle: id,
                offset,
                length,
            } if *id == handle
                && *offset == position
                && !eof
                && (1..=file_system::MAX_FILE_READ_LENGTH).contains(length) =>
            {
                let length = (*length).min(CHUNK);
                admit(registration, remote, &path, operation, approval.clone()).await?;
                let bytes = file.read(position, length).await.map_err(transport)?;
                eof = bytes.is_empty();
                position += bytes.len() as u64;
                if position > MAX_CONTENT {
                    return Err(ChainError::Denied.into());
                }
                send(
                    wire,
                    &[
                        FileResponse::<EndpointId>::ReadChunk(bytes),
                        FileResponse::ReadEnd,
                    ],
                )
                .await?;
            }
            FileOperation::Close { handle: id } if *id == handle && eof => {
                admit(registration, remote, &path, operation, approval).await?;
                file.close().await.map_err(transport)?;
                send(wire, &[FileResponse::<EndpointId>::Closed]).await?;
                break;
            }
            _ => return Err(ChainError::Denied.into()),
        }
    }
    if receive(wire).await? != DONE {
        return Err(ChainError::Denied.into());
    }
    Ok(())
}

async fn admit(
    registration: &RegisteredFilesystem,
    remote: EndpointId,
    path: &str,
    operation: FileOperation,
    approval: watch::Receiver<()>,
) -> Result<(), NativeChainError> {
    if !live(
        approval,
        (registration.policy)(
            remote,
            RemoteOperation::Session {
                operation,
                path: Some(path.to_owned()),
            },
        ),
    )
    .await
    {
        return Err(ChainError::Denied.into());
    }
    Ok(())
}

async fn live(mut approval: watch::Receiver<()>, decision: impl Future<Output = bool>) -> bool {
    tokio::select! {
        biased;
        _ = approval.changed() => false,
        allowed = decision => allowed && approval.has_changed().is_ok_and(|changed| !changed),
    }
}

async fn receive(
    wire: &mut impl SyncTransport<Error = std::io::Error>,
) -> Result<Vec<u8>, NativeChainError> {
    wire.receive().await.map_err(transport)
}

fn decode<T: DeserializeOwned>(frame: &[u8]) -> Result<T, NativeChainError> {
    serde_json::from_slice(frame).map_err(transport)
}

async fn send(
    wire: &mut impl SyncTransport<Error = std::io::Error>,
    value: &impl Serialize,
) -> Result<(), NativeChainError> {
    wire.send(serde_json::to_vec(value).map_err(transport)?)
        .await
        .map_err(transport)
}
