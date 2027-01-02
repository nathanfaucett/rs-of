#![forbid(unsafe_code)]

mod error;

#[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
/// A key-value entry for WASM bindings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KvEntry {
    pub key: String,
    pub value: Value,
}

#[cfg(any(
    feature = "remote",
    feature = "in-memory",
    feature = "redb",
    all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
))]
mod client;
#[cfg(any(
    feature = "in-memory",
    feature = "redb",
    all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
))]
mod database;
#[cfg(any(
    feature = "remote",
    feature = "in-memory",
    feature = "redb",
    all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
))]
mod transaction;

#[cfg(feature = "redb")]
pub use btree_redb::SharedHost;
#[cfg(any(
    feature = "remote",
    feature = "in-memory",
    feature = "redb",
    all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
))]
pub use client::Client;
#[cfg(any(
    feature = "in-memory",
    feature = "redb",
    all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
))]
pub use database::Database;
#[cfg(all(feature = "sync", feature = "redb"))]
pub use database::ExclusiveHistory;
pub use error::{Error, ErrorKind};
#[cfg(feature = "sync")]
pub use history::{
    Config as SyncConfig, Error as SyncError, MAX_SYNC_FRAME_BYTES, SyncRole, SyncTransport,
};
#[cfg(any(
    feature = "in-memory",
    feature = "indexeddb",
    feature = "redb",
    feature = "sync",
    feature = "wasm"
))]
pub use kv_store::KvInvalidation;
#[cfg(feature = "sync")]
pub use sync::{ChangeSubscription, ChangeWork};
#[cfg(any(
    feature = "remote",
    feature = "in-memory",
    feature = "redb",
    all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
))]
pub use transaction::Transaction;

#[cfg(all(test, feature = "remote"))]
mod error_tests;
#[cfg(feature = "server")]
pub use kv_server::{Routes, Server};

pub use value::{JsonNumber, JsonValue, Value, ValueType};

#[cfg(feature = "sync")]
pub mod history;
#[cfg(feature = "sync")]
pub use history::KvSnapshot;
