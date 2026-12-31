#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
#[allow(unsafe_code)]
mod database;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod platform;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod read_transaction;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod tree;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod write_transaction;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use database::Database;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use read_transaction::ReadTransaction;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use write_transaction::WriteTransaction;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use tree::{ByteBTree, Transaction};
