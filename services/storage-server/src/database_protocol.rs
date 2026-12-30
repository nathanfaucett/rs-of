#![allow(
    clippy::redundant_pub_crate,
    reason = "public structs for protocol identification"
)]
#![allow(clippy::absolute_paths, reason = "fully qualified internal paths")]
#![allow(
    clippy::significant_drop_tightening,
    reason = "temporary with significant Drop in select! macro"
)]
#![allow(
    clippy::cast_possible_truncation,
    reason = "frame length fits in u32 for protocol"
)]
#![allow(
    clippy::inconsistent_struct_constructor,
    reason = "struct constructor field order differs from definition"
)]
#![allow(
    clippy::large_futures,
    reason = "comprehensive protocol exchange with large futures"
)]
#![allow(clippy::clone_on_ref_ptr, reason = "test code clones for convenience")]
use std::{io, pin::Pin, sync::Arc};

use iroh::{
    EndpointId,
    endpoint::Connection,
    protocol::{AcceptError, ProtocolHandler},
};
use iroh_chain::{DATA_ALPN, Server};

use of_model::storage::database_resource::DatabaseId;
use of_model::storage::namespace::StorageNamespace;
use of_model::storage::resource_catalog::ResourceKind;
use ofdb_sql::{SessionConfig, SyncRole, SyncTransport};
use serde::{Deserialize, Serialize};
use storage_service::database_runtime::DatabaseRuntime;
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;

use db::database_transport::DatabaseTransport;

use crate::database_sessions::DatabaseSessions;
use crate::local_replication_authorizer::{
    Access, LocalReplicationAuthorizer, ReplicaResource, SessionAccess,
};

use crate::{
    data_protocol::{DATABASE_STREAM_KIND, PeerConnections},
    replica_readiness::ExchangeTracker,
    sync_limits::SESSION_TIMEOUT,
};

type FrameAuthorizer = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = Access> + Send>> + Send + Sync>;
const MAX_HANDSHAKE_BYTES: usize = 4096;
const KV_STREAM_FRAME_BYTES: usize = ofdb_kv::MAX_SYNC_FRAME_BYTES - size_of::<u32>();

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DatabaseResourceDescriptor {
    pub(crate) owner_subject: String,
    pub(crate) application_id: String,
    pub(crate) database_id: String,
    pub(crate) kind: DatabaseKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DatabaseKind {
    Sql,
    Kv,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DatabaseSyncHandshake {
    resource: DatabaseResourceDescriptor,
    deleted: bool,
}

#[derive(Clone)]
pub(crate) struct DatabaseProtocolHandler {
    server: Server,
    authorizer: LocalReplicationAuthorizer,
    databases: Arc<DatabaseRuntime>,
    sessions: Arc<DatabaseSessions>,
    pub(crate) peer_connections: PeerConnections,
    pub(crate) readiness: ExchangeTracker,
    pub(crate) admission: crate::replication_admission::ReplicationAdmission,
    cancellation_token: CancellationToken,
}

impl DatabaseProtocolHandler {
    pub(crate) fn new(
        server: Server,
        authorizer: LocalReplicationAuthorizer,
        databases: Arc<DatabaseRuntime>,
        readiness: ExchangeTracker,
        cancellation_token: CancellationToken,
    ) -> Self {
        Self {
            server,
            authorizer,
            databases,
            sessions: Arc::default(),
            peer_connections: PeerConnections::default(),
            readiness,
            admission: crate::replication_admission::ReplicationAdmission::new(
                cancellation_token.clone(),
            ),
            cancellation_token,
        }
    }

    pub async fn synchronize_peer_with_subscription(
        &self,
        peer: EndpointId,
        resource: DatabaseResourceDescriptor,
        subscription: &mut Option<ofdb_sync::ChangeSubscription>,
    ) -> io::Result<()> {
        tokio::select! {
            biased;
            () = self.cancellation_token.cancelled() => Err(io::Error::new(io::ErrorKind::Interrupted, "database sync cancelled")),
            result = async {
                let permit = self.sessions.outbound(peer, &resource).await;
                tokio::select! {
                    biased;
                    () = permit.cancellation.cancelled() => Err(io::Error::new(io::ErrorKind::Interrupted, "simultaneous database session yielded to lower-ID initiator")),
                    result = timeout(SESSION_TIMEOUT, self.synchronize_peer_active(peer, resource, subscription)) => {
                        result.map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "database sync deadline expired"))?
                    },
                }
            } => result,
        }
    }

    pub fn sync_changes(
        &self,
        resource: &DatabaseResourceDescriptor,
    ) -> io::Result<Option<ofdb_sync::ChangeSubscription>> {
        let scope = Namespace {
            owner_subject: resource.owner_subject.clone(),
            application_id: resource.application_id.parse().map_err(io::Error::other)?,
        };
        let id = resource.database_id.parse().map_err(io::Error::other)?;
        match resource.kind {
            DatabaseKind::Sql => match self.databases.open_existing_for_pull(&scope, id) {
                Ok(Some(database)) => database.sync_changes().map(Some),
                Ok(None) => Ok(None),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error),
            },
            DatabaseKind::Kv => match self.databases.open_kv_existing(&scope, id) {
                Ok(Some(database)) => database.sync_changes().map(Some),
                Ok(None) => Ok(None),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error),
            },
        }
    }

    async fn synchronize_peer_active(
        &self,
        peer: EndpointId,
        resource: DatabaseResourceDescriptor,
        subscription: &mut Option<ofdb_sync::ChangeSubscription>,
    ) -> io::Result<()> {
        let connection = self
            .peer_connections
            .connect(&self.server, peer, DATA_ALPN)
            .await
            .map_err(io::Error::other)?;
        self.require_authorized(&resource, &connection).await?;
        let database_id = resource
            .database_id
            .parse::<DatabaseId>()
            .map_err(io::Error::other)?;
        let namespace = Namespace {
            owner_subject: resource.owner_subject.clone(),
            application_id: resource.application_id.parse().map_err(io::Error::other)?,
        };
        let deleted = match resource.kind {
            DatabaseKind::Sql => self.databases.is_tombstoned(&namespace, database_id)?,
            DatabaseKind::Kv => self.databases.is_kv_tombstoned(&namespace, database_id)?,
        };
        let (mut send, mut recv) = match connection.open_bi().await {
            Ok(streams) => streams,
            Err(error) => {
                self.peer_connections.remove_if_same(peer, &connection);
                return Err(io::Error::other(error));
            }
        };
        self.require_authorized(&resource, &connection).await?;
        send.write_all(&[DATABASE_STREAM_KIND])
            .await
            .map_err(io::Error::other)?;
        self.require_authorized(&resource, &connection).await?;
        write_frame(
            &mut send,
            &serde_json::to_vec(&DatabaseSyncHandshake {
                resource: resource.clone(),
                deleted,
            })
            .map_err(io::Error::other)?,
        )
        .await?;
        if read_frame(&mut recv, MAX_HANDSHAKE_BYTES).await? != b"OK" {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid database sync acknowledgement",
            ));
        }
        if deleted {
            return Ok(());
        }
        self.exchange(
            connection,
            resource,
            send,
            recv,
            SyncRole::Initiator,
            subscription,
        )
        .await
    }

    async fn authorize(
        &self,
        resource: &DatabaseResourceDescriptor,
        connection: &Connection,
    ) -> Access {
        if self.cancellation_token.is_cancelled() || !self.admission.allows() {
            return Access::Unavailable;
        }
        if !self.server.peers().contains(connection.remote_id()) {
            return Access::Denied;
        }
        let (Ok(application_id), Ok(database_id)) = (
            resource.application_id.parse(),
            resource.database_id.parse(),
        ) else {
            return Access::Denied;
        };
        let scope = Namespace {
            owner_subject: resource.owner_subject.clone(),
            application_id,
        };
        let require_copy = || match resource.kind {
            DatabaseKind::Sql => self.databases.require_local_copy(&scope, database_id),
            DatabaseKind::Kv => self.databases.require_kv_local_copy(&scope, database_id),
        };
        if require_copy().is_err() {
            return Access::Unavailable;
        }
        let access = self
            .authorizer
            .authorize(
                self.server.endpoint().id(),
                connection.remote_id(),
                &ReplicaResource {
                    owner_subject: resource.owner_subject.clone(),
                    application_id: resource.application_id.clone(),
                    kind: match resource.kind {
                        DatabaseKind::Sql => "sql",
                        DatabaseKind::Kv => "kv",
                    }
                    .into(),
                    resource_id: resource.database_id.clone(),
                },
            )
            .await;
        if access != Access::Granted {
            return access;
        }
        if self.cancellation_token.is_cancelled()
            || !self.admission.allows()
            || require_copy().is_err()
        {
            Access::Unavailable
        } else if self.server.peers().contains(connection.remote_id()) {
            Access::Granted
        } else {
            Access::Denied
        }
    }

    async fn require_authorized(
        &self,
        resource: &DatabaseResourceDescriptor,
        connection: &Connection,
    ) -> io::Result<()> {
        self.authorize(resource, connection)
            .await
            .require("database resource")
    }

    pub(crate) async fn accept_stream(
        &self,
        connection: Connection,
        mut send: iroh::endpoint::SendStream,
        mut recv: iroh::endpoint::RecvStream,
    ) {
        let _ = self.admission.run(&self.server, connection.remote_id(), Box::pin(async {
        let result = tokio::select! {
            biased;
            () = self.cancellation_token.cancelled() => return,
            () = sleep(SESSION_TIMEOUT) => Err(io::Error::new(io::ErrorKind::TimedOut, "database sync deadline expired")),
            result = async {
                let handshake: DatabaseSyncHandshake = serde_json::from_slice(&read_frame(&mut recv, MAX_HANDSHAKE_BYTES).await?).map_err(io::Error::other)?;
                self.require_authorized(&handshake.resource, &connection).await?;
                let _permit = self.sessions.inbound(self.server.endpoint().id(), connection.remote_id(), &handshake.resource).await;
                let database_id = handshake.resource.database_id.parse::<DatabaseId>().map_err(io::Error::other)?;
                let namespace = Namespace { owner_subject: handshake.resource.owner_subject.clone(), application_id: handshake.resource.application_id.parse().map_err(io::Error::other)? };
                if handshake.deleted {
                    self.require_authorized(&handshake.resource, &connection).await?;
                    match handshake.resource.kind {
                        DatabaseKind::Sql => {
                            self.databases.apply_tombstone(&namespace, database_id)?;
                            self.readiness.clear(
                                &namespace.owner_subject,
                                namespace.application_id,
                                ResourceKind::Sql,
                                database_id,
                            );
                        }
                        DatabaseKind::Kv => {
                            self.databases.apply_kv_tombstone(&namespace, database_id)?;
                            self.readiness.clear(
                                &namespace.owner_subject,
                                namespace.application_id,
                                ResourceKind::Kv,
                                database_id,
                            );
                        }
                    }
                    self.require_authorized(&handshake.resource, &connection).await?;
                    return write_frame(&mut send, b"OK").await;
                }
                self.require_authorized(&handshake.resource, &connection).await?;
                write_frame(&mut send, b"OK").await?;
                self.exchange(connection, handshake.resource, send, recv, SyncRole::Responder, &mut None).await
            } => result,
        };
        if let Err(error) = result {
            log::debug!("database sync session ended: {error}");
        }
        })).await;
    }

    async fn exchange(
        &self,
        connection: Connection,
        resource: DatabaseResourceDescriptor,
        send: iroh::endpoint::SendStream,
        recv: iroh::endpoint::RecvStream,
        role: SyncRole,
        subscription: &mut Option<ofdb_sync::ChangeSubscription>,
    ) -> io::Result<()> {
        self.require_authorized(&resource, &connection).await?;
        let id = resource.database_id.parse().map_err(io::Error::other)?;
        let scope = Namespace {
            owner_subject: resource.owner_subject.clone(),
            application_id: resource.application_id.parse().map_err(io::Error::other)?,
        };
        let kind = resource.kind;
        let checkpoint_key = DatabaseSessions::key(connection.remote_id(), &resource);
        let generation = self.admission.generation();
        let handler = self.clone();
        let session = SessionAccess::default();
        let record = session.clone();
        let authorize: FrameAuthorizer = Arc::new(move || {
            let record = record.clone();
            let handler = handler.clone();
            let resource = resource.clone();
            let connection = connection.clone();
            Box::pin(async move {
                let access = handler.authorize(&resource, &connection).await;
                // A policy change during the check makes its result stale.
                let current = handler.admission.generation() == generation;
                let access = if current { access } else { Access::Unavailable };
                record.record(access)
            })
        });
        let mut database_transport = DatabaseTransport::new(send, recv);
        if kind == DatabaseKind::Kv {
            database_transport = database_transport.with_frame_limit(KV_STREAM_FRAME_BYTES);
        }
        let mut transport = AuthorizedTransport {
            transport: database_transport,
            authorize: authorize.clone(),
        };
        match kind {
            DatabaseKind::Sql => {
                let sql = self
                    .databases
                    .open_selected(&scope, id)?
                    .ok_or_else(|| io::Error::other("selected SQL resource missing"))?;
                if subscription.is_none() {
                    *subscription = sql.sync_changes().ok();
                }
                let before = sql.change_watermark().ok().flatten();
                let work = subscription
                    .as_mut()
                    .map(ofdb_sync::ChangeSubscription::pending);
                let selection =
                    work.as_ref()
                        .map_or(ofdb_sql::history::SyncSelection::All, |work| {
                            let mut tables = Vec::new();
                            let mut rows = Vec::new();
                            for invalidation in work.invalidations() {
                                match invalidation {
                                    ofdb_sync::StorageInvalidation::All => {
                                        return ofdb_sql::history::SyncSelection::All;
                                    }
                                    ofdb_sync::StorageInvalidation::Table(table) => {
                                        tables.push(table.clone());
                                    }
                                    ofdb_sync::StorageInvalidation::Key { table, key } => {
                                        if let Ok(row) = uuid::Uuid::from_slice(key) {
                                            rows.push(ofdb_sql::history::SyncKey::Row {
                                                table: table.clone(),
                                                row,
                                            });
                                        } else {
                                            return ofdb_sql::history::SyncSelection::All;
                                        }
                                    }
                                }
                            }
                            if tables.is_empty() && rows.is_empty() {
                                ofdb_sql::history::SyncSelection::All
                            } else {
                                ofdb_sql::history::SyncSelection::Selected { tables, rows }
                            }
                        });
                let result = sql
                    .history_session()
                    .exchange_selected(
                        &mut transport,
                        &SessionConfig::default(),
                        role,
                        selection,
                        || check_apply(authorize.clone(), self.cancellation_token.clone()),
                    )
                    .await
                    .map_err(sql_sync_error);
                session.classify(result)?;
                let after = sql.change_watermark().ok().flatten();
                if let Some(after) = after
                    && before.as_deref() == Some(after.as_str())
                {
                    self.readiness.record(
                        &scope.owner_subject,
                        scope.application_id,
                        ResourceKind::Sql,
                        id,
                        after,
                    );
                }
                if let (Some(subscription), Some(work)) = (subscription.as_mut(), work.as_ref()) {
                    subscription.acknowledge(work);
                }
                Ok(())
            }
            DatabaseKind::Kv => {
                let kv = self
                    .databases
                    .open_kv_selected(&scope, id)?
                    .ok_or_else(|| io::Error::other("selected KV resource missing"))?;
                if subscription.is_none() {
                    *subscription = kv.sync_changes().ok();
                }
                let before = kv.change_watermark();
                let wake_work = subscription
                    .as_mut()
                    .map(ofdb_sync::ChangeSubscription::pending);
                let checkpoint = self.sessions.checkpoint(&checkpoint_key, generation, &kv)?;
                let role = match role {
                    SyncRole::Initiator => ofdb_kv::history::SyncRole::Initiator,
                    SyncRole::Responder => ofdb_kv::history::SyncRole::Responder,
                };
                let result = checkpoint
                    .exchange(
                        &kv,
                        &mut transport,
                        role,
                        ofdb_kv::SyncConfig {
                            max_frame_bytes: KV_STREAM_FRAME_BYTES,
                            ..crate::sync_limits::kv_sync_config()
                        },
                        || check_apply(authorize.clone(), self.cancellation_token.clone()),
                    )
                    .await
                    .map_err(kv_sync_error);
                let result = session.classify(result);
                if result.as_ref().is_err_and(crate::sync_limits::is_terminal) {
                    self.sessions.discard_checkpoint(&checkpoint_key);
                }
                result?;
                if let Some(after) = kv.change_watermark()
                    && before.as_deref() == Some(after.as_str())
                {
                    self.readiness.record(
                        &scope.owner_subject,
                        scope.application_id,
                        ResourceKind::Kv,
                        id,
                        after,
                    );
                }
                if let (Some(subscription), Some(work)) =
                    (subscription.as_mut(), wake_work.as_ref())
                {
                    subscription.acknowledge(work);
                }
                Ok(())
            }
        }
    }
}

impl core::fmt::Debug for DatabaseProtocolHandler {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("DatabaseProtocolHandler")
            .finish_non_exhaustive()
    }
}

impl ProtocolHandler for DatabaseProtocolHandler {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        loop {
            let (send, mut recv) = tokio::select! {
                () = self.cancellation_token.cancelled() => return Ok(()),
                result = connection.accept_bi() => result?,
            };
            let mut kind = [0];
            tokio::select! {
                () = self.cancellation_token.cancelled() => return Ok(()),
                result = recv.read_exact(&mut kind) => if result.is_err() { continue; },
            }
            if kind[0] == DATABASE_STREAM_KIND {
                self.accept_stream(connection.clone(), send, recv).await;
            }
        }
    }
}

pub(crate) fn descriptor(resource: &ReplicaResource) -> Option<DatabaseResourceDescriptor> {
    let kind = match resource.kind.as_str() {
        "sql" => DatabaseKind::Sql,
        "kv" => DatabaseKind::Kv,
        _ => return None,
    };
    Some(DatabaseResourceDescriptor {
        kind,
        owner_subject: resource.owner_subject.clone(),
        application_id: resource.application_id.clone(),
        database_id: resource.resource_id.clone(),
    })
}

struct AuthorizedTransport<T = DatabaseTransport> {
    transport: T,
    authorize: FrameAuthorizer,
}
impl<T: SyncTransport<Error = io::Error> + Send> SyncTransport for AuthorizedTransport<T> {
    type Error = io::Error;
    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        require_frame(&self.authorize).await?;
        let frame = self.transport.receive().await?;
        require_frame(&self.authorize).await?;
        Ok(frame)
    }
    async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        require_frame(&self.authorize).await?;
        self.transport.send(frame).await
    }
}
async fn require_frame(authorize: &FrameAuthorizer) -> io::Result<()> {
    authorize().await.require("database sync")
}
async fn check_apply(
    authorize: FrameAuthorizer,
    cancellation: CancellationToken,
) -> Result<(), String> {
    let permitted = tokio::select! { biased;
        () = cancellation.cancelled() => return Err("database sync cancelled".into()),
        permitted = authorize() => permitted,
    };
    if cancellation.is_cancelled() {
        Err("database sync cancelled".into())
    } else if permitted == Access::Granted {
        Ok(())
    } else {
        Err("database sync access revoked before apply".into())
    }
}
fn sql_sync_error(error: ofdb_sql::history::SyncError<io::Error>) -> io::Error {
    match error {
        ofdb_sql::history::SyncError::PreApply(reason) => {
            io::Error::new(io::ErrorKind::PermissionDenied, reason)
        }
        ofdb_sql::history::SyncError::Transport(error) => error,
        error => io::Error::other(error),
    }
}
fn kv_sync_error(error: ofdb_kv::history::Error<io::Error>) -> io::Error {
    use ofdb_kv::history::{Error, Rejection};

    let kind = match error {
        Error::Transport(error) | Error::BatchRejected(error) => return error,
        Error::PreApply(_) | Error::Rejected(Rejection::Access) => io::ErrorKind::PermissionDenied,
        Error::Interrupted | Error::Rejected(Rejection::Interrupted) => io::ErrorKind::Interrupted,
        Error::Storage(_) | Error::Rejected(Rejection::Storage) => io::ErrorKind::Other,
        Error::FrameTooLarge
        | Error::SessionTooLarge { .. }
        | Error::Capacity { .. }
        | Error::Rejected(Rejection::Capacity) => io::ErrorKind::FileTooLarge,
        Error::Validation(_) | Error::Rejected(Rejection::Validation) => {
            io::ErrorKind::InvalidInput
        }
        _ => io::ErrorKind::InvalidData,
    };
    io::Error::new(kind, error.to_string())
}
async fn read_frame(recv: &mut iroh::endpoint::RecvStream, max: usize) -> io::Result<Vec<u8>> {
    let mut length = [0; 4];
    recv.read_exact(&mut length)
        .await
        .map_err(io::Error::other)?;
    let length = u32::from_be_bytes(length) as usize;
    if length > max {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "database sync handshake too large",
        ));
    }
    let mut frame = vec![0; length];
    recv.read_exact(&mut frame)
        .await
        .map_err(io::Error::other)?;
    Ok(frame)
}
async fn write_frame(send: &mut iroh::endpoint::SendStream, frame: &[u8]) -> io::Result<()> {
    if frame.len() > MAX_HANDSHAKE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "database sync handshake too large",
        ));
    }
    send.write_all(&(frame.len() as u32).to_be_bytes())
        .await
        .map_err(io::Error::other)?;
    send.write_all(frame).await.map_err(io::Error::other)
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

#[cfg(test)]
#[path = "database_protocol_tests.rs"]
mod tests;
