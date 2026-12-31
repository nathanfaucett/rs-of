use std::sync::Arc;

use file_system::{
    FileHandle, FileSessionService, FileSystem, FileSystemId, MAX_FILE_READ_LENGTH, OpenRequest,
    OperationControl, SessionRequest,
};
use iroh::{
    EndpointId,
    endpoint::{Connection, RecvStream, SendStream},
    protocol::{AcceptError, ProtocolHandler},
};
use iroh_chain::{DATA_ALPN, Server};

use of_model::storage::{namespace::StorageNamespace, resource_catalog::ResourceKind};
use storage_service::scoped_file_system::ScopedFileSystemRuntime;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use crate::{
    data_protocol::PeerConnections,
    filesystem_residency,
    filesystem_transport::{
        FILESYSTEM_STREAM_KIND, IrohFileHandle, IrohFileTransport, IrohResourceDescriptor,
    },
    local_replication_authorizer::{
        Access, LocalReplicationAuthorizer, ReplicaResource, SessionAccess,
    },
    replica_readiness::ExchangeTracker,
};

#[derive(Clone)]
pub struct StorageProtocolHandler {
    server: Server,
    authorizer: LocalReplicationAuthorizer,
    file_systems: Arc<ScopedFileSystemRuntime<EndpointId>>,
    pub peer_connections: PeerConnections,
    pub readiness: ExchangeTracker,
    pub admission: crate::replication_admission::ReplicationAdmission,
    cancellation_token: CancellationToken,
}

impl StorageProtocolHandler {
    pub fn new(
        server: Server,
        authorizer: LocalReplicationAuthorizer,
        file_systems: Arc<ScopedFileSystemRuntime<EndpointId>>,
        readiness: ExchangeTracker,
        cancellation_token: CancellationToken,
    ) -> Self {
        Self {
            server,
            authorizer,
            file_systems,
            peer_connections: PeerConnections::default(),
            readiness,
            admission: crate::replication_admission::ReplicationAdmission::new(
                cancellation_token.clone(),
            ),
            cancellation_token,
        }
    }

    pub fn install_passthrough_reader(&self) -> Result<(), String> {
        let files = Arc::downgrade(&self.file_systems);
        let server = self.server.clone();
        let authorizer = self.authorizer.clone();
        let peer_connections = self.peer_connections.clone();
        let cancellation = self.cancellation_token.clone();
        let admission = self.admission.clone();
        let readiness = self.readiness.clone();
        self.file_systems.set_content_reader(move |owner, app, id, request: OpenRequest| {
            let files = files.clone(); let server = server.clone(); let authorizer = authorizer.clone(); let peer_connections = peer_connections.clone(); let readiness = readiness.clone(); let cancellation_token = cancellation.clone(); let admission = admission.clone();
            async move {
                let handler = Self { server, authorizer, file_systems: files.upgrade().ok_or("Storage runtime is unavailable")?, peer_connections, readiness, admission, cancellation_token };
                let resource = IrohResourceDescriptor { owner_subject: owner, application_id: app.to_string(), filesystem_id: id.as_uuid().to_string() };
                let mut failure = "no configured peers".to_owned();
                for peer in handler.server.peers().ids() {
                    let connected = tokio::select! { () = handler.cancellation_token.cancelled() => return Err("Storage is shutting down".into()), result = handler.peer_connections.connect(&handler.server, peer, DATA_ALPN) => result };
                    let connection = match connected { Ok(connection) => connection, Err(error) => { failure = format!("peer connection failed: {error}"); continue; } };
                    match handler.read_remote_connection(&connection, resource.clone(), request.clone()).await { Ok(content) => return Ok(content), Err(error) => { handler.peer_connections.remove_if_same(peer, &connection); failure = format!("peer content denied/unavailable: {error}"); } }
                }
                Err(format!("no authorized reachable Full peer supplies this content: {failure}"))
            }
        })
    }

    pub fn install_content_materializer(&self) -> Result<(), String> {
        let files = Arc::downgrade(&self.file_systems);
        let server = self.server.clone();
        let authorizer = self.authorizer.clone();
        let peer_connections = self.peer_connections.clone();
        let readiness = self.readiness.clone();
        let cancellation = self.cancellation_token.clone();
        let admission = self.admission.clone();
        self.file_systems
            .set_content_materializer(move |owner, app, id, filesystem| {
                let files = files.clone();
                let server = server.clone();
                let authorizer = authorizer.clone();
                let peer_connections = peer_connections.clone();
                let readiness = readiness.clone();
                let cancellation_token = cancellation.clone();
                let admission = admission.clone();
                async move {
                    let handler = Self {
                        server,
                        authorizer,
                        file_systems: files
                            .upgrade()
                            .ok_or_else(|| "Storage runtime is unavailable".to_owned())?,
                        peer_connections,
                        readiness,
                        admission,
                        cancellation_token,
                    };
                    let resource = IrohResourceDescriptor {
                        owner_subject: owner,
                        application_id: app.to_string(),
                        filesystem_id: id.as_uuid().to_string(),
                    };
                    let service = PeerFileSessionService {
                        handler: handler.clone(),
                        resource: resource.clone(),
                    };
                    let control = handler.peer_operation_control(resource, Arc::clone(&filesystem));
                    let sessions = filesystem.file_sessions(service, control);
                    tokio::time::timeout(
                        crate::sync_limits::SESSION_TIMEOUT,
                        sessions.materialize_content(""),
                    )
                    .await
                    .map_err(|error| error.to_string())?
                    .map_err(|error| error.to_string())
                }
            })
    }

    async fn open_authorized_transport(
        &self,
        connection: &Connection,
        resource: IrohResourceDescriptor,
    ) -> std::io::Result<IrohFileTransport> {
        self.require_authorized(&resource, connection).await?;
        let handler = self.clone();
        let peer_connection = connection.clone();
        IrohFileTransport::open_authorized(connection, resource, move |resource| {
            let handler = handler.clone();
            let connection = peer_connection.clone();
            async move { handler.authorize(&resource, &connection).await }
        })
        .await
    }

    async fn read_remote_connection(
        &self,
        connection: &Connection,
        resource: IrohResourceDescriptor,
        request: OpenRequest,
    ) -> std::io::Result<Vec<u8>> {
        let transport = self.open_authorized_transport(connection, resource).await?;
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

    pub async fn synchronize_peer(
        &self,
        peer: EndpointId,
        resource: IrohResourceDescriptor,
        changes: &mut Option<broadcast::Receiver<()>>,
    ) -> std::io::Result<()> {
        let connection = match tokio::select! {
            () = self.cancellation_token.cancelled() => return Err(std::io::ErrorKind::Interrupted.into()),
            result = self.peer_connections.connect(&self.server, peer, DATA_ALPN) => result,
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
        let session = SessionAccess::default();
        let record = session.clone();
        let authorize = move |resource| {
            let handler = handler.clone();
            let connection = connection_for_guard.clone();
            let record = record.clone();
            async move { record.record(handler.authorize(&resource, &connection).await) }
        };
        if deleted {
            return tokio::select! {
                biased;
                () = self.cancellation_token.cancelled() => Err(std::io::ErrorKind::Interrupted.into()),
                result = tokio::time::timeout(crate::sync_limits::SESSION_TIMEOUT, IrohFileTransport::send_tombstone_authorized(&connection, resource, authorize)) => {
                    match result {
                        Ok(Ok(())) => Ok(()),
                        Ok(Err(error)) => {
                            self.peer_connections.remove_if_same(peer, &connection);
                            Err(error)
                        }
                        Err(_) => {
                            self.peer_connections.remove_if_same(peer, &connection);
                            Err(std::io::ErrorKind::TimedOut.into())
                        }
                    }
                },
            };
        }
        let transport = match tokio::select! {
            () = self.cancellation_token.cancelled() => return Ok(()),
            result = IrohFileTransport::open_authorized(&connection, resource.clone(), authorize) => result,
        } {
            Ok(transport) => transport,
            Err(error) => {
                self.peer_connections.remove_if_same(peer, &connection);
                return Err(error);
            }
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
        *changes = Some(file_system.subscribe_metadata_changes());
        self.run_sync(file_system, transport, resource, connection, &session)
            .await
    }

    async fn run_sync(
        &self,
        file_system: Arc<FileSystem<EndpointId>>,
        transport: IrohFileTransport,
        resource: IrohResourceDescriptor,
        connection: Connection,
        session: &SessionAccess,
    ) -> std::io::Result<()> {
        let control = self.operation_control(
            resource.clone(),
            connection.clone(),
            Arc::clone(&file_system),
            session.clone(),
        );
        let catalog = self.run_catalog(&transport, &resource, &connection);
        let on_verified = match (
            resource.application_id.parse(),
            FileSystemId::parse(&resource.filesystem_id),
        ) {
            (Ok(application_id), Ok(filesystem_id)) => {
                let readiness = self.readiness.clone();
                let owner_subject = resource.owner_subject.clone();
                let resource_id = filesystem_id.as_uuid();
                Some(Arc::new(move |watermark: String| {
                    readiness.record(
                        &owner_subject,
                        application_id,
                        ResourceKind::FileSystem,
                        resource_id,
                        watermark,
                    );
                }) as Arc<dyn Fn(String) + Send + Sync>)
            }
            _ => None,
        };
        let run =
            transport
                .clone()
                .run_sync_with_verified(&file_system, control.clone(), on_verified);
        tokio::pin!(run);
        let result = tokio::select! {
            result = &mut run => result.map_err(crate::sync_limits::filesystem_sync_error),
            result = catalog => {
                transport.close();
                control.cancel();
                let _ = run.await;
                result
            },
            () = self.cancellation_token.cancelled() => {
                control.cancel();
                run.await.map_err(crate::sync_limits::filesystem_sync_error)
            }
        };
        session.classify(result)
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

    pub async fn accept_stream(&self, connection: Connection, send: SendStream, recv: RecvStream) {
        let _ = self.admission.run(&self.server, connection.remote_id(), Box::pin(async {
        let handler = self.clone();
        let connection_for_guard = connection.clone();
        let deletion_handler = self.clone();
        let deletion_connection = connection.clone();
        let session = SessionAccess::default();
        let record = session.clone();
        let accepted = tokio::select! {
            () = self.cancellation_token.cancelled() => return,
            result = IrohFileTransport::accept_authorized_after_marker(&connection, send, recv, move |resource| {
                let handler = handler.clone();
                let connection = connection_for_guard.clone();
                let record = record.clone();
                async move { record.record(handler.authorize(&resource, &connection).await) }
            }, move |resource| async move {
                deletion_handler.require_authorized(&resource, &deletion_connection).await?;
                let namespace = Namespace { owner_subject: resource.owner_subject.clone(), application_id: resource.application_id.parse().map_err(std::io::Error::other)? };
                let id = FileSystemId::parse(&resource.filesystem_id).map_err(std::io::Error::other)?;
                let applied = deletion_handler.file_systems.apply_deletion_tombstone(&namespace, id).await.map_err(std::io::Error::other);
                if applied.is_ok() {
                    deletion_handler.readiness.clear(
                        &namespace.owner_subject,
                        namespace.application_id,
                        ResourceKind::FileSystem,
                        id.as_uuid(),
                    );
                }
                applied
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
            self.run_sync(filesystem, transport, resource, connection, &session)
                .await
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
        session: SessionAccess,
    ) -> OperationControl<EndpointId> {
        let handler = self.clone();
        let generation = self.admission.generation();
        OperationControl::new(move |peer, operation| {
            let handler = handler.clone();
            let resource = resource.clone();
            let connection = connection.clone();
            let filesystem = Arc::clone(&filesystem);
            let session = session.clone();
            Box::pin(async move {
                if peer != connection.remote_id() {
                    return false;
                }
                let access = handler.authorize(&resource, &connection).await;
                // A policy change during the check makes its result stale.
                let current = handler.admission.generation() == generation;
                let access = if current { access } else { Access::Unavailable };
                session.record(access) == Access::Granted
                    && filesystem_residency::allows(&filesystem, &operation).await
                    && handler.admission.generation() == generation
            })
        })
    }

    fn peer_operation_control(
        &self,
        resource: IrohResourceDescriptor,
        filesystem: Arc<FileSystem<EndpointId>>,
    ) -> OperationControl<EndpointId> {
        let handler = self.clone();
        OperationControl::new(move |peer, operation| {
            let handler = handler.clone();
            let resource = resource.clone();
            let filesystem = Arc::clone(&filesystem);
            Box::pin(async move {
                handler.authorize_peer(&resource, peer).await == Access::Granted
                    && filesystem_residency::allows(&filesystem, &operation).await
            })
        })
    }

    pub async fn authorize(
        &self,
        resource: &IrohResourceDescriptor,
        connection: &Connection,
    ) -> Access {
        if let Some(group) = self.authorizer.group()
            && !group.ready(connection).await
        {
            return Access::Unavailable;
        }
        self.authorize_peer(resource, connection.remote_id()).await
    }

    async fn authorize_peer(&self, resource: &IrohResourceDescriptor, peer: EndpointId) -> Access {
        if self.cancellation_token.is_cancelled() || !self.admission.allows() {
            return Access::Unavailable;
        }
        if !self.server.peers().contains(peer) {
            return Access::Denied;
        }
        let (Ok(application_id), Ok(filesystem_id)) = (
            resource.application_id.parse(),
            FileSystemId::parse(&resource.filesystem_id),
        ) else {
            return Access::Denied;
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
            return Access::Unavailable;
        }
        let access = self
            .authorizer
            .authorize(
                self.server.endpoint().id(),
                peer,
                &ReplicaResource {
                    owner_subject: resource.owner_subject.clone(),
                    application_id: resource.application_id.clone(),
                    kind: "filesystem".into(),
                    resource_id: resource.filesystem_id.clone(),
                },
            )
            .await;
        if access != Access::Granted {
            return access;
        }
        if self.cancellation_token.is_cancelled()
            || !self.admission.allows()
            || self
                .file_systems
                .require_local_copy(&scope, filesystem_id)
                .is_err()
        {
            Access::Unavailable
        } else if self.server.peers().contains(peer) {
            Access::Granted
        } else {
            Access::Denied
        }
    }

    async fn require_authorized(
        &self,
        resource: &IrohResourceDescriptor,
        connection: &Connection,
    ) -> std::io::Result<()> {
        self.authorize(resource, connection)
            .await
            .require("filesystem resource")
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
#[derive(Clone)]
struct PeerFileSessionService {
    handler: StorageProtocolHandler,
    resource: IrohResourceDescriptor,
}

impl FileSessionService<EndpointId> for PeerFileSessionService {
    type Error = std::io::Error;
    type Handle = IrohFileHandle;

    fn peers(&self) -> Vec<EndpointId> {
        let local = self.handler.server.endpoint().id();
        self.handler
            .server
            .peers()
            .ids()
            .into_iter()
            .filter(|peer| *peer != local)
            .collect()
    }

    async fn open(
        &self,
        peer: EndpointId,
        request: OpenRequest,
    ) -> Result<Self::Handle, std::io::Error> {
        const OPEN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
        let connection = tokio::time::timeout(
            OPEN_TIMEOUT,
            self.handler
                .peer_connections
                .connect(&self.handler.server, peer, DATA_ALPN),
        )
        .await
        .map_err(std::io::Error::other)??;
        let result = tokio::time::timeout(OPEN_TIMEOUT, async {
            let transport = self
                .handler
                .open_authorized_transport(&connection, self.resource.clone())
                .await?;
            transport.open(peer, request).await
        })
        .await
        .map_err(std::io::Error::other)
        .and_then(std::convert::identity);
        if result.is_err() {
            self.handler
                .peer_connections
                .remove_if_same(peer, &connection);
        }
        result
    }

    fn subscribe_file_sessions(&self) -> broadcast::Receiver<SessionRequest<EndpointId>> {
        let (_, receiver) = broadcast::channel(1);
        receiver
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
