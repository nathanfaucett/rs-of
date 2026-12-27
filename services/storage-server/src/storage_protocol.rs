use std::sync::Arc;

use file_system::{
    FileHandle, FileSessionService, FileSystem, FileSystemId, MAX_FILE_READ_LENGTH, OpenRequest,
    OperationControl,
};
use iroh::{
    EndpointId,
    endpoint::{Connection, RecvStream, SendStream},
    protocol::{AcceptError, ProtocolHandler},
};
use iroh_chain::{DATA_ALPN, Server};

use of_model::storage::namespace::StorageNamespace;
use storage_service::scoped_file_system::ScopedFileSystemRuntime;
use tokio_util::sync::CancellationToken;

use crate::{
    filesystem_residency,
    filesystem_transport::{FILESYSTEM_STREAM_KIND, IrohFileTransport, IrohResourceDescriptor},
    local_replication_authorizer::{LocalReplicationAuthorizer, ReplicaResource},
};

#[derive(Clone)]
pub struct StorageProtocolHandler {
    server: Server,
    authorizer: LocalReplicationAuthorizer,
    file_systems: Arc<ScopedFileSystemRuntime<EndpointId>>,
    #[allow(
        dead_code,
        reason = "Ticket 02 records filesystem metadata exchange rounds"
    )]
    readiness: crate::replica_readiness::ExchangeTracker,
    pub(crate) admission: crate::replication_admission::ReplicationAdmission,
    cancellation_token: CancellationToken,
}

impl StorageProtocolHandler {
    pub(crate) fn new(
        server: Server,
        authorizer: LocalReplicationAuthorizer,
        file_systems: Arc<ScopedFileSystemRuntime<EndpointId>>,
        readiness: crate::replica_readiness::ExchangeTracker,
        cancellation_token: CancellationToken,
    ) -> Self {
        Self {
            server,
            authorizer,
            file_systems,
            readiness,
            admission: crate::replication_admission::ReplicationAdmission::new(
                cancellation_token.clone(),
            ),
            cancellation_token,
        }
    }

    pub(crate) fn install_passthrough_reader(&self) -> Result<(), String> {
        let files = Arc::downgrade(&self.file_systems);
        let server = self.server.clone();
        let authorizer = self.authorizer.clone();
        let cancellation = self.cancellation_token.clone();
        let admission = self.admission.clone();
        let readiness = self.readiness.clone();
        self.file_systems.set_content_reader(move |owner, app, id, request: OpenRequest| {
            let files = files.clone(); let server = server.clone(); let authorizer = authorizer.clone(); let cancellation_token = cancellation.clone(); let admission = admission.clone(); let readiness = readiness.clone();
            async move {
                let handler = Self { server, authorizer, file_systems: files.upgrade().ok_or("Storage runtime is unavailable")?, readiness, admission, cancellation_token };
                let resource = IrohResourceDescriptor { owner_subject: owner, application_id: app.to_string(), filesystem_id: id.as_uuid().to_string() };
                let mut failure = "no configured peers".to_owned();
                for peer in handler.server.peers().ids() {
                    let connected = tokio::select! { () = handler.cancellation_token.cancelled() => return Err("Storage is shutting down".into()), result = handler.server.connect_direct_with_alpn(peer, DATA_ALPN) => result };
                    let connection = match connected { Ok(connection) => connection, Err(error) => { failure = format!("peer connection failed: {error}"); continue; } };
                    match handler.read_remote_connection(&connection, resource.clone(), request.clone()).await { Ok(content) => return Ok(content), Err(error) => failure = format!("peer content denied/unavailable: {error}") }
                }
                Err(format!("no authorized reachable Full peer supplies this content: {failure}"))
            }
        })
    }

    async fn read_remote_connection(
        &self,
        connection: &Connection,
        resource: IrohResourceDescriptor,
        request: OpenRequest,
    ) -> std::io::Result<Vec<u8>> {
        self.require_authorized(&resource, connection).await?;
        let handler = self.clone();
        let peer_connection = connection.clone();
        let transport = IrohFileTransport::open_authorized(connection, resource, move |resource| {
            let handler = handler.clone();
            let connection = peer_connection.clone();
            async move { handler.authorize(&resource, &connection).await }
        })
        .await?;
        let mut handle = transport
            .open(connection.remote_id(), request)
            .await
            .map_err(|error| {
                std::io::Error::new(
                    error.kind(),
                    format!("Passthrough peer Open failed: {error}"),
                )
            })?;
        let mut content = Vec::new();
        let mut offset = 0_u64;
        loop {
            let bytes = tokio::select! { () = self.cancellation_token.cancelled() => return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "Storage is shutting down")), result = handle.read(offset, MAX_FILE_READ_LENGTH) => result.map_err(|error| std::io::Error::new(error.kind(), format!("Passthrough peer Read at {offset} failed: {error}")))? };
            if bytes.is_empty() {
                break;
            }
            offset = offset
                .checked_add(bytes.len() as u64)
                .ok_or_else(|| std::io::Error::other("content offset overflow"))?;
            content.extend_from_slice(&bytes);
        }
        Box::new(handle).close().await?;
        transport.close();
        Ok(content)
    }

    pub(crate) async fn synchronize_peer(
        &self,
        peer: EndpointId,
        resource: IrohResourceDescriptor,
    ) -> std::io::Result<()> {
        let connection = match tokio::select! {
            () = self.cancellation_token.cancelled() => return Err(std::io::ErrorKind::Interrupted.into()),
            result = self.server.connect_direct_with_alpn(peer, DATA_ALPN) => result,
        } {
            Ok(conn) => conn,
            Err(e) => return Err(std::io::Error::other(e)),
        };
        self.require_authorized(&resource, &connection).await?;
        let namespace = Namespace {
            owner_subject: resource.owner_subject.clone(),
            application_id: resource
                .application_id
                .parse()
                .map_err(std::io::Error::other)?,
        };
        let filesystem_id =
            FileSystemId::parse(&resource.filesystem_id).map_err(std::io::Error::other)?;
        let deleted = self
            .file_systems
            .is_tombstoned(&namespace, filesystem_id)
            .await
            .map_err(std::io::Error::other)?;
        let handler = self.clone();
        let connection_for_guard = connection.clone();
        let authorize = move |resource| {
            let handler = handler.clone();
            let connection = connection_for_guard.clone();
            async move { handler.authorize(&resource, &connection).await }
        };
        if deleted {
            return tokio::select! {
                biased;
                () = self.cancellation_token.cancelled() => Err(std::io::ErrorKind::Interrupted.into()),
                result = tokio::time::timeout(crate::sync_limits::SESSION_TIMEOUT, IrohFileTransport::send_tombstone_authorized(&connection, resource, authorize)) => {
                    result.map_err(|_| std::io::ErrorKind::TimedOut)?
                },
            };
        }
        let transport = tokio::select! {
            () = self.cancellation_token.cancelled() => return Ok(()),
            result = IrohFileTransport::open_authorized(&connection, resource.clone(), authorize) => result?,
        };
        self.require_authorized(&resource, &connection).await?;
        self.file_systems
            .register_selected_resource(&namespace, filesystem_id)
            .await
            .map_err(std::io::Error::other)?;
        let file_system = self
            .file_systems
            .open_resource(&namespace, filesystem_id)
            .await
            .map_err(std::io::Error::other)?;
        self.run_sync(file_system, transport, resource, connection)
            .await
    }

    async fn run_sync(
        &self,
        file_system: Arc<FileSystem<EndpointId>>,
        transport: IrohFileTransport,
        resource: IrohResourceDescriptor,
        connection: Connection,
    ) -> std::io::Result<()> {
        let control = self.operation_control(
            resource.clone(),
            connection.clone(),
            Arc::clone(&file_system),
        );
        let catalog = self.run_catalog(&transport, &resource, &connection);
        let run = transport.clone().run_sync(&file_system, control.clone());
        tokio::pin!(run);
        tokio::select! {
            result = &mut run => result.map_err(std::io::Error::other),
            result = catalog => {
                transport.close();
                control.cancel();
                let _ = run.await;
                result
            },
            () = self.cancellation_token.cancelled() => {
                control.cancel();
                run.await.map_err(std::io::Error::other)
            }
        }
    }

    async fn run_catalog(
        &self,
        transport: &IrohFileTransport,
        resource: &IrohResourceDescriptor,
        connection: &Connection,
    ) -> std::io::Result<()> {
        let scope = Namespace {
            owner_subject: resource.owner_subject.clone(),
            application_id: resource
                .application_id
                .parse()
                .map_err(std::io::Error::other)?,
        };
        let id = FileSystemId::parse(&resource.filesystem_id).map_err(std::io::Error::other)?;
        let mut changes = self.file_systems.catalog_changes();
        let mut updates = transport.catalog_updates();
        updates.mark_changed();
        let mut sent = None;
        loop {
            let entry = self
                .file_systems
                .catalog_entry(&scope, id)
                .await
                .map_err(std::io::Error::other)?;
            if entry != sent
                && let Some(entry) = entry.filter(|entry| !entry.deleted)
            {
                self.require_authorized(resource, connection).await?;
                transport.send_catalog(entry.clone()).await?;
                sent = Some(entry);
            }
            tokio::select! {
                result = changes.changed() => result.map_err(std::io::Error::other)?,
                result = updates.changed() => {
                    result.map_err(std::io::Error::other)?;
                    let incoming = updates.borrow_and_update().clone();
                    if let Some(entry) = incoming {
                        self.require_authorized(resource, connection).await?;
                        self.file_systems.merge_live_catalog_entry(&scope, id, entry).await
                            .map_err(std::io::Error::other)?;
                    }
                }
            }
        }
    }

    pub(crate) async fn accept_stream(
        &self,
        connection: Connection,
        send: SendStream,
        recv: RecvStream,
    ) {
        let _ = self.admission.run(&self.server, connection.remote_id(), Box::pin(async {
        let handler = self.clone();
        let connection_for_guard = connection.clone();
        let deletion_handler = self.clone();
        let deletion_connection = connection.clone();
        let accepted = tokio::select! {
            () = self.cancellation_token.cancelled() => return,
            result = IrohFileTransport::accept_authorized_after_marker(&connection, send, recv, move |resource| {
                let handler = handler.clone();
                let connection = connection_for_guard.clone();
                async move { handler.authorize(&resource, &connection).await }
            }, move |resource| async move {
                deletion_handler.require_authorized(&resource, &deletion_connection).await?;
                let namespace = Namespace { owner_subject: resource.owner_subject.clone(), application_id: resource.application_id.parse().map_err(std::io::Error::other)? };
                let id = FileSystemId::parse(&resource.filesystem_id).map_err(std::io::Error::other)?;
                deletion_handler.file_systems.apply_deletion_tombstone(&namespace, id).await.map_err(std::io::Error::other)
            }) => result,
        };
        let (transport, resource) = match accepted {
            Ok(Some(accepted)) => accepted,
            Ok(None) => return,
            Err(error) => {
                log::debug!("rejected filesystem sync stream: {error}");
                return;
            }
        };
        let result = async {
            let namespace = Namespace {
                owner_subject: resource.owner_subject.clone(),
                application_id: resource
                    .application_id
                    .parse()
                    .map_err(std::io::Error::other)?,
            };
            let filesystem_id =
                FileSystemId::parse(&resource.filesystem_id).map_err(std::io::Error::other)?;
            self.require_authorized(&resource, &connection).await?;
            self.file_systems
                .register_selected_resource(&namespace, filesystem_id)
                .await
                .map_err(std::io::Error::other)?;
            self.require_authorized(&resource, &connection).await?;
            let filesystem = self
                .file_systems
                .open_resource(&namespace, filesystem_id)
                .await
                .map_err(std::io::Error::other)?;
            self.run_sync(filesystem, transport, resource, connection).await
        }
        .await;
        if let Err(error) = result {
            log::debug!("filesystem sync session ended: {error}");
        }
        })).await;
    }

    fn operation_control(
        &self,
        resource: IrohResourceDescriptor,
        connection: Connection,
        filesystem: Arc<FileSystem<EndpointId>>,
    ) -> OperationControl<EndpointId> {
        let handler = self.clone();
        OperationControl::new(move |peer, operation| {
            let handler = handler.clone();
            let resource = resource.clone();
            let connection = connection.clone();
            let filesystem = Arc::clone(&filesystem);
            Box::pin(async move {
                peer == connection.remote_id()
                    && handler.authorize(&resource, &connection).await
                    && filesystem_residency::allows(&filesystem, &operation).await
            })
        })
    }

    pub(super) async fn authorize(
        &self,
        resource: &IrohResourceDescriptor,
        connection: &Connection,
    ) -> bool {
        if self.cancellation_token.is_cancelled()
            || !self.admission.allows()
            || !self.server.peers().contains(connection.remote_id())
        {
            return false;
        }
        let (Ok(application_id), Ok(filesystem_id)) = (
            resource.application_id.parse(),
            FileSystemId::parse(&resource.filesystem_id),
        ) else {
            return false;
        };
        let scope = Namespace {
            owner_subject: resource.owner_subject.clone(),
            application_id,
        };
        if self
            .file_systems
            .require_local_copy(&scope, filesystem_id)
            .is_err()
        {
            return false;
        }
        self.authorizer
            .authorize(
                self.server.endpoint().id(),
                connection.remote_id(),
                &ReplicaResource {
                    owner_subject: resource.owner_subject.clone(),
                    application_id: resource.application_id.clone(),
                    kind: "filesystem".into(),
                    resource_id: resource.filesystem_id.clone(),
                },
            )
            .await
            && !self.cancellation_token.is_cancelled()
            && self.admission.allows()
            && self.server.peers().contains(connection.remote_id())
            && self
                .file_systems
                .require_local_copy(&scope, filesystem_id)
                .is_ok()
    }

    async fn require_authorized(
        &self,
        resource: &IrohResourceDescriptor,
        connection: &Connection,
    ) -> std::io::Result<()> {
        if self.authorize(resource, connection).await {
            Ok(())
        } else {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "filesystem resource is not locally authorized",
            ))
        }
    }
}

impl core::fmt::Debug for StorageProtocolHandler {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("StorageProtocolHandler")
            .finish_non_exhaustive()
    }
}
impl ProtocolHandler for StorageProtocolHandler {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        loop {
            let (send, mut recv) = tokio::select! { () = self.cancellation_token.cancelled() => return Ok(()), result = connection.accept_bi() => result? };
            let mut kind = [0];
            tokio::select! { () = self.cancellation_token.cancelled() => return Ok(()), result = recv.read_exact(&mut kind) => if result.is_err() { continue; } }
            if kind[0] == FILESYSTEM_STREAM_KIND {
                self.accept_stream(connection.clone(), send, recv).await;
            }
        }
    }
}
pub fn descriptor(resource: &ReplicaResource) -> IrohResourceDescriptor {
    IrohResourceDescriptor {
        owner_subject: resource.owner_subject.clone(),
        application_id: resource.application_id.clone(),
        filesystem_id: resource.resource_id.clone(),
    }
}
struct Namespace {
    owner_subject: String,
    application_id: of_model::id::Id,
}
impl StorageNamespace for Namespace {
    fn user_sub(&self) -> &str {
        &self.owner_subject
    }
    fn application_id(&self) -> of_model::id::Id {
        self.application_id
    }
}
