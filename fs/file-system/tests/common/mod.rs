#![allow(dead_code, unused_imports)]

mod memory_transport;

pub use memory_transport::{MemoryNetwork, MemoryTransport, MemoryTransportError};

use file_system::OperationControl;
pub use file_system::{
    FileFuture, FileHandle, FileHandleId, FileOperation, FileResponse, FileServiceError,
    FileSessionService, IncomingMessage, OpenRequest, ScanPage, SessionRequest, SyncMessage,
    Transport,
};

pub fn allow_all<PeerId>() -> OperationControl<PeerId> {
    OperationControl::new(|_, _| Box::pin(async { true }))
}
