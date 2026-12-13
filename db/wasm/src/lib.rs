#![forbid(unsafe_code)]
// Keep the combined artifact buildable until SQL moves to its own port.

#[cfg(feature = "sync")]
#[path = "../../kv-wasm/src/frame.rs"]
mod frame;
#[path = "../../kv-wasm/src/kv.rs"]
mod kv;
#[cfg(feature = "sync")]
#[path = "../../kv-wasm/src/kv_sync.rs"]
mod kv_sync;
mod sql;
#[cfg(feature = "sync")]
mod sql_history;
mod sql_migration;
#[cfg(all(feature = "sync", target_arch = "wasm32"))]
mod sql_replica;
mod sync;
#[path = "../../kv-wasm/src/value.rs"]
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
