use std::{io, time::Duration};

use db::{NodeConnection, Store};
use tokio::time::timeout;
use tonic::transport::{Certificate, Channel, ClientTlsConfig, Identity, Uri};

const KEEPALIVE: Duration = Duration::from_secs(20);

/// Opens the mutual TLS channel of one store. The returned origin names the store.
pub async fn connect(node: &NodeConnection, store: Store) -> io::Result<(Channel, Uri)> {
    node.validate()?;
    let tls = node.tls()?;
    let origin: Uri = node
        .store_endpoint(store)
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
    Ok((channel, origin))
}
