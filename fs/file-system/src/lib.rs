#![forbid(unsafe_code)]

mod error;
mod file_meta;
pub mod file_service;
pub mod file_system;
#[cfg(test)]
mod file_system_tests;

#[cfg(not(target_arch = "wasm32"))]
mod native;

mod managed_copy;
#[cfg(test)]
extern crate self as file_system_crate;
#[cfg(test)]
#[path = "../tests/common/memory_transport.rs"]
mod memory_transport;
mod operation;
mod path;
mod residency;
pub mod resource;
mod retirement_history;
#[cfg(not(target_arch = "wasm32"))]
mod staged_content;
mod stream;
mod sync;
mod transport;

mod content;
mod content_adapter;
#[cfg(not(target_arch = "wasm32"))]
mod exclusive;
mod root;

#[cfg(all(target_arch = "wasm32", feature = "browser"))]
mod browser;
#[cfg(all(target_arch = "wasm32", feature = "browser"))]
pub mod browser_api;
#[cfg(all(target_arch = "wasm32", feature = "browser"))]
mod browser_sync;

pub use content_adapter::{ContentAdapter, ContentRevision};
pub use error::Error;
#[cfg(not(target_arch = "wasm32"))]
pub use exclusive::ExclusiveFileSystem;
pub use file_meta::{FileEntryMeta, FileKind, FileMeta};
pub use ofdb_kv::{SyncConfig, SyncRole};

pub use file_service::{
    DEFAULT_SCAN_LIMIT, FileFuture, FileHandle, FileHandleId, FileOperation, FileResponse,
    FileServiceError, LocalFileHandle, MAX_FILE_READ_LENGTH, OpenRequest, ScanPage,
};
pub use file_system::{ContentChanges, ContentWork, Entry, FileSystem, FileSystemReadiness};

#[cfg(test)]
pub(crate) use memory_transport::{
    MemoryNetwork, MemoryTransport, MemoryTransportError, exchange_metadata,
};
#[cfg(test)]
pub use operation::allow_all;
pub use operation::{OperationControl, RemoteOperation};
pub use residency::Residency;
pub use resource::{CatalogEntry, FileSystemCatalog, FileSystemId, FileSystemResource};
pub use stream::ReadStream;
pub use sync::FileSessions;
pub use sync::ordered::{
    MAX_FILESYSTEM_SYNC_FRAME_SIZE, OrderedFrames, exchange_ordered_metadata_selected,
    fetch_ordered_file, serve_ordered_file,
};
pub use transport::{FileSessionService, SessionRequest, SessionResponse};
