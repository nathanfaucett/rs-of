use core::fmt;
use std::{io, sync::Arc};

use db::DatabaseTransport;
use device_service::{
    ofdb::DbDeviceRepo,
    security_policy::{SecurityHistory, SecuritySync},
};
use idp_service::IdpHistory;
use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh_chain::Server;
use of_model::id::Id;
use of_model::idp::contract::permission_evaluation::{IdentityAction, IdentityResource};
use ofdb_sql::{Database, SessionConfig, SyncError, SyncResult, SyncRole, SyncTransport};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SecurityContext {
    Idp,
    Device,
}

impl SecurityContext {
    #[must_use]
    pub const fn permission(self) -> (IdentityAction, IdentityResource) {
        match self {
            Self::Idp => (
                IdentityAction::IdpSecuritySync,
                IdentityResource::IdpSecurity,
            ),
            Self::Device => (
                IdentityAction::ManagementSecuritySync,
                IdentityResource::ManagementSecurity,
            ),
        }
    }
}

const SECURITY_STREAM_KIND: u8 = 3;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Handshake {
    version: u8,
    installation: String,
    member: Id,
    context: SecurityContext,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
enum Response {
    Accepted(Handshake),
    Denied,
}

#[derive(Clone)]
pub struct SecurityProtocol {
    server: Server,
    idp: IdpHistory,
    management: Arc<Database>,
    policy: Arc<Database>,
    device_repo: DbDeviceRepo,
    installation: String,
    cancellation: CancellationToken,
}

impl fmt::Debug for SecurityProtocol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecurityProtocol").finish_non_exhaustive()
    }
}

impl SecurityProtocol {
    pub fn cancel(&self) {
        self.cancellation.cancel();
    }

    #[must_use]
    pub fn new(
        server: Server,
        idp: IdpHistory,
        management: Arc<Database>,
        policy: Arc<Database>,
        installation: String,
        cancellation: CancellationToken,
    ) -> Self {
        let device_repo = DbDeviceRepo::new(management.client());
        Self {
            server,
            idp,
            management,
            policy,
            device_repo,
            installation,
            cancellation,
        }
    }

    const fn device_sync(&self) -> SecuritySync<'_> {
        SecuritySync::new(&self.device_repo)
    }

    fn device_histories(&self) -> [(&Database, SecurityHistory); 2] {
        [
            (&self.policy, SecurityHistory::IdentityPolicy),
            (&self.management, SecurityHistory::Devices),
        ]
    }

    /// # Errors
    ///
    /// Returns an error when authorization, transport, or history synchronization fails.
    pub async fn synchronize(
        &self,
        connection: &Connection,
        context: SecurityContext,
    ) -> io::Result<SyncResult> {
        self.validate_local_schema(context).await?;
        let handshake = self.local_handshake(context).await?;

        let remote = self
            .device_sync()
            .endpoint_binding(&connection.remote_id().to_string())
            .await?;
        self.authorize(connection, remote.member, context).await?;
        let (mut send, recv) = connection.open_bi().await.map_err(io::Error::other)?;
        send.write_all(&[SECURITY_STREAM_KIND])
            .await
            .map_err(io::Error::other)?;
        let mut transport = DatabaseTransport::new(send, recv);
        self.authorize(connection, remote.member, context).await?;
        transport
            .send(serde_json::to_vec(&handshake).map_err(io::Error::other)?)
            .await?;
        let data: Vec<u8> = transport.receive().await?;
        let response: Response = serde_json::from_slice(&data).map_err(io::Error::other)?;
        let Response::Accepted(remote) = response else {
            return Err(denied("peer denied security synchronization"));
        };
        self.validate_handshake(&remote, context)?;
        self.authorize(connection, remote.member, context).await?;

        self.exchange_framed(
            connection,
            remote.member,
            context,
            transport,
            SyncRole::Initiator,
        )
        .await
    }

    /// # Errors
    ///
    /// Returns an error for an unknown stream kind or failed security synchronization.
    pub async fn accept_data_stream(
        &self,
        kind: u8,
        connection: Connection,
        send: SendStream,
        recv: RecvStream,
    ) -> io::Result<()> {
        if kind != SECURITY_STREAM_KIND {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unknown DATA stream kind",
            ));
        }
        self.accept_stream(connection, send, recv).await
    }

    async fn accept_stream(
        &self,
        connection: Connection,
        send: SendStream,
        recv: RecvStream,
    ) -> io::Result<()> {
        let mut transport = DatabaseTransport::new(send, recv);
        let data: Vec<u8> = transport.receive().await?;
        let remote: Handshake = serde_json::from_slice(&data).map_err(io::Error::other)?;
        let admission = async {
            self.validate_handshake(&remote, remote.context)?;
            self.validate_local_schema(remote.context).await?;
            let local = self.local_handshake(remote.context).await?;
            self.authorize(&connection, remote.member, remote.context)
                .await?;
            Ok::<_, io::Error>(local)
        }
        .await;
        let local = admission?;
        self.authorize(&connection, remote.member, remote.context)
            .await?;
        transport
            .send(serde_json::to_vec(&Response::Accepted(local)).map_err(io::Error::other)?)
            .await?;

        self.exchange_framed(
            &connection,
            remote.member,
            remote.context,
            transport,
            SyncRole::Responder,
        )
        .await
        .map(|_| ())
    }

    /// # Errors
    ///
    /// Returns an error when a security history schema is unavailable or unreviewed.
    pub async fn validate_local_schema(&self, context: SecurityContext) -> io::Result<()> {
        if context == SecurityContext::Idp {
            return self.idp.validate_schema().await;
        }
        for (database, history) in self.device_histories() {
            history
                .validate_schema(&database.client(), &history.tables())
                .await?;
        }
        Ok(())
    }

    fn validate_handshake(&self, remote: &Handshake, context: SecurityContext) -> io::Result<()> {
        if remote.version != 1
            || remote.installation != self.installation
            || remote.context != context
            || remote.member.is_nil()
        {
            return Err(denied(
                "security synchronization Installation/context/member mismatch",
            ));
        }
        Ok(())
    }

    async fn local_handshake(&self, context: SecurityContext) -> io::Result<Handshake> {
        if self.cancellation.is_cancelled() {
            return Err(denied("security synchronization is shutting down"));
        }
        let local = self
            .device_sync()
            .endpoint_binding(&self.server.endpoint().id().to_string())
            .await?;
        let member = local.member;
        Ok(Handshake {
            version: 1,
            installation: self.installation.clone(),
            member,
            context,
        })
    }

    async fn exchange_framed(
        &self,
        connection: &Connection,
        member: Id,
        context: SecurityContext,
        mut transport: DatabaseTransport,
        role: SyncRole,
    ) -> io::Result<SyncResult> {
        self.authorize(connection, member, context).await?;
        log::debug!("starting scoped security session: {context:?}");
        let mut bindings = Vec::new();
        {
            let local = self.local_handshake(context).await?;
            let endpoints: [(Id, String); 2] = [
                (local.member, self.server.endpoint().id().to_string()),
                (member, connection.remote_id().to_string()),
            ];
            for (member, endpoint) in endpoints {
                bindings.push(self.device_sync().peer_binding(&endpoint, member).await?);
            }
        }
        let mut total = SyncResult::default();
        let mut authorized = AuthorizedSecurityTransport {
            transport: &mut transport,
            protocol: self,
            connection,
            member,
            context,
        };
        let check = || async {
            self.authorize(connection, member, context)
                .await
                .map_err(|error| error.to_string())
        };
        if context == SecurityContext::Idp {
            return self
                .idp
                .exchange(&mut authorized, role, check)
                .await
                .map_err(exchange_error);
        }
        for (database, history) in self.device_histories() {
            let result = database
                .exchange_history(
                    &mut authorized,
                    &SessionConfig::default(),
                    role,
                    &history.tables(),
                    |table, column, value| {
                        history.validate_value(table, column, value, &self.installation)
                    },
                    |view| {
                        history
                            .validate_candidate(view, &bindings)
                            .map_err(|e| e.to_string())
                    },
                    check,
                )
                .await
                .map_err(exchange_error)?;
            accumulate(&mut total, &result);
        }
        Ok(total)
    }

    async fn authorize(
        &self,
        connection: &Connection,
        member: Id,
        _context: SecurityContext,
    ) -> io::Result<()> {
        if self.cancellation.is_cancelled() {
            return Err(denied("security synchronization is shutting down"));
        }
        self.device_sync()
            .peer_binding(&connection.remote_id().to_string(), member)
            .await?;
        Ok(())
    }
}

struct AuthorizedSecurityTransport<'a, T> {
    transport: &'a mut T,
    protocol: &'a SecurityProtocol,
    connection: &'a Connection,
    member: Id,
    context: SecurityContext,
}
impl<T: SyncTransport<Error = io::Error> + Send> SyncTransport
    for AuthorizedSecurityTransport<'_, T>
{
    type Error = io::Error;
    async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        self.protocol
            .authorize(self.connection, self.member, self.context)
            .await?;
        self.transport.send(frame).await
    }
    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        self.protocol
            .authorize(self.connection, self.member, self.context)
            .await?;
        let frame = self.transport.receive().await?;
        self.protocol
            .authorize(self.connection, self.member, self.context)
            .await?;
        Ok(frame)
    }
}

fn exchange_error(error: SyncError<io::Error>) -> io::Error {
    match error {
        SyncError::PreApply(reason) => denied(reason),
        SyncError::Transport(error) => error,
        error => io::Error::other(error.to_string()),
    }
}

fn denied(reason: impl fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, reason.to_string())
}

const fn accumulate(total: &mut SyncResult, result: &SyncResult) {
    total.received_units += result.received_units;
    total.sent_units += result.sent_units;
    total.received_changes += result.received_changes;
    total.sent_changes += result.sent_changes;
    total.received_snapshots += result.received_snapshots;
    total.sent_snapshots += result.sent_snapshots;
}

#[cfg(test)]
#[allow(
    clippy::absolute_paths,
    reason = "Keep the existing native stream fixture self-contained"
)]
mod test_fixtures {
    include!("security_protocol_test_fixtures.rs");
}

#[cfg(test)]
#[allow(
    clippy::absolute_paths,
    clippy::clone_on_ref_ptr,
    clippy::large_futures,
    clippy::similar_names,
    clippy::too_many_lines,
    reason = "Keep the existing end-to-end history scenario together"
)]
mod sync_tests {
    include!("security_sync_tests.rs");
}

#[cfg(test)]
#[allow(
    clippy::absolute_paths,
    clippy::clone_on_ref_ptr,
    clippy::large_futures,
    clippy::too_many_lines,
    reason = "Keep the existing native authorization scenarios together"
)]
mod outbound_tests {
    include!("security_outbound_tests.rs");
}

#[cfg(test)]
#[allow(
    clippy::absolute_paths,
    clippy::clone_on_ref_ptr,
    clippy::large_futures,
    clippy::too_many_lines,
    reason = "Keep the existing wire-protocol and recovery scenarios together"
)]
mod history_tests {
    include!("security_history_tests.rs");
}
