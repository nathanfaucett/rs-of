#![forbid(unsafe_code)]

#[cfg(all(feature = "chain-webrtc", target_arch = "wasm32"))]
mod chain_webrtc;
mod kv;
#[cfg(feature = "sync")]
mod kv_sync;
mod sql;
#[cfg(feature = "sync")]
mod sql_history;
mod sql_migration;
#[cfg(all(feature = "sync", target_arch = "wasm32"))]
mod sql_replica;
mod sync;
mod value;

use wasm_bindgen::prelude::wasm_bindgen;

#[wasm_bindgen(start)]
pub async fn init() {
    console_error_panic_hook::set_once();
}

pub use kv::{KvClient, KvDatabase, KvTransaction};
#[cfg(feature = "sync")]
pub use kv_sync::{JsChangeEvent, KvChangeSubscription, KvSyncRole, KvSyncTransport};
pub use sql::{SqlClient, SqlCommitWatch, SqlDatabase, SqlTransaction};
#[cfg(feature = "sync")]
pub use sql_history::{JsSqlHistoryError, SqlHistoryResult, SqlHistoryRole};
#[cfg(feature = "sync")]
pub use sync::{JsSqlHistoryTransportError, JsSqlSyncTransport};
