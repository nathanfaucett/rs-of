//! What a Node offers to the services of its Installation, apart from Node replication.

mod channel;
mod group;
mod listener;
pub mod resources;
mod stores;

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

pub use group::NodeGroupClient;
pub use listener::{configured, serve};
pub use stores::NodeStores;
