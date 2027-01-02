use std::{io, path::Path, sync::Arc};

use data_node::{Member, Node, NodeGroup};
use iroh::SecretKey;
use tokio_util::sync::CancellationToken;

/// The Node that this service uses, in the same process.
pub struct ServicesNode {
    pub group: Arc<NodeGroup>,
    node: Node,
    shutdown: CancellationToken,
}

impl ServicesNode {
    /// Opens the Node in `data_dir`, or starts a group with it as the first member.
    ///
    /// # Errors
    /// Returns an error if the Node cannot open its group, endpoint or stores.
    pub async fn open(data_dir: &Path, key: SecretKey, name: &str) -> io::Result<Self> {
        let root = data_dir.join("node");
        let group = NodeGroup::create(&root, key, name).await?;
        group.require_full().await?;
        let shutdown = CancellationToken::new();
        let node = Node::start(&root, &group, shutdown.clone()).await?;
        Ok(Self {
            group,
            node,
            shutdown,
        })
    }

    /// # Errors
    /// Returns an error if the group no longer includes this Node.
    pub async fn member(&self) -> io::Result<Member> {
        self.group
            .members()
            .await
            .into_iter()
            .find(|member| member.local)
            .ok_or_else(|| io::Error::other("the group does not include the services Node"))
    }

    /// # Errors
    /// Returns an error if a sync task failed.
    pub async fn shutdown(self) -> io::Result<()> {
        self.shutdown.cancel();
        self.node.shutdown().await
    }
}
