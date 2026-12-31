use std::{io, pin::Pin, sync::Arc, time::Duration};

use db::{NodeConnection, Service, Store};
use futures::{Stream, StreamExt};
use tokio::{sync::mpsc, time::timeout};
use tokio_stream::wrappers::ReceiverStream;
use tonic::{
    Code, Request, Response, Status, Streaming,
    transport::{Certificate, Channel, ClientTlsConfig, Identity, Uri},
};

use super::{
    api::{Call, Failure, Open, Operation},
    proto::{
        Body, FromNode, ToNode,
        resources_client::ResourcesClient,
        resources_server::{Resources as Protocol, ResourcesServer},
    },
    session,
    store::ResourceStore,
    wire::{Exchange, Inbound, QUEUE},
};
use crate::services::stores::check;

/// Covers the largest file that Storage accepts, encoded as JSON.
const MAX_MESSAGE: usize = 64 * 1024 * 1024;
const KEEPALIVE: Duration = Duration::from_secs(20);

/// A service's handle to the Resources of its Node, in this process or another.
#[derive(Clone)]
pub struct Resources(Backend);

#[derive(Clone)]
enum Backend {
    Local(Arc<ResourceStore>),
    Remote {
        client: ResourcesClient<Channel>,
        deadline: Duration,
    },
}

impl Resources {
    /// Reaches a Node in this process. The rules are those of the network listener.
    ///
    /// # Errors
    /// Returns `PermissionDenied` unless `service` is Storage.
    pub fn local(service: Service, store: Arc<ResourceStore>) -> io::Result<Self> {
        check(service, Store::Resources)?;
        Ok(Self(Backend::Local(store)))
    }

    /// # Errors
    /// Returns an error if the configuration is invalid or the Node does not answer in time.
    pub async fn connect(node: &NodeConnection) -> io::Result<Self> {
        node.validate()?;
        let tls = node.tls()?;
        let origin: Uri = node
            .store_endpoint(Store::Resources)
            .parse()
            .map_err(io::Error::other)?;
        let endpoint = Channel::builder(origin.clone())
            .tls_config(
                ClientTlsConfig::new()
                    .ca_certificate(Certificate::from_pem(tls.ca))
                    .identity(Identity::from_pem(tls.certificate, tls.key)),
            )
            .map_err(io::Error::other)?
            .http2_keep_alive_interval(KEEPALIVE);
        let channel = timeout(node.deadline(), endpoint.connect())
            .await
            .map_err(|_elapsed| {
                io::Error::new(io::ErrorKind::TimedOut, "Node connection deadline exceeded")
            })?
            .map_err(io::Error::other)?;
        Ok(Self(Backend::Remote {
            client: ResourcesClient::with_origin(channel, origin)
                .max_decoding_message_size(MAX_MESSAGE)
                .max_encoding_message_size(MAX_MESSAGE),
            deadline: node.deadline(),
        }))
    }

    /// # Errors
    /// Returns the Node's error, or an error if the Node cannot be reached. `PermissionDenied`
    /// means that the local copy of the Resource is being removed.
    pub async fn call<C: Call>(&self, call: C) -> io::Result<C::Reply> {
        let reply = match &self.0 {
            Backend::Local(store) => store.call(call.into()).await?,
            Backend::Remote { client, deadline } => {
                let json = serde_json::to_vec(&call.into()).map_err(io::Error::other)?;
                let mut client = client.clone();
                timeout(*deadline, client.call(Body { json }))
                    .await
                    .map_err(|_elapsed| {
                        io::Error::new(io::ErrorKind::TimedOut, "Node deadline exceeded")
                    })?
                    .map_err(|status| from_status(&status))?
                    .into_inner()
                    .json
            }
        };
        serde_json::from_slice(&reply).map_err(io::Error::other)
    }

    /// Opens a session. The Node refuses operations that `open` does not allow.
    ///
    /// # Errors
    /// Returns `Unavailable` if the Node cannot be reached.
    pub async fn open(&self, open: &Open) -> Result<Exchange, Failure> {
        let first = serde_json::to_vec(open).map_err(|_| Failure::Malformed)?;
        let (to_node, received) = mpsc::channel(QUEUE);
        let mut exchange = match &self.0 {
            Backend::Local(store) => {
                let (sent, from_node) = mpsc::channel(QUEUE);
                let inbound: Inbound = Box::pin(ReceiverStream::new(received).map(Ok));
                tokio::spawn(session::serve(Arc::clone(store), inbound, sent));
                Exchange::new(to_node, Box::pin(ReceiverStream::new(from_node).map(Ok)))
            }
            Backend::Remote { client, deadline } => {
                let mut client = client.clone();
                let from_node = timeout(*deadline, client.exchange(ReceiverStream::new(received)))
                    .await
                    .map_err(|_elapsed| Failure::Unavailable)?
                    .map_err(|status| {
                        log::warn!("The Node refused a session: {status}");
                        Failure::Unavailable
                    })?
                    .into_inner();
                let from_node =
                    from_node.map(|message| message.map_err(|status| from_status(&status)));
                Exchange::new(to_node, Box::pin(from_node))
            }
        };
        exchange.open(first).await?;
        Ok(exchange)
    }
}

/// Error kinds that callers distinguish. A refused certificate must not look like a fenced copy.
const KINDS: [(io::ErrorKind, Code); 4] = [
    (io::ErrorKind::InvalidInput, Code::InvalidArgument),
    (io::ErrorKind::AlreadyExists, Code::AlreadyExists),
    (io::ErrorKind::PermissionDenied, Code::FailedPrecondition),
    (io::ErrorKind::NotFound, Code::NotFound),
];

#[allow(clippy::needless_pass_by_value, reason = "used by map_err")]
fn into_status(error: io::Error) -> Status {
    let code = KINDS.iter().find(|(kind, _)| *kind == error.kind());
    Status::new(
        code.map_or(Code::Unknown, |(_, code)| *code),
        error.to_string(),
    )
}

fn from_status(status: &Status) -> io::Error {
    let kind = KINDS.iter().find(|(_, code)| *code == status.code());
    io::Error::new(
        kind.map_or(io::ErrorKind::Other, |(kind, _)| *kind),
        status.message().to_owned(),
    )
}

/// Serves the Resources of one Node to the network listener.
pub(crate) struct Listener(Arc<ResourceStore>);

type Outbound = Pin<Box<dyn Stream<Item = Result<FromNode, Status>> + Send>>;

#[tonic::async_trait]
impl Protocol for Listener {
    type ExchangeStream = Outbound;

    async fn call(&self, request: Request<Body>) -> Result<Response<Body>, Status> {
        let operation: Operation = serde_json::from_slice(&request.into_inner().json)
            .map_err(|error| Status::invalid_argument(error.to_string()))?;
        let json = self.0.call(operation).await.map_err(into_status)?;
        Ok(Response::new(Body { json }))
    }

    async fn exchange(
        &self,
        request: Request<Streaming<ToNode>>,
    ) -> Result<Response<Outbound>, Status> {
        let inbound = request
            .into_inner()
            .map(|message| message.map_err(io::Error::other));
        let (sent, from_node) = mpsc::channel(QUEUE);
        tokio::spawn(session::serve(Arc::clone(&self.0), Box::pin(inbound), sent));
        Ok(Response::new(Box::pin(
            ReceiverStream::new(from_node).map(Ok),
        )))
    }
}

pub(crate) fn service(store: Arc<ResourceStore>) -> ResourcesServer<Listener> {
    ResourcesServer::new(Listener(store))
        .max_decoding_message_size(MAX_MESSAGE)
        .max_encoding_message_size(MAX_MESSAGE)
}
