#![allow(
    dead_code,
    unused_imports,
    reason = "shared helpers are used by some integration tests only"
)]

mod memory_transport;

use file_system as file_system_crate;

pub use memory_transport::{
    MemoryNetwork, MemoryTransport, MemoryTransportError, exchange_metadata,
};

use file_system::OperationControl;
pub use file_system::{
    FileFuture, FileHandle, FileHandleId, FileOperation, FileResponse, FileServiceError,
    FileSessionService, OpenRequest, ScanPage, SessionRequest,
};

pub fn allow_all<PeerId>() -> OperationControl<PeerId> {
    OperationControl::new(|_, _| Box::pin(async { true }))
}
