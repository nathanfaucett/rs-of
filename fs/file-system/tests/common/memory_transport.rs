use std::{
    collections::BTreeMap,
    error::Error as StdError,
    fmt,
    future::ready,
    sync::{Arc, Mutex},
};

#[cfg(test)]
use super::file_system_crate as file_system;
use bytes::Bytes;
use tokio::sync::{Mutex as AsyncMutex, broadcast, mpsc};

use ofdb_platform::{MaybeSend, MaybeSync};

use super::{
    FileHandle, FileHandleId, FileOperation, FileResponse, FileServiceError, FileSessionService,
    OpenRequest, ScanPage, SessionRequest,
};

struct MemoryPeer<PeerId> {
    sessions: broadcast::Sender<SessionRequest<PeerId>>,
}

struct MemoryNetworkState<PeerId> {
    peers: Mutex<BTreeMap<PeerId, MemoryPeer<PeerId>>>,
    capacity: usize,
}

pub struct MemoryNetwork<PeerId> {
    state: Arc<MemoryNetworkState<PeerId>>,
}

impl<PeerId> fmt::Debug for MemoryNetwork<PeerId> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoryNetwork")
            .field("capacity", &self.state.capacity)
            .finish_non_exhaustive()
    }
}

impl<PeerId> Clone for MemoryNetwork<PeerId> {
    fn clone(&self) -> Self {
        Self {
            state: Arc::clone(&self.state),
        }
    }
}

impl<PeerId> MemoryNetwork<PeerId> {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            state: Arc::new(MemoryNetworkState {
                peers: Mutex::new(BTreeMap::new()),
                capacity,
            }),
        }
    }
}

impl<PeerId: Clone + Ord> MemoryNetwork<PeerId> {
    /// Creates a transport for one in-memory peer.
    ///
    /// # Panics
    ///
    /// Panics if the network lock is poisoned.
    #[must_use]
    pub fn transport(&self, peer: PeerId) -> MemoryTransport<PeerId> {
        let sessions = broadcast::channel(self.state.capacity).0;
        self.state
            .peers
            .lock()
            .expect("memory network lock poisoned")
            .insert(peer.clone(), MemoryPeer { sessions });
        MemoryTransport {
            peer,
            network: self.clone(),
        }
    }
}

#[derive(Debug)]
pub enum MemoryTransportError {
    UnknownPeer,
    SessionClosed,
    Service(FileServiceError),
}
impl fmt::Display for MemoryTransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnknownPeer => "memory transport peer was not found",
            Self::SessionClosed => "file session closed",
            Self::Service(_) => "file service request failed",
        })
    }
}
impl StdError for MemoryTransportError {}

pub struct MemoryTransport<PeerId> {
    peer: PeerId,
    network: MemoryNetwork<PeerId>,
}

impl<PeerId> fmt::Debug for MemoryTransport<PeerId> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoryTransport").finish_non_exhaustive()
    }
}

impl<PeerId: Clone> Clone for MemoryTransport<PeerId> {
    fn clone(&self) -> Self {
        Self {
            peer: self.peer.clone(),
            network: self.network.clone(),
        }
    }
}

impl<PeerId> FileSessionService<PeerId> for MemoryTransport<PeerId>
where
    PeerId: Clone + Ord + MaybeSend + MaybeSync + 'static,
{
    type Error = MemoryTransportError;
    fn peers(&self) -> Vec<PeerId> {
        self.network
            .state
            .peers
            .lock()
            .expect("memory network lock poisoned")
            .keys()
            .filter(|p| *p != &self.peer)
            .cloned()
            .collect()
    }
    type Handle = MemoryFileHandle<PeerId>;
    fn open(
        &self,
        peer: PeerId,
        request: OpenRequest,
    ) -> impl Future<Output = Result<Self::Handle, Self::Error>> + MaybeSend {
        ready(self.open_sync(peer, request))
    }
    fn subscribe_file_sessions(&self) -> broadcast::Receiver<SessionRequest<PeerId>> {
        self.network
            .state
            .peers
            .lock()
            .expect("memory network lock poisoned")
            .get(&self.peer)
            .expect("memory transport is not registered")
            .sessions
            .subscribe()
    }

    fn allocate_handle(&self, _: &PeerId, request: &OpenRequest) -> FileHandleId {
        deterministic_handle(&request.path, request.revision)
    }
}

impl<PeerId> MemoryTransport<PeerId>
where
    PeerId: Clone + Ord + MaybeSend + MaybeSync + 'static,
{
    fn open_sync(
        &self,
        peer: PeerId,
        request: OpenRequest,
    ) -> Result<MemoryFileHandle<PeerId>, MemoryTransportError> {
        let revision = request.revision.unwrap_or_else(uuid::Uuid::now_v7);
        let handle = deterministic_handle(&request.path, request.revision);
        let sender = self
            .network
            .state
            .peers
            .lock()
            .expect("memory network lock poisoned")
            .get(&peer)
            .map(|p| p.sessions.clone())
            .ok_or(MemoryTransportError::UnknownPeer)?;
        let (tx, _rx) = mpsc::channel(self.network.state.capacity);
        sender
            .send((self.peer.clone(), FileOperation::Open(request), tx))
            .map_err(|_error| MemoryTransportError::SessionClosed)?;
        Ok(MemoryFileHandle {
            transport: self.clone(),
            peer,
            handle,
            revision,
        })
    }

    fn start_request(
        &self,
        peer: &PeerId,
        operation: FileOperation,
    ) -> Result<mpsc::Receiver<FileResponse<PeerId>>, MemoryTransportError> {
        let sender = self
            .network
            .state
            .peers
            .lock()
            .expect("memory network lock poisoned")
            .get(peer)
            .map(|p| p.sessions.clone())
            .ok_or(MemoryTransportError::UnknownPeer)?;
        let (tx, rx) = mpsc::channel(self.network.state.capacity);
        sender
            .send((self.peer.clone(), operation, tx))
            .map_err(|_error| MemoryTransportError::SessionClosed)?;
        Ok(rx)
    }

    async fn collect(mut rx: mpsc::Receiver<FileResponse<PeerId>>) -> Vec<FileResponse<PeerId>> {
        let mut responses = Vec::new();
        while let Some(response) = rx.recv().await {
            let end = matches!(
                response,
                FileResponse::ReadEnd
                    | FileResponse::Opened { .. }
                    | FileResponse::Written { .. }
                    | FileResponse::Page(_)
                    | FileResponse::Closed
                    | FileResponse::Error(_)
            );
            responses.push(response);
            if end {
                break;
            }
        }
        responses
    }

    async fn request(
        &self,
        peer: &PeerId,
        operation: FileOperation,
    ) -> Result<Vec<FileResponse<PeerId>>, MemoryTransportError> {
        Ok(Self::collect(self.start_request(peer, operation)?).await)
    }
}

fn deterministic_handle(path: &str, revision: Option<uuid::Uuid>) -> FileHandleId {
    let mut bytes = [0_u8; 16];
    for (index, byte) in path.as_bytes().iter().enumerate() {
        bytes[index % 16] = bytes[index % 16]
            .wrapping_add(*byte)
            .rotate_left(u32::try_from(index % 8).expect("rotation is at most seven"));
    }
    if let Some(revision) = revision {
        for (index, byte) in revision.as_bytes().iter().enumerate() {
            bytes[index] ^= *byte;
        }
    }
    FileHandleId(uuid::Uuid::from_bytes(bytes))
}

pub struct MemoryFileHandle<PeerId> {
    transport: MemoryTransport<PeerId>,
    peer: PeerId,
    handle: FileHandleId,
    revision: uuid::Uuid,
}

impl<PeerId> fmt::Debug for MemoryFileHandle<PeerId> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoryFileHandle")
            .field("handle", &self.handle)
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

impl<PeerId> FileHandle<PeerId> for MemoryFileHandle<PeerId>
where
    PeerId: Clone + Ord + MaybeSend + MaybeSync + 'static,
{
    type Error = MemoryTransportError;
    fn read(
        &mut self,
        offset: u64,
        length: u32,
    ) -> super::FileFuture<'_, Result<Bytes, Self::Error>> {
        let receiver = match self.transport.start_request(
            &self.peer,
            FileOperation::Read {
                handle: self.handle.clone(),
                offset,
                length,
            },
        ) {
            Ok(receiver) => receiver,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        Box::pin(async move {
            let responses = MemoryTransport::collect(receiver).await;
            let mut bytes = Vec::new();
            let mut completed = false;
            for response in responses {
                match response {
                    FileResponse::ReadChunk(chunk) => bytes.extend_from_slice(&chunk),
                    FileResponse::ReadEnd => completed = true,
                    FileResponse::Error(error) => return Err(MemoryTransportError::Service(error)),
                    _ => {}
                }
            }
            if !completed {
                return Err(MemoryTransportError::SessionClosed);
            }
            Ok(Bytes::from(bytes))
        })
    }
    fn write(
        &mut self,
        offset: u64,
        data: Bytes,
    ) -> super::FileFuture<'_, Result<u32, Self::Error>> {
        Box::pin(async move {
            let response = self
                .transport
                .request(
                    &self.peer,
                    FileOperation::Write {
                        handle: self.handle.clone(),
                        expected_revision: self.revision,
                        offset,
                        data,
                    },
                )
                .await?;
            match response.into_iter().next() {
                Some(FileResponse::Written { count, revision }) => {
                    self.revision = revision;
                    Ok(count)
                }
                Some(FileResponse::Error(error)) => Err(MemoryTransportError::Service(error)),
                _ => Err(MemoryTransportError::SessionClosed),
            }
        })
    }
    fn scan(
        &mut self,
        cursor: Option<String>,
        limit: u32,
    ) -> super::FileFuture<'_, Result<ScanPage<PeerId>, Self::Error>> {
        Box::pin(async move {
            let response = self
                .transport
                .request(
                    &self.peer,
                    FileOperation::Scan {
                        handle: self.handle.clone(),
                        cursor,
                        limit,
                    },
                )
                .await?;
            match response.into_iter().next() {
                Some(FileResponse::Page(page)) => Ok(page),
                Some(FileResponse::Error(error)) => Err(MemoryTransportError::Service(error)),
                _ => Err(MemoryTransportError::SessionClosed),
            }
        })
    }
    fn close(self: Box<Self>) -> super::FileFuture<'static, Result<(), Self::Error>> {
        Box::pin(async move {
            let response = self
                .transport
                .request(
                    &self.peer,
                    FileOperation::Close {
                        handle: self.handle,
                    },
                )
                .await?;
            match response.into_iter().next() {
                Some(FileResponse::Closed) => Ok(()),
                Some(FileResponse::Error(error)) => Err(MemoryTransportError::Service(error)),
                _ => Err(MemoryTransportError::SessionClosed),
            }
        })
    }
}

#[derive(Clone)]
struct MetadataFrames {
    send: mpsc::Sender<Vec<u8>>,
    recv: Arc<AsyncMutex<mpsc::Receiver<Vec<u8>>>>,
}
impl file_system::OrderedFrames for MetadataFrames {
    async fn send(&self, frame: Vec<u8>) -> Result<(), file_system::Error> {
        self.send
            .send(frame)
            .await
            .map_err(|_send_error| file_system::Error::Offline)
    }
    async fn receive(&self, max_bytes: usize) -> Result<Vec<u8>, file_system::Error> {
        let frame = self
            .recv
            .lock()
            .await
            .recv()
            .await
            .ok_or(file_system::Error::Offline)?;
        if frame.len() > max_bytes {
            return Err(file_system::Error::SyncFrameTooLarge);
        }
        Ok(frame)
    }
    fn check(&self) -> Result<(), file_system::Error> {
        Ok(())
    }
}

pub async fn exchange_metadata(
    left: &file_system::FileSystem<u8>,
    left_id: u8,
    right: &file_system::FileSystem<u8>,
    right_id: u8,
) {
    let (out, input) = mpsc::channel(1);
    let (back, output) = mpsc::channel(1);
    let a = MetadataFrames {
        send: out,
        recv: Arc::new(AsyncMutex::new(output)),
    };
    let b = MetadataFrames {
        send: back,
        recv: Arc::new(AsyncMutex::new(input)),
    };
    tokio::try_join!(
        Box::pin(file_system::exchange_ordered_metadata_selected(
            left,
            right_id,
            a,
            super::allow_all(),
            file_system::SyncRole::Initiator,
            file_system::SyncConfig::default(),
            None,
        )),
        Box::pin(file_system::exchange_ordered_metadata_selected(
            right,
            left_id,
            b,
            super::allow_all(),
            file_system::SyncRole::Responder,
            file_system::SyncConfig::default(),
            None,
        )),
    )
    .expect("metadata exchange");
}
