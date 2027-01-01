use std::{collections::BTreeMap, fs, io, path::Path, sync::Arc, time::Duration};

use file_system::{ContentChanges, FileSystemId, Residency};
use iroh::{EndpointId, SecretKey};
use storage_service::{
    ResourceOwner, database_runtime::DatabaseRuntime, scoped_file_system::ScopedFileSystemRuntime,
};
use tokio::task::{AbortHandle, JoinSet};
use tokio_util::sync::CancellationToken;

use crate::{
    NodeGroup, NodeStores,
    node_group::TIMEOUT,
    replica_access::ReplicaResource,
    replication_runtime::{GroupExchange, StorageReplicationRuntime},
    resources::ResourceStore,
    services,
};

/// A Node with its own stores under one directory.
pub struct Node {
    pub databases: Arc<DatabaseRuntime>,
    pub files: Arc<ScopedFileSystemRuntime<EndpointId>>,
    runtime: StorageReplicationRuntime,
}

impl Node {
    /// Starts to sync the group and the stores in `root`.
    ///
    /// # Errors
    /// Returns an error if the local stores cannot be opened.
    pub fn start(
        root: &Path,
        group: &Arc<NodeGroup>,
        shutdown: CancellationToken,
    ) -> io::Result<Self> {
        let replicas = root.join("replicas");
        fs::create_dir_all(&replicas)?;
        let databases = Arc::new(DatabaseRuntime::new(&root.join("databases"), &replicas)?);
        let files = Arc::new(ScopedFileSystemRuntime::new(
            root.join("filesystems"),
            &replicas,
            group.endpoint_id(),
        )?);
        let mut runtime = StorageReplicationRuntime::start(
            Arc::clone(group),
            Arc::clone(&databases),
            Arc::clone(&files),
            shutdown.clone(),
        );
        runtime.start_sync(shutdown, true);
        Ok(Self {
            databases,
            files,
            runtime,
        })
    }

    /// # Errors
    /// Returns an error if a sync task failed.
    pub async fn shutdown(self) -> io::Result<()> {
        self.runtime.shutdown().await
    }
}

/// Runs a Node that joined a group until the operator requests shutdown.
///
/// # Errors
/// Returns an error if the identity, network, group or local stores cannot be opened.
pub async fn run(root: &Path, key: SecretKey, shutdown: CancellationToken) -> io::Result<()> {
    // A Node that serves the services can be the first member of its group.
    let group = if services::configured(root)? {
        NodeGroup::create(root, key, "Server").await?
    } else {
        NodeGroup::open(root, key).await?
    };
    let node = Node::start(root, &group, shutdown.clone())?;
    let resources = Arc::new(ResourceStore::new(
        Some(Arc::clone(&node.databases)),
        Some(Arc::clone(&node.files)),
    ));
    services::serve(
        root,
        || NodeStores::open(root, Arc::clone(&group), resources),
        shutdown.clone(),
    )
    .await?;
    println!("Ready {}", group.endpoint_id());
    shutdown.cancelled().await;
    node.shutdown().await
}

/// Exchanges the group with other Nodes, and keeps file content if `hold_files` is set.
pub async fn sync_group(
    runtime: GroupExchange,
    databases: Arc<DatabaseRuntime>,
    files: Arc<ScopedFileSystemRuntime<EndpointId>>,
    hold_files: bool,
    shutdown: CancellationToken,
) {
    let group = Arc::clone(&runtime.group);
    let mut database_changes = databases.catalog_changes();
    let mut file_changes = files.catalog_changes();
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    let mut held = BTreeMap::<ReplicaResource, AbortHandle>::new();
    let mut content = JoinSet::new();
    let mut stale = true;
    loop {
        if stale {
            match group.refresh(&databases, &files).await {
                Ok(()) => stale = false,
                Err(error) => log::warn!("Node catalog is unavailable: {error}"),
            }
        }
        tokio::select! {
            () = shutdown.cancelled() => break,
            _ = database_changes.changed() => stale = true,
            _ = file_changes.changed() => stale = true,
            _ = tick.tick() => {
                if hold_files {
                    let wanted = group.file_systems().await;
                    held.retain(|resource, task| {
                        let keep = wanted.contains(resource);
                        if !keep {
                            task.abort();
                        }
                        keep
                    });
                    for resource in wanted {
                        held.entry(resource).or_insert_with_key(|resource| {
                            content.spawn(hold_content(Arc::clone(&files), resource.clone()))
                        });
                    }
                    while content.try_join_next().is_some() {}
                }
                let targets = group.dial_targets().await;
                let exchanges = targets.into_iter().map(|peer| exchange(&runtime, peer));
                tokio::select! {
                    () = shutdown.cancelled() => break,
                    _ = futures::future::join_all(exchanges) => {}
                }
            }
        }
    }
    content.shutdown().await;
}

/// Keeps the bytes of every current file on this Node. Metadata sync alone does not fetch them.
async fn hold_content(files: Arc<ScopedFileSystemRuntime<EndpointId>>, resource: ReplicaResource) {
    let (Ok(application_id), Ok(id)) = (
        resource.application_id.parse(),
        FileSystemId::parse(&resource.resource_id),
    ) else {
        return;
    };
    let owner = ResourceOwner {
        user_sub: resource.owner_subject,
        application_id,
    };
    let first = Duration::from_millis(250);
    let mut retry = first;
    loop {
        match fetch_content(&files, &owner, id).await {
            Ok(None) => return,
            Ok(Some(mut changes)) => {
                changes.changed().await;
                retry = first;
            }
            Err(error) => {
                log::debug!("File System {id:?} content pending: {error}");
                tokio::time::sleep(retry).await;
                retry = (retry * 2).min(Duration::from_secs(30));
            }
        }
    }
}

/// Fetches missing content once and returns a subscription to later changes, or `None` if the
/// Resource is deleted. The caller waits without a handle, so deletion can close the store.
async fn fetch_content(
    files: &ScopedFileSystemRuntime<EndpointId>,
    owner: &ResourceOwner,
    id: FileSystemId,
) -> Result<Option<ContentChanges>, String> {
    if files.is_tombstoned(owner, id).await? {
        return Ok(None);
    }
    let filesystem = files.open_resource(owner, id).await?;
    let changes = filesystem
        .content_changes()
        .await
        .map_err(|error| error.to_string())?;
    if filesystem
        .needs_content_materialization("")
        .await
        .map_err(|error| error.to_string())?
    {
        files
            .set_resource_residency(owner, id, Residency::Full)
            .await?;
    }
    Ok(Some(changes))
}

async fn exchange(runtime: &GroupExchange, peer: EndpointId) {
    match tokio::time::timeout(TIMEOUT, runtime.exchange(peer)).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => log::debug!("Group exchange with {peer} pending: {error}"),
        Err(_) => log::debug!("Group exchange with {peer} timed out"),
    }
}
