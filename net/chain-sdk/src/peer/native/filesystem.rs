use std::collections::btree_map::Entry;
use std::future::ready;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use file_system::iroh_transport::{IrohFileTransport, StreamPlane};
use file_system::{
    FILESYSTEM_SYNC_PROTOCOL_VERSION, FileFuture, FileOperation, FileSystem, OperationControl,
    RemoteOperation,
};
use iroh::endpoint::Connection;
use iroh::protocol::{AcceptError, ProtocolHandler};
use iroh::{EndpointAddr, EndpointId};
use ofdb_sql::SyncRole;
use tokio::sync::{Semaphore, watch};
use tokio::time::{sleep, timeout};
use uuid::Uuid;

use super::wire::{SessionConnection, Wire};
use super::{
    MAX_PENDING, NativeChainError, NativeChainPeer, NativeChainTrust, Protocol, SESSION_TIMEOUT,
    transport,
};
use crate::admission::{authenticate, verifying_key};
use crate::{ChainError, SyncTransport};

pub const METADATA: &[u8] = b"of-chain/direct-filesystem/metadata/1";
pub const CONTENT: &[u8] = b"of-chain/direct-filesystem/content/1";

/// Exact Chain resource claim. The type identifies the filesystem kind.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FilesystemRegistration {
    pub chain: Uuid,
    pub protocol: String,
    pub store: Uuid,
    pub version: u8,
}

type FilesystemPolicy =
    dyn Fn(EndpointId, RemoteOperation) -> FileFuture<'static, bool> + Send + Sync;

pub struct RegisteredFilesystem {
    root: PathBuf,
    policy: Arc<FilesystemPolicy>,
}

impl NativeChainTrust {
    /// Registers a local path before binding. Only metadata admission can create a
    /// missing replica at this path. Wire claims never contain a host path.
    ///
    /// # Errors
    /// Rejects a wrong Chain, protocol, version, duplicate ID or path, or missing parent.
    pub fn register_filesystem(
        &mut self,
        claim: &FilesystemRegistration,
        root: &Path,
    ) -> Result<(), ChainError> {
        self.register_filesystem_with_policy(claim, root, |_, _| Box::pin(ready(true)))
    }

    /// Registers a filesystem with an additional local policy for metadata import,
    /// export, file operations, and content publication. The policy cannot override
    /// Chain admission or grant writes over a content channel.
    ///
    /// # Errors
    /// Uses the same registration checks as [`Self::register_filesystem`].
    pub fn register_filesystem_with_policy(
        &mut self,
        claim: &FilesystemRegistration,
        root: &Path,
        policy: impl Fn(EndpointId, RemoteOperation) -> FileFuture<'static, bool>
        + Send
        + Sync
        + 'static,
    ) -> Result<(), ChainError> {
        let invalid = ChainError::InvalidRegistration;
        if claim.chain != self.peer.chain
            || claim.protocol != self.peer.protocol
            || claim.version != FILESYSTEM_SYNC_PROTOCOL_VERSION
            || claim.store.is_nil()
        {
            return Err(invalid);
        }
        let name = root.file_name().ok_or(invalid)?;
        let parent = root
            .parent()
            .filter(|parent| parent.is_dir())
            .ok_or(invalid)?;
        let root = parent.canonicalize().map_err(|_error| invalid)?.join(name);
        if root.is_symlink()
            || self
                .filesystems
                .values()
                .any(|entry| root.starts_with(&entry.root) || entry.root.starts_with(&root))
        {
            return Err(invalid);
        }
        let Entry::Vacant(entry) = self.filesystems.entry(claim.store) else {
            return Err(invalid);
        };
        entry.insert(RegisteredFilesystem {
            root,
            policy: Arc::new(policy),
        });
        Ok(())
    }
}

impl NativeChainPeer {
    /// Opens an existing registered filesystem without introducing it.
    ///
    /// # Errors
    /// Returns an error if not registered, not initialized, or unavailable.
    pub async fn filesystem(
        &self,
        store: Uuid,
    ) -> Result<FileSystem<iroh::EndpointId>, NativeChainError> {
        let root = self
            .trust
            .filesystems
            .get(&store)
            .ok_or(ChainError::Denied)?;
        FileSystem::open_existing(&root.root, self.addr().id)
            .await
            .map_err(transport)
    }

    /// Reconciles metadata only. The lower Endpoint key initiates.
    ///
    /// # Errors
    /// Fails on wrong role, admission, timeout, or metadata exchange failure.
    pub async fn synchronize_filesystem(
        &self,
        remote: EndpointAddr,
        store: Uuid,
    ) -> Result<(), NativeChainError> {
        if self.trust.public_key() >= *remote.id.as_bytes() {
            return Err(ChainError::Denied.into());
        }
        self.filesystem_session(remote, store, METADATA, None).await
    }

    /// Explicitly fetches and locally retains the current content revision of one path.
    /// Either key can request content from a provider. Does not change Residency.
    ///
    /// # Errors
    /// Fails on denial, missing metadata or provider, stale revision, or transfer failure.
    pub async fn materialize_file(
        &self,
        remote: EndpointAddr,
        store: Uuid,
        path: &str,
    ) -> Result<(), NativeChainError> {
        self.filesystem_session(remote, store, CONTENT, Some(path))
            .await
    }

    async fn filesystem_session(
        &self,
        remote: EndpointAddr,
        store: Uuid,
        alpn: &[u8],
        path: Option<&str>,
    ) -> Result<(), NativeChainError> {
        if !self.trust.filesystems.contains_key(&store) {
            return Err(ChainError::Denied.into());
        }
        let mut approval = self.trust.peer.approval(*remote.id.as_bytes())?;
        let _permit = self
            .outbound
            .try_acquire()
            .map_err(|_error| ChainError::Busy)?;
        let connection = tokio::select! {
            biased;
            _ = approval.changed() => return Err(ChainError::Denied.into()),
            result = timeout(SESSION_TIMEOUT, self.router.endpoint().connect(remote, alpn)) => {
                result.map_err(transport)?.map_err(transport)?
            }
        };
        session(
            &self.trust,
            SessionConnection(connection),
            approval,
            alpn,
            Some(store),
            path,
        )
        .await
    }
}

#[derive(Debug)]
pub struct Incoming(Arc<NativeChainTrust>, &'static [u8], Semaphore);

impl Incoming {
    pub fn new(trust: &Arc<NativeChainTrust>, alpn: &'static [u8]) -> Self {
        Self(Arc::clone(trust), alpn, Semaphore::new(MAX_PENDING))
    }
}

impl ProtocolHandler for Incoming {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        let connection = SessionConnection(connection);
        let key = *connection.0.remote_id().as_bytes();
        if self.1 == METADATA && key >= self.0.public_key() {
            return Ok(());
        }
        let Ok(_permit) = self.2.try_acquire() else {
            return Ok(());
        };
        if let Ok(approval) = self.0.peer.approval(key) {
            let _result = session(&self.0, connection, approval, self.1, None, None).await;
        }
        Ok(())
    }
}

async fn session(
    trust: &NativeChainTrust,
    connection: SessionConnection,
    mut approval: watch::Receiver<()>,
    alpn: &[u8],
    store: Option<Uuid>,
    path: Option<&str>,
) -> Result<(), NativeChainError> {
    let (active, deadline) = watch::channel(());
    let work = exchange(
        trust,
        &connection.0,
        approval.clone(),
        deadline,
        alpn,
        store,
        path,
    );
    tokio::pin!(work);
    let error = tokio::select! {
        biased;
        _ = approval.changed() => ChainError::Denied.into(),
        () = sleep(SESSION_TIMEOUT) => NativeChainError::Transport,
        result = &mut work => return result,
    };
    drop(active);
    connection.0.close(0u32.into(), b"Filesystem session ended");
    // Wake network waits, but let an already admitted filesystem commit finish.
    let _result = work.await;
    Err(error)
}

#[allow(
    clippy::too_many_arguments,
    reason = "a session has one channel, scope and approval generation"
)]
async fn exchange(
    trust: &NativeChainTrust,
    connection: &Connection,
    approval: watch::Receiver<()>,
    deadline: watch::Receiver<()>,
    alpn: &[u8],
    store: Option<Uuid>,
    path: Option<&str>,
) -> Result<(), NativeChainError> {
    let initiator = store.is_some();
    let role = if initiator {
        SyncRole::Initiator
    } else {
        SyncRole::Responder
    };
    let peer = connection.remote_id();
    let verifying = verifying_key(*peer.as_bytes())?;
    let (send, recv) = if initiator {
        connection.open_bi().await
    } else {
        connection.accept_bi().await
    }
    .map_err(transport)?;
    // Keep the existing admission exporter and frame limit before switching to filesystem framing.
    let mut wire = Wire::new(connection, send, recv, approval.clone(), Protocol::Sql)?;
    authenticate(
        &mut wire,
        role,
        trust.peer.chain,
        &trust.peer.protocol,
        &trust.peer.key,
        &verifying,
    )
    .await?;
    let store = attach(&mut wire, trust, alpn, store).await?;
    let (frame_approval, frame_deadline) = (approval.clone(), deadline.clone());
    let plane = if alpn == METADATA {
        StreamPlane::Metadata
    } else {
        StreamPlane::Content
    };
    let registration = trust.filesystems.get(&store).ok_or(ChainError::Denied)?;
    let root = &registration.root;
    if approval.has_changed().is_err() || deadline.has_changed().is_err() {
        return Err(ChainError::Denied.into());
    }
    let local = iroh::EndpointId::from_bytes(&trust.public_key()).expect("trusted Endpoint ID");
    let fs = if plane == StreamPlane::Metadata {
        FileSystem::open_replica(root, local).await
    } else {
        FileSystem::open_existing(root, local).await
    }
    .map_err(transport)?;
    let (send, recv) = wire.into_streams();
    let transport =
        IrohFileTransport::from_authenticated_stream(connection, send, recv, plane, move || {
            ready(frame_approval.has_changed().is_ok() && frame_deadline.has_changed().is_ok())
        });
    let control = operation_control(
        Arc::clone(&registration.policy),
        connection.clone(),
        plane,
        approval,
        deadline,
    );
    let sync = fs
        .metadata_sync(transport.clone())
        .with_operation_control(control);
    match (plane, path) {
        (StreamPlane::Metadata, _) => {
            sync.reconcile_once(peer, initiator)
                .await
                .map_err(super::transport)?;
            if !initiator {
                connection.closed().await;
            }
        }
        (StreamPlane::Content, Some(path)) => sync.fetch(path).await.map_err(super::transport)?,
        (StreamPlane::Content, None) => sync.serve_files().await.map_err(super::transport)?,
    }
    Ok(())
}

fn operation_control(
    policy: Arc<FilesystemPolicy>,
    conn: Connection,
    plane: StreamPlane,
    approval: watch::Receiver<()>,
    deadline: watch::Receiver<()>,
) -> OperationControl<EndpointId> {
    let peer = conn.remote_id();
    let opened = AtomicBool::new(false);
    OperationControl::new(move |remote, operation| {
        let allowed = remote == peer
            && match (plane, &operation) {
                (
                    StreamPlane::Metadata,
                    RemoteOperation::ImportSnapshots | RemoteOperation::ExportSnapshots,
                )
                | (
                    StreamPlane::Content,
                    RemoteOperation::PublishContent { .. }
                    | RemoteOperation::Session {
                        operation: FileOperation::Read { .. } | FileOperation::Close { .. },
                        ..
                    },
                ) => true,
                (
                    StreamPlane::Content,
                    RemoteOperation::Session {
                        operation: FileOperation::Open(_),
                        ..
                    },
                ) => !opened.swap(true, Ordering::AcqRel),
                _ => false,
            };
        let (mut approval, mut deadline) = (approval.clone(), deadline.clone());
        let policy = Arc::clone(&policy);
        let conn = conn.clone();
        Box::pin(async move {
            if !allowed {
                return false;
            }
            tokio::select! {
                biased;
                _ = approval.changed() => false,
                _ = deadline.changed() => false,
                _ = conn.closed() => false,
                allowed = policy(remote, operation) => allowed
                    && approval.has_changed().is_ok() && deadline.has_changed().is_ok(),
            }
        })
    })
}

async fn attach(
    wire: &mut Wire,
    trust: &NativeChainTrust,
    alpn: &[u8],
    requested: Option<Uuid>,
) -> Result<Uuid, NativeChainError> {
    let mut claim = alpn.to_vec();
    claim.push(FILESYSTEM_SYNC_PROTOCOL_VERSION);
    if let Some(store) = requested {
        claim.extend_from_slice(store.as_bytes());
        wire.send(claim.clone()).await.map_err(transport)?;
        if wire.receive().await.map_err(transport)? != claim {
            return Err(ChainError::Denied.into());
        }
        return Ok(store);
    }
    let received = wire.receive().await.map_err(transport)?;
    let id = received
        .strip_prefix(claim.as_slice())
        .ok_or(ChainError::Denied)?;
    let store = Uuid::from_slice(id).map_err(|_error| ChainError::Denied)?;
    if !trust.filesystems.contains_key(&store) {
        return Err(ChainError::Denied.into());
    }
    wire.send(received).await.map_err(transport)?;
    Ok(store)
}

#[cfg(feature = "webrtc-native")]
#[path = "filesystem_webrtc.rs"]
mod webrtc;
