//! What a Node offers to the services of its Installation, apart from Node replication.

mod listener;
pub mod resources;
mod stores;

pub use listener::serve;
pub use stores::NodeStores;
