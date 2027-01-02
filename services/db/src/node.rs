use std::{error::Error, fs, io, path::PathBuf, time::Duration};

use ofdb_kv::Client as KvClient;
use ofdb_sql::Client;
use serde::{Deserialize, Serialize};
use tokio::time::timeout;

/// A service that a Node accepts. Its client certificate is its identity.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "lowercase")]
pub enum Service {
    Idp,
    Management,
    Device,
    Storage,
}

/// A store that a Node opens for exactly one service.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Store {
    /// SQL: accounts, Applications, Clients, grants and refresh token records.
    Identity,
    /// KV: issuer keys that the `IdP` encrypted.
    SigningKeys,
    /// SQL: roles, permissions and assignments.
    Policy,
    /// The Node group: invitations, members and their Sync Rules.
    Devices,
    /// Resource catalogs, Resource Grants and Resources.
    Resources,
}

impl Store {
    pub const ALL: [Self; 5] = [
        Self::Identity,
        Self::SigningKeys,
        Self::Policy,
        Self::Devices,
        Self::Resources,
    ];

    #[must_use]
    pub const fn service(self) -> Service {
        match self {
            Self::Identity | Self::SigningKeys => Service::Idp,
            Self::Policy => Service::Management,
            Self::Devices => Service::Device,
            Self::Resources => Service::Storage,
        }
    }

    /// The first path segment of every request for this store.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Identity => "identity",
            Self::SigningKeys => "signing-keys",
            Self::Policy => "policy",
            Self::Devices => "devices",
            Self::Resources => "resources",
        }
    }
}

/// How a service reaches its Node. The connection always uses mutual TLS.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NodeConnection {
    pub endpoint: String,
    pub ca_certificate: PathBuf,
    pub client_certificate: PathBuf,
    pub client_key: PathBuf,
    #[serde(default = "default_deadline")]
    pub deadline_ms: u64,
}

const fn default_deadline() -> u64 {
    10_000
}

/// PEM files of a [`NodeConnection`].
#[allow(missing_debug_implementations, reason = "holds a private key")]
pub struct NodeTls {
    pub ca: Vec<u8>,
    pub certificate: Vec<u8>,
    pub key: Vec<u8>,
}

impl NodeConnection {
    /// # Errors
    /// Returns `InvalidInput` unless the endpoint is a bare HTTPS origin with a finite deadline.
    pub fn validate(&self) -> io::Result<()> {
        let valid = url::Url::parse(&self.endpoint).is_ok_and(|endpoint| {
            endpoint.scheme() == "https"
                && endpoint.username().is_empty()
                && endpoint.password().is_none()
                && endpoint.query().is_none()
                && endpoint.fragment().is_none()
                && endpoint.path() == "/"
                && endpoint.host_str().is_some()
        });
        if valid && (1..=300_000).contains(&self.deadline_ms) {
            return Ok(());
        }
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a Node connection requires a bare HTTPS endpoint and a deadline of 1..=300000 ms",
        ))
    }

    #[must_use]
    pub const fn deadline(&self) -> Duration {
        Duration::from_millis(self.deadline_ms)
    }

    #[must_use]
    pub fn store_endpoint(&self, store: Store) -> String {
        format!("{}/{}", self.endpoint.trim_end_matches('/'), store.name())
    }

    /// # Errors
    /// Returns an error if a certificate or key file cannot be read.
    pub fn tls(&self) -> io::Result<NodeTls> {
        let read = |path: &PathBuf| {
            fs::read(path).map_err(|error| {
                io::Error::new(error.kind(), format!("{}: {error}", path.display()))
            })
        };
        Ok(NodeTls {
            ca: read(&self.ca_certificate)?,
            certificate: read(&self.client_certificate)?,
            key: read(&self.client_key)?,
        })
    }

    /// Opens one SQL store. The Node refuses a store that belongs to another service.
    ///
    /// # Errors
    /// Returns an error if the configuration is invalid or the Node does not answer in time.
    pub async fn sql(&self, store: Store) -> io::Result<Client> {
        self.validate()?;
        let tls = self.tls()?;
        let connect = Client::connect_with_identity(
            self.store_endpoint(store),
            tls.ca,
            tls.certificate,
            tls.key,
        );
        Ok(connected(self.deadline(), connect)
            .await?
            .with_deadline(self.deadline()))
    }

    /// Opens the encrypted issuer keys. The Node accepts only the `IdP`.
    ///
    /// # Errors
    /// Returns an error if the configuration is invalid or the Node does not answer in time.
    pub async fn keys(&self) -> io::Result<KvClient> {
        self.validate()?;
        let tls = self.tls()?;
        let connect = KvClient::connect_with_identity(
            self.store_endpoint(Store::SigningKeys),
            tls.ca,
            tls.certificate,
            tls.key,
        );
        Ok(connected(self.deadline(), connect)
            .await?
            .with_deadline(self.deadline()))
    }
}

/// Runs one connection attempt within `deadline`.
async fn connected<C, E: Error + Send + Sync + 'static>(
    deadline: Duration,
    connect: impl Future<Output = Result<C, E>>,
) -> io::Result<C> {
    timeout(deadline, connect)
        .await
        .map_err(|_elapsed| {
            io::Error::new(io::ErrorKind::TimedOut, "Node connection deadline exceeded")
        })?
        .map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::NodeConnection;

    #[test]
    fn a_node_connection_requires_https() {
        let connection = |endpoint: &str, deadline_ms| NodeConnection {
            endpoint: endpoint.into(),
            ca_certificate: "ca.pem".into(),
            client_certificate: "idp.pem".into(),
            client_key: "idp.key".into(),
            deadline_ms,
        };
        connection("https://node.example:7443", 1000)
            .validate()
            .expect("HTTPS origin");
        for (endpoint, deadline) in [
            ("http://127.0.0.1:7443", 1000),
            ("https://user:secret@node.example:7443", 1000),
            ("https://node.example:7443/identity", 1000),
            ("https://node.example:7443?store=identity", 1000),
            ("https://node.example:7443", 0),
        ] {
            connection(endpoint, deadline).validate().unwrap_err();
        }
    }
}
