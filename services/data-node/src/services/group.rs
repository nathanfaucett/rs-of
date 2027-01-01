//! The Device service's access to the Node group, in one process or over the service listener.

use std::{io, sync::Arc, time::Duration};

use db::{NodeConnection, Service, Store};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tokio::time::timeout;
use tonic::{Request, Response, Status, transport::Channel};

use super::{
    channel::connect,
    proto::{
        Body,
        group_client::GroupClient,
        group_server::{Group as Protocol, GroupServer},
    },
    stores::check,
};
use crate::{Invite, Member, NodeGroup, PairingError, PendingInvite, node_group::TIMEOUT};

#[derive(Deserialize, Serialize)]
enum Operation {
    Members,
    Invitations,
    Invite,
    Confirm {
        id: String,
        public_key: String,
        applications: Vec<String>,
        users: Vec<String>,
    },
    Rename {
        id: String,
        name: String,
    },
    SetRule {
        id: String,
        applications: Vec<String>,
        users: Vec<String>,
    },
    Remove {
        id: String,
    },
}

/// Returns the JSON of one `Result<_, PairingError>`.
async fn run(group: &Arc<NodeGroup>, operation: Operation) -> Result<Vec<u8>, serde_json::Error> {
    match operation {
        Operation::Members => json(Ok(group.members().await)),
        Operation::Invitations => json(Ok(group.invitations())),
        Operation::Invite => json(group.invite()),
        Operation::Confirm {
            id,
            public_key,
            applications,
            users,
        } => json(group.confirm(&id, &public_key, applications, users).await),
        Operation::Rename { id, name } => json(group.rename(&id, name).await),
        Operation::SetRule {
            id,
            applications,
            users,
        } => json(group.set_rule(&id, applications, users).await),
        Operation::Remove { id } => json(group.remove(&id).await),
    }
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "callers pass results directly"
)]
fn json<T: Serialize>(result: Result<T, PairingError>) -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_vec(&result)
}

/// The group of the Node that the services use.
#[derive(Clone)]
pub struct NodeGroupClient(Backend);

#[derive(Clone)]
enum Backend {
    Local(Arc<NodeGroup>),
    Remote {
        client: GroupClient<Channel>,
        deadline: Duration,
    },
}

impl NodeGroupClient {
    /// Reaches a Node in this process. The rules are those of the network listener.
    ///
    /// # Errors
    /// Returns `PermissionDenied` unless `service` is the Device service.
    pub fn local(service: Service, group: Arc<NodeGroup>) -> io::Result<Self> {
        check(service, Store::Devices)?;
        Ok(Self(Backend::Local(group)))
    }

    /// # Errors
    /// Returns an error if the configuration is invalid or the Node does not answer in time.
    pub async fn connect(node: &NodeConnection) -> io::Result<Self> {
        let (channel, origin) = connect(node, Store::Devices).await?;
        Ok(Self(Backend::Remote {
            client: GroupClient::with_origin(channel, origin),
            deadline: node.deadline(),
        }))
    }

    async fn call<T: DeserializeOwned>(&self, operation: Operation) -> Result<T, PairingError> {
        let unavailable = |error: String| PairingError::Unavailable(error);
        let reply = match &self.0 {
            Backend::Local(group) => run(group, operation)
                .await
                .map_err(|error| unavailable(error.to_string()))?,
            Backend::Remote { client, deadline } => {
                // The Node waits this long for the new Node to save the group.
                let deadline = match &operation {
                    Operation::Confirm { .. } => *deadline + 2 * TIMEOUT,
                    _ => *deadline,
                };
                let json = serde_json::to_vec(&operation)
                    .map_err(|error| unavailable(error.to_string()))?;
                let mut client = client.clone();
                timeout(deadline, client.call(Body { json }))
                    .await
                    .map_err(|elapsed| unavailable(elapsed.to_string()))?
                    .map_err(|status| unavailable(status.to_string()))?
                    .into_inner()
                    .json
            }
        };
        serde_json::from_slice::<Result<T, PairingError>>(&reply)
            .map_err(|error| unavailable(error.to_string()))?
    }

    /// Trusted members, with the Node that the services use first.
    ///
    /// # Errors
    /// Returns `Unavailable` if the Node cannot be reached.
    pub async fn members(&self) -> Result<Vec<Member>, PairingError> {
        self.call(Operation::Members).await
    }

    /// # Errors
    /// Returns `Unavailable` if the Node cannot be reached.
    pub async fn invitations(&self) -> Result<Vec<PendingInvite>, PairingError> {
        self.call(Operation::Invitations).await
    }

    /// See [`NodeGroup::invite`].
    ///
    /// # Errors
    /// Returns the Node's error, or `Unavailable` if it cannot be reached.
    pub async fn invite(&self) -> Result<Invite, PairingError> {
        self.call(Operation::Invite).await
    }

    /// See [`NodeGroup::confirm`].
    ///
    /// # Errors
    /// Returns the Node's error, or `Unavailable` if it cannot be reached.
    pub async fn confirm(
        &self,
        id: String,
        public_key: String,
        applications: Vec<String>,
        users: Vec<String>,
    ) -> Result<(), PairingError> {
        self.call(Operation::Confirm {
            id,
            public_key,
            applications,
            users,
        })
        .await
    }

    /// See [`NodeGroup::rename`].
    ///
    /// # Errors
    /// Returns the Node's error, or `Unavailable` if it cannot be reached.
    pub async fn rename(&self, id: String, name: String) -> Result<(), PairingError> {
        self.call(Operation::Rename { id, name }).await
    }

    /// See [`NodeGroup::set_rule`].
    ///
    /// # Errors
    /// Returns the Node's error, or `Unavailable` if it cannot be reached.
    pub async fn set_rule(
        &self,
        id: String,
        applications: Vec<String>,
        users: Vec<String>,
    ) -> Result<(), PairingError> {
        self.call(Operation::SetRule {
            id,
            applications,
            users,
        })
        .await
    }

    /// See [`NodeGroup::remove`].
    ///
    /// # Errors
    /// Returns the Node's error, or `Unavailable` if it cannot be reached.
    pub async fn remove(&self, id: String) -> Result<(), PairingError> {
        self.call(Operation::Remove { id }).await
    }
}

/// Serves the group of one Node to the network listener.
pub struct Listener(Arc<NodeGroup>);

#[tonic::async_trait]
impl Protocol for Listener {
    async fn call(&self, request: Request<Body>) -> Result<Response<Body>, Status> {
        let operation = serde_json::from_slice(&request.into_inner().json)
            .map_err(|error| Status::invalid_argument(error.to_string()))?;
        let json = run(&self.0, operation)
            .await
            .map_err(|error| Status::internal(error.to_string()))?;
        Ok(Response::new(Body { json }))
    }
}

pub const fn service(group: Arc<NodeGroup>) -> GroupServer<Listener> {
    GroupServer::new(Listener(group))
}
