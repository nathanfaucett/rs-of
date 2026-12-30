#![forbid(unsafe_code)]

mod error;

#[cfg(feature = "sync")]
mod frame;
mod kv;
#[cfg(feature = "sync")]
mod kv_sync;
mod value;

use wasm_bindgen::prelude::wasm_bindgen;

#[wasm_bindgen(start)]
pub async fn init() {
    console_error_panic_hook::set_once();
}

pub use kv::{KvClient, KvDatabase, KvTransaction};
#[cfg(feature = "sync")]
pub use kv_sync::{JsChangeEvent, KvChangeSubscription, KvSyncRole, KvSyncTransport, KvSyncWork};
