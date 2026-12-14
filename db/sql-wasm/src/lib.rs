#![forbid(unsafe_code)]

mod error;

#[cfg(feature = "sync")]
mod frame;
mod sql;
#[cfg(feature = "sync")]
mod sql_history;
mod sql_migration;
#[cfg(all(feature = "sync", target_arch = "wasm32"))]
mod sql_replica;
mod sync;

use wasm_bindgen::prelude::wasm_bindgen;

#[wasm_bindgen(start)]
pub async fn init() {
    console_error_panic_hook::set_once();
}

pub use sql::{SqlClient, SqlCommitWatch, SqlDatabase, SqlTransaction};
#[cfg(feature = "sync")]
pub use sql_history::{JsSqlHistoryError, SqlHistoryResult, SqlHistoryRole};
#[cfg(feature = "sync")]
pub use sync::{JsSqlHistoryTransportError, JsSqlSyncTransport};
