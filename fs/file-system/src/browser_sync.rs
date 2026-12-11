#![allow(
    clippy::future_not_send,
    reason = "browser JS promises stay on the calling thread"
)]

use js_sys::{Promise, Uint8Array};
use serde::{Serialize, de::DeserializeOwned};
use tokio::sync::{broadcast, mpsc};
use wasm_bindgen::prelude::*;

use crate::{
    Error, FileFuture, FileHandle, FileHandleId, FileOperation, FileResponse, FileSessionService,
    FileSystem, IncomingMessage, MAX_FILESYSTEM_SYNC_FRAME_SIZE, OpenRequest, OperationControl,
    ScanPage, SessionRequest, SyncMessage, Transport, decode_sync_message, encode_sync_message,
};

// Leave room for the response fields within the ordered transport's frame limit.
const READ_LENGTH: u32 = 64 * 1024;

#[wasm_bindgen(typescript_custom_section)]
const FRAME_TRANSPORT: &str = r#"
export interface FileSystemFrameTransport {
  send(frame: Uint8Array): Promise<void>;
  receive(): Promise<Uint8Array>;
  canApply(): boolean;
}
"#;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(typescript_type = "FileSystemFrameTransport")]
    #[derive(Clone)]
    pub type FrameTransport;

    #[wasm_bindgen(method, catch, js_name = send)]
    fn send_frame(this: &FrameTransport, frame: Uint8Array) -> Result<Promise, JsValue>;
    #[wasm_bindgen(method, catch, js_name = receive)]
    fn receive_frame(this: &FrameTransport) -> Result<Promise, JsValue>;
    #[wasm_bindgen(method, catch, js_name = canApply)]
    fn can_apply(this: &FrameTransport) -> Result<bool, JsValue>;
}

impl FrameTransport {
    fn check(&self) -> Result<(), Error> {
        if self.can_apply() == Ok(true) {
            Ok(())
        } else {
            Err(Error::PermissionDenied)
        }
    }

    async fn send(&self, frame: Vec<u8>) -> Result<(), Error> {
        self.check()?;
        if frame.len() > MAX_FILESYSTEM_SYNC_FRAME_SIZE {
            return Err(Error::SyncFrameTooLarge);
        }
        self.send_frame(Uint8Array::from(frame.as_slice()))
            .map_err(|_error| Error::Offline)?
            .await
            .map_err(|_error| Error::Offline)?;
        Ok(())
    }

    async fn receive(&self) -> Result<Vec<u8>, Error> {
        self.check()?;
        let value = self
            .receive_frame()
            .map_err(|_error| Error::Offline)?
            .await
            .map_err(|_error| Error::Offline)?;
        self.check()?;
        let frame = value
            .dyn_into::<Uint8Array>()
            .map_err(|_error| invalid_frame())?;
        if frame.length() as usize > MAX_FILESYSTEM_SYNC_FRAME_SIZE {
            return Err(Error::SyncFrameTooLarge);
        }
        Ok(frame.to_vec())
    }

    async fn send_value(&self, value: &impl Serialize) -> Result<(), Error> {
        self.send(postcard::to_allocvec(value).map_err(|_error| invalid_frame())?)
            .await
    }

    async fn receive_value<T: DeserializeOwned>(&self) -> Result<T, Error> {
        let frame = self.receive().await?;
        let (value, rest) = postcard::take_from_bytes(&frame).map_err(|_error| invalid_frame())?;
        if !rest.is_empty() {
            return Err(invalid_frame());
        }
        Ok(value)
    }
}

fn invalid_frame() -> Error {
    Error::InvalidSyncFrame("invalid file session frame".into())
}

#[derive(Clone)]
struct OrderedPeer {
    peer: String,
    frames: FrameTransport,
}

impl OrderedPeer {
    const fn new(peer: String, frames: FrameTransport) -> Self {
        Self { peer, frames }
    }

    fn control(&self) -> OperationControl<String> {
        let frames = self.frames.clone();
        OperationControl::new(move |_, _| {
            let active = frames.check().is_ok();
            Box::pin(async move { active })
        })
    }
}

impl Transport<String> for OrderedPeer {
    type Error = Error;

    fn peers(&self) -> Vec<String> {
        vec![self.peer.clone()]
    }

    async fn send(&self, peer: String, message: SyncMessage<String>) -> Result<(), Error> {
        if peer != self.peer {
            return Err(Error::NoReachableProvider);
        }
        self.broadcast(message).await
    }

    async fn broadcast(&self, message: SyncMessage<String>) -> Result<(), Error> {
        self.frames.send(encode_sync_message(&message)?).await
    }

    fn subscribe(&self) -> broadcast::Receiver<IncomingMessage<String>> {
        // Each browser operation drives its own ordered receive loop.
        broadcast::channel(1).1
    }
}

impl FileSessionService<String> for OrderedPeer {
    type Handle = ReadHandle;

    async fn open(&self, peer: String, request: OpenRequest) -> Result<Self::Handle, Error> {
        if peer != self.peer {
            return Err(Error::NoReachableProvider);
        }
        self.frames
            .send_value(&FileOperation::Open(request))
            .await?;
        match self.frames.receive_value::<FileResponse<String>>().await? {
            FileResponse::Opened { handle, .. } => Ok(ReadHandle {
                handle,
                frames: self.frames.clone(),
            }),
            FileResponse::Error(_) => Err(Error::Offline),
            _ => Err(invalid_frame()),
        }
    }

    fn subscribe_file_sessions(&self) -> broadcast::Receiver<SessionRequest<String>> {
        broadcast::channel(1).1
    }
}

struct ReadHandle {
    handle: FileHandleId,
    frames: FrameTransport,
}

impl FileHandle<String> for ReadHandle {
    type Error = Error;

    fn read(&mut self, offset: u64, length: u32) -> FileFuture<'_, Result<bytes::Bytes, Error>> {
        Box::pin(async move {
            let length = length.min(READ_LENGTH);
            self.frames
                .send_value(&FileOperation::Read {
                    handle: self.handle.clone(),
                    offset,
                    length,
                })
                .await?;
            match self.frames.receive_value::<FileResponse<String>>().await? {
                FileResponse::ReadChunk(bytes) if bytes.len() <= length as usize => {
                    match self.frames.receive_value::<FileResponse<String>>().await? {
                        FileResponse::ReadEnd => Ok(bytes),
                        _ => Err(invalid_frame()),
                    }
                }
                FileResponse::Error(_) => Err(Error::Offline),
                _ => Err(invalid_frame()),
            }
        })
    }

    fn write(&mut self, _: u64, _: bytes::Bytes) -> FileFuture<'_, Result<u32, Error>> {
        Box::pin(async { Err(Error::PermissionDenied) })
    }

    fn scan(
        &mut self,
        _: Option<String>,
        _: u32,
    ) -> FileFuture<'_, Result<ScanPage<String>, Error>> {
        Box::pin(async { Err(Error::PermissionDenied) })
    }

    fn close(self: Box<Self>) -> FileFuture<'static, Result<(), Error>> {
        Box::pin(async move {
            self.frames
                .send_value(&FileOperation::Close {
                    handle: self.handle,
                })
                .await?;
            match self.frames.receive_value::<FileResponse<String>>().await? {
                FileResponse::Closed => Ok(()),
                _ => Err(invalid_frame()),
            }
        })
    }
}

pub async fn exchange_metadata(
    fs: &FileSystem<String>,
    peer: String,
    frames: FrameTransport,
) -> Result<(), Error> {
    let transport = OrderedPeer::new(peer.clone(), frames.clone());
    let mut sync = fs
        .metadata_sync(transport.clone())
        .with_operation_control(transport.control());
    let snapshots = sync.export_snapshots().await?;
    sync.send_metadata(peer.clone(), SyncMessage::SnapshotDelta { snapshots })
        .await?;
    let message = decode_sync_message(&frames.receive().await?)?;
    if !matches!(message, SyncMessage::SnapshotDelta { .. }) {
        return Err(Error::InvalidSyncFrame(
            "expected a metadata snapshot".into(),
        ));
    }
    Box::pin(sync.receive(peer, message)).await?;
    frames.check()
}

pub async fn fetch_file(
    fs: &FileSystem<String>,
    path: &str,
    peer: String,
    frames: FrameTransport,
) -> Result<(), Error> {
    frames.check()?;
    let transport = OrderedPeer::new(peer, frames);
    fs.metadata_sync(transport.clone())
        .with_operation_control(transport.control())
        .fetch(path)
        .await
}

pub async fn serve_file(
    fs: &FileSystem<String>,
    path: &str,
    peer: String,
    frames: FrameTransport,
) -> Result<(), Error> {
    let transport = OrderedPeer::new(peer.clone(), frames.clone());
    let mut sync = fs
        .metadata_sync(transport.clone())
        .with_operation_control(transport.control());
    let mut opened = false;
    loop {
        let operation: FileOperation = frames.receive_value().await?;
        let allowed = match &operation {
            FileOperation::Open(request) => {
                !opened && request.path == path && request.revision.is_some()
            }
            FileOperation::Read { length, .. } => opened && *length <= READ_LENGTH,
            FileOperation::Close { .. } => opened,
            _ => false,
        };
        if !allowed {
            frames
                .send_value(&FileResponse::<String>::Error(
                    crate::FileServiceError::PermissionDenied,
                ))
                .await?;
            return Err(Error::PermissionDenied);
        }
        let (response, mut responses) = mpsc::channel(2);
        sync.receive_session(peer.clone(), operation, response)
            .await?;
        while let Some(response) = responses.recv().await {
            frames.send_value(&response).await?;
            match response {
                FileResponse::Opened { .. } => opened = true,
                FileResponse::Closed => return Ok(()),
                FileResponse::Error(_) => return Err(Error::Offline),
                _ => {}
            }
        }
    }
}
