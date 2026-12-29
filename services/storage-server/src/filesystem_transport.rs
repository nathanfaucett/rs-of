#![allow(
    clippy::manual_let_else,
    reason = "match for destructuring with error handling"
)]
#![allow(clippy::option_if_let_else, reason = "explicit if-else for clarity")]
#![allow(
    clippy::cast_possible_truncation,
    reason = "frame length fits in u32 for protocol"
)]
use std::{
    collections::BTreeMap,
    io::{Error, ErrorKind},
    pin::Pin,
    sync::{
        Arc, Mutex as StdMutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};

use iroh::{
    EndpointId,
    endpoint::{Connection, RecvStream, SendStream},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tokio::{
    io::AsyncWriteExt,
    sync::{Mutex as TokioMutex, broadcast, mpsc, watch},
};

use file_system::{
    CatalogEntry, FileFuture, FileHandle, FileHandleId, FileOperation, FileResponse,
    FileServiceError, FileSessionService, MAX_FILE_READ_LENGTH, MAX_FILESYSTEM_SYNC_FRAME_SIZE,
    OpenRequest, OrderedFrames, ScanPage, SessionRequest,
};

use crate::sync_limits::SESSION_TIMEOUT;

pub const FILESYSTEM_STREAM_KIND: u8 = 2;

const IROH_FILE_PROTOCOL_VERSION: u8 = 5;
// Postcard variant and byte length, plus the Iroh stream length prefix.
const METADATA_ENVELOPE_BYTES: usize = 4 + size_of::<u32>();

const MAX_PENDING_RESPONSES: usize = 1;

const MAX_READ_RESPONSE_CHUNK_BYTES: usize = MAX_FILESYSTEM_SYNC_FRAME_SIZE - 1024;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct IrohResourceDescriptor {
    pub owner_subject: String,
    pub application_id: String,
    pub filesystem_id: String,
}

#[derive(Serialize, Deserialize)]
#[serde(bound(serialize = "P: Serialize", deserialize = "P: Ord + Deserialize<'de>"))]
enum WireMessage<P> {
    Hello {
        version: u8,
        resource: IrohResourceDescriptor,
        deleted: bool,
    },
    Metadata(Vec<u8>),
    Request {
        id: u64,
        operation: FileOperation,
    },
    Response {
        id: u64,
        response: FileResponse<P>,
    },
    MetadataWake,
    Catalog(CatalogEntry),
}

type FrameAuthorizer = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = bool> + Send>> + Send + Sync>;

struct Inner {
    peer: EndpointId,
    authorize_frame: Option<FrameAuthorizer>,
    outgoing: StdMutex<Option<mpsc::Sender<Vec<u8>>>>,
    metadata: TokioMutex<mpsc::Receiver<Vec<u8>>>,
    metadata_wake: watch::Sender<()>,
    catalog: watch::Sender<Option<CatalogEntry>>,
    initiator: bool,
    sessions: StdMutex<Option<broadcast::Sender<SessionRequest<EndpointId>>>>,
    sessions_ready: watch::Sender<bool>,
    pending: TokioMutex<BTreeMap<u64, mpsc::Sender<FileResponse<EndpointId>>>>,

    next_id: AtomicU64,
    transport_handles: AtomicUsize,
    shutdown: watch::Sender<bool>,
}

pub struct IrohFileTransport {
    inner: Arc<Inner>,
}

impl Clone for IrohFileTransport {
    fn clone(&self) -> Self {
        self.inner.transport_handles.fetch_add(1, Ordering::Relaxed);
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl Drop for IrohFileTransport {
    fn drop(&mut self) {
        if self.inner.transport_handles.fetch_sub(1, Ordering::AcqRel) == 1 {
            close_stream(&self.inner);
        }
    }
}

async fn closed(inner: &Inner) {
    let _ = inner.shutdown.subscribe().wait_for(|closed| *closed).await;
}

impl OrderedFrames for IrohFileTransport {
    async fn send(&self, frame: Vec<u8>) -> Result<(), file_system::Error> {
        self.enqueue(WireMessage::<EndpointId>::Metadata(frame))
            .await
            .map_err(file_system::Error::Io)
    }

    async fn receive(&self, max_bytes: usize) -> Result<Vec<u8>, file_system::Error> {
        let frame = tokio::select! {
            biased;
            () = closed(&self.inner) => Err(file_system::Error::Offline),
            frame = async { self.inner.metadata.lock().await.recv().await } => frame.ok_or(file_system::Error::Offline),
        }?;
        if frame.len() > max_bytes {
            return Err(file_system::Error::SyncFrameTooLarge);
        }
        Ok(frame)
    }

    fn check(&self) -> Result<(), file_system::Error> {
        if *self.inner.shutdown.borrow() {
            Err(file_system::Error::Offline)
        } else {
            Ok(())
        }
    }
}

#[derive(Clone)]
struct RoundFrames {
    transport: IrohFileTransport,
    first: Arc<StdMutex<Option<Vec<u8>>>>,
}

impl OrderedFrames for RoundFrames {
    async fn send(&self, frame: Vec<u8>) -> Result<(), file_system::Error> {
        self.transport.send(frame).await
    }

    async fn receive(&self, max_bytes: usize) -> Result<Vec<u8>, file_system::Error> {
        let first = self.first.lock().expect("first frame lock poisoned").take();
        if let Some(frame) = first {
            if frame.len() > max_bytes {
                return Err(file_system::Error::SyncFrameTooLarge);
            }
            return Ok(frame);
        }
        self.transport.receive(max_bytes).await
    }

    fn check(&self) -> Result<(), file_system::Error> {
        self.transport.check()
    }
}

impl IrohFileTransport {
    #[cfg(test)]
    pub async fn run_sync(
        self,
        fs: &file_system::FileSystem<EndpointId>,
        control: file_system::OperationControl<EndpointId>,
    ) -> Result<(), file_system::Error> {
        self.run_sync_with_verified(fs, control, None).await
    }

    pub(crate) async fn run_sync_with_verified(
        self,
        fs: &file_system::FileSystem<EndpointId>,
        control: file_system::OperationControl<EndpointId>,
        on_verified: Option<Arc<dyn Fn(String) + Send + Sync>>,
    ) -> Result<(), file_system::Error> {
        let sessions = fs.file_sessions(self.clone(), control.clone()).run();
        let metadata = self.run_metadata(fs, &control, on_verified);
        tokio::pin!(sessions, metadata);
        let (result, metadata_result) = tokio::select! {
            result = &mut metadata => {
                control.cancel();
                let _ = sessions.await;
                (None, result)
            },
            result = &mut sessions => {
                control.cancel();
                (Some(result), metadata.await)
            }
        };
        if matches!(&metadata_result, Err(file_system::Error::Io(error)) if error.kind() == ErrorKind::TimedOut)
        {
            self.close();
            return metadata_result;
        }
        if self.check().is_err() {
            return Ok(());
        }
        result.unwrap_or(metadata_result)
    }

    async fn run_metadata(
        &self,
        fs: &file_system::FileSystem<EndpointId>,
        control: &file_system::OperationControl<EndpointId>,
        on_verified: Option<Arc<dyn Fn(String) + Send + Sync>>,
    ) -> Result<(), file_system::Error> {
        use ofdb_kv::SyncRole;
        let mut changes = fs.subscribe_metadata_changes();
        let mut wake = self.inner.metadata_wake.subscribe();
        let mut config = crate::sync_limits::kv_sync_config();
        config.max_frame_bytes -= METADATA_ENVELOPE_BYTES;
        let role = if self.inner.initiator {
            SyncRole::Initiator
        } else {
            SyncRole::Responder
        };
        let mut responder_changes = fs.subscribe_metadata_changes();
        let notify = async {
            if self.inner.initiator {
                core::future::pending::<()>().await;
            }
            loop {
                if matches!(
                    responder_changes.recv().await,
                    Err(broadcast::error::RecvError::Closed)
                ) {
                    return Err(file_system::Error::Offline);
                }
                self.enqueue(WireMessage::<EndpointId>::MetadataWake)
                    .await?;
            }
        };
        let rounds = async {
            loop {
                let first = if self.inner.initiator {
                    None
                } else {
                    // The responder can stay idle between rounds. Its first frame starts the clock.
                    Some(tokio::select! {
                        biased;
                        () = control.cancelled() => return Err(file_system::Error::Cancelled),
                        frame = self.receive(config.max_frame_bytes) => frame?,
                    })
                };
                let frames = RoundFrames {
                    transport: self.clone(),
                    first: Arc::new(StdMutex::new(first)),
                };
                let before = if on_verified.is_some() {
                    fs.metadata_watermark().await.ok()
                } else {
                    None
                };
                let exchange = file_system::exchange_ordered_metadata(
                    fs,
                    self.inner.peer,
                    frames,
                    control.clone(),
                    role,
                    config,
                );
                tokio::pin!(exchange);
                tokio::select! {
                    biased;
                    () = tokio::time::sleep(SESSION_TIMEOUT) => {
                        control.cancel();
                        // A mutation that passed admission can finish before the stream closes.
                        let _ = exchange.await;
                        return Err(Error::new(ErrorKind::TimedOut, "filesystem metadata round deadline expired").into());
                    }
                    result = &mut exchange => result?,
                }
                if let Some(on_verified) = &on_verified
                    && let Some(watermark) = before
                    && fs
                        .metadata_watermark()
                        .await
                        .as_ref()
                        .is_ok_and(|after| *after == watermark)
                {
                    on_verified(watermark);
                }
                if self.inner.initiator {
                    tokio::select! {
                        () = control.cancelled() => return Err(file_system::Error::Cancelled),
                        () = closed(&self.inner) => return Err(file_system::Error::Offline),
                        _ = changes.recv() => {},
                        _ = wake.changed() => {},
                    }
                }
            }
        };
        tokio::pin!(rounds, notify);
        tokio::select! {
            result = &mut rounds => result,
            result = &mut notify => {
                control.cancel();
                let _ = rounds.await;
                result
            }
        }
    }

    pub(crate) fn catalog_updates(&self) -> watch::Receiver<Option<CatalogEntry>> {
        self.inner.catalog.subscribe()
    }

    pub(crate) async fn send_catalog(&self, entry: CatalogEntry) -> Result<(), Error> {
        self.enqueue(WireMessage::<EndpointId>::Catalog(entry))
            .await
    }

    pub fn close(&self) {
        close_stream(&self.inner);
    }

    pub async fn open_authorized<F, Fut>(
        connection: &Connection,
        resource: IrohResourceDescriptor,
        authorize: F,
    ) -> Result<Self, Error>
    where
        F: Fn(IrohResourceDescriptor) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = bool> + Send + 'static,
    {
        if !authorize(resource.clone()).await {
            return Err(Error::new(
                ErrorKind::PermissionDenied,
                "filesystem resource is not authorized for sync",
            ));
        }
        let (mut send, recv) = connection.open_bi().await.map_err(Error::other)?;
        if !authorize(resource.clone()).await {
            return Err(Error::new(
                ErrorKind::PermissionDenied,
                "filesystem resource authorization changed before stream write",
            ));
        }
        send.write_all(&[FILESYSTEM_STREAM_KIND]).await?;
        let authorize = Arc::new(authorize);
        let authorized_resource = resource.clone();
        let authorize_frame: FrameAuthorizer = Arc::new(move || {
            let authorize = Arc::clone(&authorize);
            let resource = authorized_resource.clone();
            Box::pin(async move { authorize(resource).await })
        });
        let transport = Self::new(
            connection.remote_id(),
            send,
            recv,
            Some(resource.clone()),
            Some(authorize_frame),
        );
        transport
            .enqueue(WireMessage::<EndpointId>::Hello {
                version: IROH_FILE_PROTOCOL_VERSION,
                resource,
                deleted: false,
            })
            .await?;
        Ok(transport)
    }

    pub async fn send_tombstone_authorized<F, Fut>(
        connection: &Connection,
        resource: IrohResourceDescriptor,
        authorize: F,
    ) -> Result<(), Error>
    where
        F: Fn(IrohResourceDescriptor) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = bool> + Send + 'static,
    {
        if !authorize(resource.clone()).await {
            return Err(Error::new(
                ErrorKind::PermissionDenied,
                "filesystem tombstone denied",
            ));
        }
        let (mut send, mut recv) = connection.open_bi().await.map_err(Error::other)?;
        if !authorize(resource.clone()).await {
            return Err(Error::new(
                ErrorKind::PermissionDenied,
                "filesystem tombstone authorization changed",
            ));
        }
        send.write_all(&[FILESYSTEM_STREAM_KIND]).await?;
        write_frame(
            &mut send,
            &encode(&WireMessage::<EndpointId>::Hello {
                version: IROH_FILE_PROTOCOL_VERSION,
                resource: resource.clone(),
                deleted: true,
            })?,
        )
        .await?;
        if !matches!(read_message::<EndpointId>(&mut recv).await?,
            WireMessage::Hello { version, resource: acknowledged, deleted: true }
                if version == IROH_FILE_PROTOCOL_VERSION && acknowledged == resource)
        {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "invalid filesystem tombstone acknowledgement",
            ));
        }
        if !authorize(resource).await {
            return Err(Error::new(
                ErrorKind::PermissionDenied,
                "filesystem tombstone acknowledgement denied",
            ));
        }
        Ok(())
    }

    pub async fn accept_authorized_after_marker<F, Fut, D, Deleted>(
        connection: &Connection,
        mut send: SendStream,
        mut recv: RecvStream,
        authorize: F,
        apply_tombstone: D,
    ) -> Result<Option<(Self, IrohResourceDescriptor)>, Error>
    where
        F: Fn(IrohResourceDescriptor) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = bool> + Send + 'static,
        D: FnOnce(IrohResourceDescriptor) -> Deleted,
        Deleted: Future<Output = Result<(), Error>>,
    {
        let (resource, deleted) = match read_message::<EndpointId>(&mut recv).await? {
            WireMessage::Hello {
                version,
                resource,
                deleted,
            } if version == IROH_FILE_PROTOCOL_VERSION => (resource, deleted),
            _ => {
                return Err(Error::new(
                    ErrorKind::InvalidData,
                    "invalid filesystem stream handshake",
                ));
            }
        };
        if !authorize(resource.clone()).await {
            return Err(Error::new(
                ErrorKind::PermissionDenied,
                "filesystem resource is not authorized for sync",
            ));
        }
        if deleted {
            apply_tombstone(resource.clone()).await?;
            if !authorize(resource.clone()).await {
                return Err(Error::new(
                    ErrorKind::PermissionDenied,
                    "filesystem tombstone acknowledgement denied",
                ));
            }
            write_frame(
                &mut send,
                &encode(&WireMessage::<EndpointId>::Hello {
                    version: IROH_FILE_PROTOCOL_VERSION,
                    resource,
                    deleted: true,
                })?,
            )
            .await?;
            send.finish().map_err(Error::other)?;
            send.stopped().await.map_err(Error::other)?;
            return Ok(None);
        }
        let authorize = Arc::new(authorize);
        let authorized_resource = resource.clone();
        let authorize_frame: FrameAuthorizer = Arc::new(move || {
            let authorize = Arc::clone(&authorize);
            let resource = authorized_resource.clone();
            Box::pin(async move { authorize(resource).await })
        });
        let transport = Self::new(
            connection.remote_id(),
            send,
            recv,
            None,
            Some(authorize_frame),
        );
        transport
            .enqueue(WireMessage::<EndpointId>::Hello {
                version: IROH_FILE_PROTOCOL_VERSION,
                resource: resource.clone(),
                deleted: false,
            })
            .await?;
        Ok(Some((transport, resource)))
    }

    fn new(
        peer: EndpointId,
        send: SendStream,
        recv: RecvStream,
        expect_hello: Option<IrohResourceDescriptor>,
        authorize_frame: Option<FrameAuthorizer>,
    ) -> Self {
        let (outgoing, outgoing_rx) = mpsc::channel::<Vec<u8>>(64);
        let (metadata_tx, metadata) = mpsc::channel(1);
        let (sessions, _) = broadcast::channel(64);
        let (shutdown, _) = watch::channel(false);
        let inner = Arc::new(Inner {
            peer,
            authorize_frame,
            outgoing: StdMutex::new(Some(outgoing)),
            metadata: TokioMutex::new(metadata),
            metadata_wake: watch::channel(()).0,
            catalog: watch::channel(None).0,
            initiator: expect_hello.is_some(),
            sessions: StdMutex::new(Some(sessions)),
            sessions_ready: watch::channel(false).0,
            pending: TokioMutex::new(BTreeMap::new()),

            next_id: AtomicU64::new(1),
            transport_handles: AtomicUsize::new(1),
            shutdown,
        });
        let writer_inner = Arc::clone(&inner);
        let writer_shutdown = inner.shutdown.subscribe();
        tokio::spawn(write_loop(writer_inner, send, outgoing_rx, writer_shutdown));
        tokio::spawn(read_loop(
            Arc::clone(&inner),
            recv,
            expect_hello,
            metadata_tx,
            inner.shutdown.subscribe(),
        ));
        Self { inner }
    }

    async fn request(
        &self,
        operation: FileOperation,
    ) -> Result<(u64, mpsc::Receiver<FileResponse<EndpointId>>), Error> {
        if matches!(&operation, FileOperation::Write { data, .. } if data.len() > MAX_FILESYSTEM_SYNC_FRAME_SIZE - 128)
        {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "filesystem write exceeds frame size limit",
            ));
        }

        authorize_frame(&self.inner).await?;
        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let frame = encode(&WireMessage::<EndpointId>::Request { id, operation })?;
        let outgoing = self
            .inner
            .outgoing
            .lock()
            .expect("Iroh outgoing lock poisoned")
            .as_ref()
            .cloned()
            .ok_or_else(|| Error::new(ErrorKind::BrokenPipe, "Iroh file session is closed"))?;
        let (tx, rx) = mpsc::channel(MAX_PENDING_RESPONSES);
        self.inner.pending.lock().await.insert(id, tx);
        if let Err(error) = outgoing.try_send(frame) {
            self.inner.pending.lock().await.remove(&id);
            return Err(Error::other(error));
        }
        Ok((id, rx))
    }

    async fn rpc(&self, operation: FileOperation) -> Result<Vec<FileResponse<EndpointId>>, Error> {
        let read_limit = match &operation {
            FileOperation::Read { length, .. } => {
                Some((*length).min(MAX_FILE_READ_LENGTH) as usize)
            }
            _ => None,
        };
        let (id, mut rx) = self.request(operation).await?;
        let mut responses = Vec::new();
        let mut read_data = Vec::new();
        let mut complete = false;
        while let Some(response) = rx.recv().await {
            if let FileResponse::ReadChunk(bytes) = &response {
                let Some(limit) = read_limit else {
                    self.inner.pending.lock().await.remove(&id);
                    return Err(Error::new(ErrorKind::InvalidData, "unexpected read chunk"));
                };
                let Some(total) = read_data.len().checked_add(bytes.len()) else {
                    self.inner.pending.lock().await.remove(&id);
                    return Err(Error::new(
                        ErrorKind::InvalidData,
                        "read response exceeds requested length",
                    ));
                };
                if total > limit {
                    self.inner.pending.lock().await.remove(&id);
                    return Err(Error::new(
                        ErrorKind::InvalidData,
                        "read response exceeds requested bounds",
                    ));
                }
                read_data.extend_from_slice(bytes);
                continue;
            }
            if read_limit.is_some() {
                responses.push(FileResponse::ReadChunk(bytes::Bytes::from(read_data)));
            }
            responses.push(response);
            complete = true;
            break;
        }
        self.inner.pending.lock().await.remove(&id);
        if !complete {
            return Err(Error::new(
                ErrorKind::BrokenPipe,
                "Iroh file session closed before the response completed",
            ));
        }
        Ok(responses)
    }
}

impl FileSessionService<EndpointId> for IrohFileTransport {
    type Error = Error;

    fn peers(&self) -> Vec<EndpointId> {
        vec![self.inner.peer]
    }

    type Handle = IrohFileHandle;

    async fn open(&self, peer: EndpointId, request: OpenRequest) -> Result<Self::Handle, Error> {
        self.check_peer(peer)?;
        let responses = self.rpc(FileOperation::Open(request)).await?;
        match responses.into_iter().next() {
            Some(FileResponse::Opened {
                handle, revision, ..
            }) => Ok(IrohFileHandle {
                transport: self.clone(),
                handle,
                revision,
            }),
            Some(FileResponse::Error(error)) => Err(service_error(error)),
            _ => Err(Error::new(ErrorKind::InvalidData, "invalid open response")),
        }
    }

    fn subscribe_file_sessions(&self) -> broadcast::Receiver<SessionRequest<EndpointId>> {
        let receiver = subscribe(&self.inner.sessions);
        self.inner.sessions_ready.send_replace(true);
        receiver
    }
}

impl IrohFileTransport {
    fn check_peer(&self, peer: EndpointId) -> Result<(), Error> {
        if peer != self.inner.peer {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "request peer does not match connection peer",
            ));
        }
        Ok(())
    }

    async fn enqueue<P: Serialize>(&self, message: WireMessage<P>) -> Result<(), Error> {
        if let Some(authorize_frame) = &self.inner.authorize_frame
            && !authorize_frame().await
        {
            return Err(Error::new(
                ErrorKind::PermissionDenied,
                "filesystem sync access revoked",
            ));
        }
        let frame = encode(&message)?;
        let outgoing = self
            .inner
            .outgoing
            .lock()
            .expect("Iroh outgoing lock poisoned")
            .as_ref()
            .cloned()
            .ok_or_else(|| Error::new(ErrorKind::BrokenPipe, "Iroh file session is closed"))?;
        outgoing.send(frame).await.map_err(Error::other)
    }
}

pub struct IrohFileHandle {
    transport: IrohFileTransport,
    handle: FileHandleId,
    revision: uuid::Uuid,
}

impl FileHandle<EndpointId> for IrohFileHandle {
    type Error = Error;

    fn read(&mut self, offset: u64, length: u32) -> FileFuture<'_, Result<bytes::Bytes, Error>> {
        Box::pin(async move {
            let responses = self
                .transport
                .rpc(FileOperation::Read {
                    handle: self.handle.clone(),
                    offset,
                    length,
                })
                .await?;
            let mut data = Vec::new();
            for response in responses {
                match response {
                    FileResponse::ReadChunk(bytes) => data.extend_from_slice(&bytes),
                    FileResponse::ReadEnd => break,
                    FileResponse::Error(error) => return Err(service_error(error)),
                    _ => return Err(Error::new(ErrorKind::InvalidData, "invalid read response")),
                }
            }
            Ok(bytes::Bytes::from(data))
        })
    }

    fn write(&mut self, offset: u64, data: bytes::Bytes) -> FileFuture<'_, Result<u32, Error>> {
        Box::pin(async move {
            match self
                .transport
                .rpc(FileOperation::Write {
                    handle: self.handle.clone(),
                    expected_revision: self.revision,
                    offset,
                    data,
                })
                .await?
                .into_iter()
                .next()
            {
                Some(FileResponse::Written { count, revision }) => {
                    self.revision = revision;
                    Ok(count)
                }
                Some(FileResponse::Error(error)) => Err(service_error(error)),
                _ => Err(Error::new(ErrorKind::InvalidData, "invalid write response")),
            }
        })
    }

    fn scan(
        &mut self,
        cursor: Option<String>,
        limit: u32,
    ) -> FileFuture<'_, Result<ScanPage<EndpointId>, Error>> {
        Box::pin(async move {
            match self
                .transport
                .rpc(FileOperation::Scan {
                    handle: self.handle.clone(),
                    cursor,
                    limit,
                })
                .await?
                .into_iter()
                .next()
            {
                Some(FileResponse::Page(page)) => Ok(page),
                Some(FileResponse::Error(error)) => Err(service_error(error)),
                _ => Err(Error::new(ErrorKind::InvalidData, "invalid scan response")),
            }
        })
    }

    fn close(self: Box<Self>) -> FileFuture<'static, Result<(), Error>> {
        Box::pin(async move {
            match self
                .transport
                .rpc(FileOperation::Close {
                    handle: self.handle,
                })
                .await?
                .into_iter()
                .next()
            {
                Some(FileResponse::Closed) => Ok(()),
                Some(FileResponse::Error(error)) => Err(service_error(error)),
                _ => Err(Error::new(ErrorKind::InvalidData, "invalid close response")),
            }
        })
    }
}

async fn write_loop(
    inner: Arc<Inner>,
    mut send: SendStream,
    mut outgoing: mpsc::Receiver<Vec<u8>>,
    mut shutdown: watch::Receiver<bool>,
) {
    let stopped = send.stopped();
    tokio::pin!(stopped);
    loop {
        let frame = tokio::select! {
            _ = &mut stopped => break,
            _ = shutdown.changed() => break,
            frame = outgoing.recv() => match frame {
                Some(frame) => frame,
                None => break,
            },
        };
        let authorization = tokio::select! {
            _ = &mut stopped => break,
            result = authorize_frame(&inner) => result,
        };
        if authorization.is_err() {
            break;
        }
        let result = tokio::select! {
            _ = &mut stopped => break,
            _ = shutdown.changed() => break,
            result = write_frame(&mut send, &frame) => result,
        };
        if result.is_err() {
            break;
        }
    }
    let _ = send.finish();
    close_stream(&inner);
    fail_pending(&inner).await;
}

async fn read_loop(
    inner: Arc<Inner>,
    mut recv: RecvStream,
    expect_hello: Option<IrohResourceDescriptor>,
    metadata: mpsc::Sender<Vec<u8>>,
    mut shutdown: watch::Receiver<bool>,
) {
    if let Some(expected) = expect_hello
        && !matches!(
            read_message_or_shutdown::<EndpointId>(&mut recv, &mut shutdown).await,
            Ok(WireMessage::Hello { version, resource, deleted: false }) if version == IROH_FILE_PROTOCOL_VERSION && resource == expected
        )
    {
        close_stream(&inner);
        fail_pending(&inner).await;
        return;
    }
    loop {
        if authorize_frame(&inner).await.is_err() {
            break;
        }
        let message = match read_message_or_shutdown::<EndpointId>(&mut recv, &mut shutdown).await {
            Ok(message) => message,
            Err(_) => break,
        };
        if authorize_frame(&inner).await.is_err() {
            break;
        }
        match message {
            WireMessage::Catalog(entry) => {
                inner.catalog.send_replace(Some(entry));
            }
            WireMessage::Metadata(frame) => {
                tokio::select! {
                    () = closed(&inner) => break,
                    result = metadata.send(frame) => if result.is_err() { break; },
                }
            }
            WireMessage::MetadataWake if inner.initiator => {
                inner.metadata_wake.send_replace(());
            }
            WireMessage::Hello { .. } | WireMessage::MetadataWake => break,
            WireMessage::Response { id, response } => {
                let sender = inner.pending.lock().await.get(&id).cloned();
                if let Some(sender) = sender
                    && sender.send(response).await.is_err()
                {
                    break;
                }
            }
            WireMessage::Request { id, operation } => {
                let mut ready = inner.sessions_ready.subscribe();
                if !*ready.borrow_and_update() {
                    tokio::select! {
                        _ = shutdown.changed() => break,
                        result = ready.changed() => if result.is_err() { break; },
                    }
                }
                if authorize_frame(&inner).await.is_err() {
                    break;
                }
                if inner
                    .outgoing
                    .lock()
                    .expect("Iroh outgoing lock poisoned")
                    .is_none()
                {
                    break;
                }

                let (tx, mut rx) = mpsc::channel(MAX_PENDING_RESPONSES);
                let sessions = inner
                    .sessions
                    .lock()
                    .expect("Iroh sessions lock poisoned")
                    .as_ref()
                    .cloned();
                if sessions.is_none_or(|sender| sender.send((inner.peer, operation, tx)).is_err()) {
                    let _ =
                        send_response(&inner, id, FileResponse::Error(FileServiceError::Io)).await;
                    continue;
                }
                let response_inner = Arc::clone(&inner);
                tokio::spawn(async move {
                    while let Some(response) = rx.recv().await {
                        let done = !matches!(response, FileResponse::ReadChunk(_));
                        if send_response(&response_inner, id, response).await.is_err() || done {
                            break;
                        }
                    }
                });
            }
        }
    }
    close_stream(&inner);
    fail_pending(&inner).await;
}

fn close_stream(inner: &Inner) {
    inner.shutdown.send_replace(true);

    inner
        .outgoing
        .lock()
        .expect("Iroh outgoing lock poisoned")
        .take();
    inner
        .sessions
        .lock()
        .expect("Iroh sessions lock poisoned")
        .take();
}

fn subscribe<T: Clone>(sender: &StdMutex<Option<broadcast::Sender<T>>>) -> broadcast::Receiver<T> {
    let sender = sender.lock().expect("Iroh broadcast lock poisoned");
    if let Some(sender) = sender.as_ref() {
        sender.subscribe()
    } else {
        let (sender, receiver) = broadcast::channel(1);
        drop(sender);
        receiver
    }
}

async fn fail_pending(inner: &Inner) {
    inner.pending.lock().await.clear();
}

async fn send_response(
    inner: &Arc<Inner>,
    id: u64,
    response: FileResponse<EndpointId>,
) -> Result<(), Error> {
    let outgoing = inner
        .outgoing
        .lock()
        .expect("Iroh outgoing lock poisoned")
        .as_ref()
        .cloned()
        .ok_or_else(|| Error::new(ErrorKind::BrokenPipe, "Iroh file session is closed"))?;
    match response {
        FileResponse::ReadChunk(bytes) => {
            for chunk in bytes.chunks(MAX_READ_RESPONSE_CHUNK_BYTES) {
                authorize_frame(inner).await?;
                send_wire(
                    &outgoing,
                    WireMessage::<EndpointId>::Response {
                        id,
                        response: FileResponse::ReadChunk(bytes::Bytes::copy_from_slice(chunk)),
                    },
                )
                .await?;
            }
            Ok(())
        }
        response => {
            authorize_frame(inner).await?;
            send_wire(
                &outgoing,
                WireMessage::<EndpointId>::Response { id, response },
            )
            .await
        }
    }
}

async fn authorize_frame(inner: &Arc<Inner>) -> Result<(), Error> {
    let Some(authorize) = &inner.authorize_frame else {
        return Ok(());
    };
    let mut shutdown = inner.shutdown.subscribe();
    if *shutdown.borrow() {
        return Err(Error::new(
            ErrorKind::BrokenPipe,
            "Iroh file session is closed",
        ));
    }
    let authorized = tokio::select! {
        _ = shutdown.changed() => {
            return Err(Error::new(
                ErrorKind::BrokenPipe,
                "Iroh file session is closed",
            ));
        }
        authorized = authorize() => authorized,
    };
    if !authorized {
        close_stream(inner);
        return Err(Error::new(
            ErrorKind::PermissionDenied,
            "filesystem sync access revoked",
        ));
    }
    Ok(())
}

async fn send_wire<P: Serialize>(
    outgoing: &mpsc::Sender<Vec<u8>>,
    message: WireMessage<P>,
) -> Result<(), Error> {
    outgoing.send(encode(&message)?).await.map_err(Error::other)
}

fn encode<P: Serialize>(message: &WireMessage<P>) -> Result<Vec<u8>, Error> {
    let frame = postcard::to_allocvec(message).map_err(Error::other)?;
    if frame.len() > MAX_FILESYSTEM_SYNC_FRAME_SIZE {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "filesystem frame exceeds size limit",
        ));
    }
    Ok(frame)
}

async fn read_message_or_shutdown<P: DeserializeOwned + Ord>(
    recv: &mut RecvStream,
    shutdown: &mut watch::Receiver<bool>,
) -> Result<WireMessage<P>, Error> {
    if *shutdown.borrow() {
        return Err(Error::new(
            ErrorKind::BrokenPipe,
            "Iroh file session is closed",
        ));
    }
    tokio::select! {
        result = read_message(recv) => result,
        _ = shutdown.changed() => Err(Error::new(ErrorKind::BrokenPipe, "Iroh file session is closed")),
    }
}

async fn read_message<P: DeserializeOwned + Ord>(
    recv: &mut RecvStream,
) -> Result<WireMessage<P>, Error> {
    let mut prefix = [0; 4];
    recv.read_exact(&mut prefix).await.map_err(Error::other)?;
    let len = u32::from_be_bytes(prefix) as usize;
    if len > MAX_FILESYSTEM_SYNC_FRAME_SIZE {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "filesystem frame exceeds size limit",
        ));
    }
    let mut frame = vec![0; len];
    recv.read_exact(&mut frame).await.map_err(Error::other)?;
    let (message, rest) = postcard::take_from_bytes(&frame).map_err(Error::other)?;
    if !rest.is_empty() {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "trailing bytes in filesystem frame",
        ));
    }
    Ok(message)
}

async fn write_frame(send: &mut SendStream, frame: &[u8]) -> Result<(), Error> {
    if frame.len() > MAX_FILESYSTEM_SYNC_FRAME_SIZE {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "filesystem frame exceeds size limit",
        ));
    }
    send.write_all(&(frame.len() as u32).to_be_bytes())
        .await
        .map_err(Error::other)?;
    send.write_all(frame).await.map_err(Error::other)?;
    send.flush().await.map_err(Error::other)
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "Error is used in format string"
)]
fn service_error(error: FileServiceError) -> Error {
    Error::other(format!("remote file service error: {error:?}"))
}

#[cfg(test)]
#[path = "filesystem_transport_tests.rs"]
mod tests;

#[cfg(test)]
mod authorization_tests {
    use std::{
        collections::BTreeMap,
        sync::{
            Arc,
            atomic::{AtomicU64, AtomicUsize, Ordering},
        },
        time::Duration,
    };

    use tokio::sync::{Mutex as TokioMutex, broadcast, mpsc, oneshot, watch};

    use super::{FrameAuthorizer, Inner, close_stream, send_response};
    use file_system::{FileResponse, FileServiceError};

    #[tokio::test]
    async fn read_chunks_are_coalesced_and_unexpected_chunks_are_rejected() {
        for read in [true, false] {
            let (outgoing, mut requests) = mpsc::channel(1);
            let peer = iroh::SecretKey::generate().public();
            let inner = Arc::new(Inner {
                peer,
                authorize_frame: None,
                outgoing: std::sync::Mutex::new(Some(outgoing)),
                metadata: TokioMutex::new(mpsc::channel(1).1),
                metadata_wake: watch::channel(()).0,
                catalog: watch::channel(None).0,
                initiator: false,
                sessions: std::sync::Mutex::new(Some(broadcast::channel(1).0)),
                sessions_ready: watch::channel(false).0,
                pending: TokioMutex::new(BTreeMap::new()),
                next_id: AtomicU64::new(1),
                transport_handles: AtomicUsize::new(1),
                shutdown: watch::channel(false).0,
            });
            let handle = file_system::FileHandleId(uuid::Uuid::now_v7());
            let operation = if read {
                file_system::FileOperation::Read {
                    handle,
                    offset: 0,
                    length: 3,
                }
            } else {
                file_system::FileOperation::Close { handle }
            };
            let transport = super::IrohFileTransport {
                inner: inner.clone(),
            };
            let task = tokio::spawn(async move { transport.rpc(operation).await });
            requests.recv().await.expect("request enqueued");
            let responses = inner
                .pending
                .lock()
                .await
                .get(&1)
                .expect("pending request")
                .clone();
            if read {
                for _ in 0..1024 {
                    responses
                        .send(FileResponse::ReadChunk(bytes::Bytes::new()))
                        .await
                        .expect("empty chunk");
                }
                for byte in b"abc" {
                    responses
                        .send(FileResponse::ReadChunk(bytes::Bytes::copy_from_slice(&[
                            *byte,
                        ])))
                        .await
                        .expect("tiny chunk");
                }
                responses
                    .send(FileResponse::ReadEnd)
                    .await
                    .expect("explicit completion");
                let result = task.await.expect("RPC task").expect("complete read");
                assert_eq!(
                    result.len(),
                    2,
                    "retained responses do not grow with frame count"
                );
                assert!(
                    matches!(&result[0], FileResponse::ReadChunk(data) if data.as_ref() == b"abc")
                );
                assert!(matches!(&result[1], FileResponse::ReadEnd));
            } else {
                responses
                    .send(FileResponse::ReadChunk(bytes::Bytes::new()))
                    .await
                    .expect("unexpected chunk");
                assert_eq!(
                    task.await
                        .expect("RPC task")
                        .expect_err("non-read rejects chunks")
                        .kind(),
                    std::io::ErrorKind::InvalidData
                );
            }
            assert!(inner.pending.lock().await.is_empty());
        }
    }

    #[tokio::test]
    async fn denied_policy_cannot_send_filesystem_response() {
        let (outgoing, mut received) = mpsc::channel(1);
        let (sessions, _) = broadcast::channel(1);
        let authorize: FrameAuthorizer = Arc::new(|| Box::pin(async { false }));
        let peer = iroh::EndpointId::from_bytes(&[0; 32]).expect("valid fixed endpoint ID");
        let inner = Arc::new(Inner {
            peer,
            authorize_frame: Some(authorize),
            outgoing: std::sync::Mutex::new(Some(outgoing)),
            metadata: TokioMutex::new(mpsc::channel(1).1),
            metadata_wake: watch::channel(()).0,
            catalog: watch::channel(None).0,
            initiator: false,
            sessions: std::sync::Mutex::new(Some(sessions)),
            sessions_ready: watch::channel(false).0,
            pending: TokioMutex::new(BTreeMap::new()),
            next_id: AtomicU64::new(1),
            transport_handles: AtomicUsize::new(1),
            shutdown: watch::channel(false).0,
        });

        let error = send_response(&inner, 1, FileResponse::Error(FileServiceError::Io))
            .await
            .expect_err("policy denial must block response send");

        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
        received.try_recv().unwrap_err();
    }

    #[tokio::test]
    async fn closing_transport_cancels_policy_wait_between_read_response_chunks() {
        let (outgoing, mut received) = mpsc::channel(2);
        let (sessions, _) = broadcast::channel(1);
        let (second_check_tx, second_check_rx) = oneshot::channel();
        let second_check_tx = Arc::new(std::sync::Mutex::new(Some(second_check_tx)));
        let check_count = Arc::new(AtomicUsize::new(0));
        let authorize: FrameAuthorizer = Arc::new(move || {
            let check_count = Arc::clone(&check_count);
            let second_check_tx = Arc::clone(&second_check_tx);
            Box::pin(async move {
                if check_count.fetch_add(1, Ordering::SeqCst) == 0 {
                    true
                } else {
                    let sender = second_check_tx
                        .lock()
                        .expect("authorization signal lock poisoned")
                        .take();
                    if let Some(sender) = sender {
                        let _ = sender.send(());
                    }
                    core::future::pending::<bool>().await
                }
            })
        });
        let peer = iroh::EndpointId::from_bytes(&[0; 32]).expect("valid fixed endpoint ID");
        let inner = Arc::new(Inner {
            peer,
            authorize_frame: Some(authorize),
            outgoing: std::sync::Mutex::new(Some(outgoing)),
            metadata: TokioMutex::new(mpsc::channel(1).1),
            metadata_wake: watch::channel(()).0,
            catalog: watch::channel(None).0,
            initiator: false,
            sessions: std::sync::Mutex::new(Some(sessions)),
            sessions_ready: watch::channel(false).0,
            pending: TokioMutex::new(BTreeMap::new()),
            next_id: AtomicU64::new(1),
            transport_handles: AtomicUsize::new(1),
            shutdown: watch::channel(false).0,
        });
        let response = FileResponse::ReadChunk(bytes::Bytes::from(vec![
            0xA5;
            super::MAX_READ_RESPONSE_CHUNK_BYTES
                + 1
        ]));
        let sender = {
            let inner = Arc::clone(&inner);
            tokio::spawn(async move { send_response(&inner, 1, response).await })
        };
        let first_frame = tokio::time::timeout(Duration::from_secs(1), received.recv())
            .await
            .expect("first response chunk sent")
            .expect("response frame queued");
        assert!(first_frame.len() > 4);
        tokio::time::timeout(Duration::from_secs(1), second_check_rx)
            .await
            .expect("authorization pauses before the next chunk")
            .expect("test signal sent");

        close_stream(&inner);
        let result = tokio::time::timeout(Duration::from_secs(1), sender)
            .await
            .expect("shutdown releases pending authorization")
            .expect("response task joins");
        assert_eq!(
            result
                .expect_err("closed transport must stop remaining chunks")
                .kind(),
            std::io::ErrorKind::BrokenPipe
        );
        assert!(received.try_recv().is_err(), "no second chunk is sent");
    }
}
