//! Storage's access to Resources on its Node, in one process or over the service listener.

pub mod api;
mod checkpoints;
mod client;
mod session;
mod statements;
mod store;
mod wire;

#[allow(
    clippy::all,
    clippy::nursery,
    clippy::pedantic,
    clippy::allow_attributes_without_reason,
    missing_docs,
    reason = "generated code"
)]
mod proto {
    tonic::include_proto!("node");
}

pub use client::Resources;
pub(super) use client::service;
pub use store::ResourceStore;
pub use wire::{Event, Exchange, Stopped};
