#![forbid(unsafe_code)]

mod batch;
mod client;
mod error;
mod file_meta;
mod file_service;
mod file_system;

#[cfg(not(target_arch = "wasm32"))]
mod native;

mod managed_copy;
mod memory;
#[cfg(test)]
extern crate self as file_system_crate;
#[cfg(test)]
#[path = "../tests/common/memory_transport.rs"]
mod memory_transport;
mod operation;
mod operations;
mod path;
mod replica;
#[cfg(test)]
mod replica_tests;
mod residency;
pub mod resource;
mod retirement_history;
#[cfg(not(target_arch = "wasm32"))]
mod staged_content;
mod stream;
mod sync;
mod transaction;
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

pub use client::FileClient;
pub use content_adapter::{ContentAdapter, ContentRevision};
pub use error::{Error, ErrorKind, SyncError};
#[cfg(not(target_arch = "wasm32"))]
pub use exclusive::ExclusiveFileSystem;
pub use file_meta::{FileEntryMeta, FileKind, FileMeta};
pub use ofdb_kv::{SyncConfig, SyncRole};

pub use file_service::{
    DEFAULT_SCAN_LIMIT, FileFuture, FileHandle, FileHandleId, FileOperation, FileResponse,
    FileServiceError, MAX_FILE_READ_LENGTH, MAX_SCAN_LIMIT, OpenFile, OpenRequest, ScanPage,
};
pub use file_system::FileSystem;

#[cfg(test)]
pub(crate) use memory_transport::{
    MemoryNetwork, MemoryTransport, MemoryTransportError, exchange_metadata,
};
#[cfg(test)]
pub use operation::allow_all;
pub use operation::{OperationControl, RemoteOperation};
pub use operations::{FileOperations, FileTransactionOperations};
pub use replica::{ContentChanges, ContentWork, Entry, FileSystemReadiness};
pub use residency::Residency;
pub use resource::{CatalogEntry, FileSystemCatalog, FileSystemId, FileSystemResource};
pub use stream::ReadStream;
pub use sync::FileSessions;
pub use sync::ordered::{MAX_FILESYSTEM_SYNC_FRAME_SIZE, OrderedFrames};
pub use transaction::FileTransaction;
pub use transport::{FileSessionService, SessionRequest, SessionResponse};
