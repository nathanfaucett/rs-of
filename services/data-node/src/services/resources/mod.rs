//! Storage's access to Resources on its Node, in one process or over the service listener.

pub mod api;
mod checkpoints;
mod client;
mod session;
mod statements;
mod store;
mod wire;

use super::proto;

pub use client::Resources;
pub(super) use client::service;
pub use store::ResourceStore;
pub use wire::{Event, Exchange, Stopped};
