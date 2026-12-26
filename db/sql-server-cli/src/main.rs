use std::{error::Error as StdError, fs, io, net::SocketAddr, path::PathBuf, sync::Arc};

use clap::Parser;
use tokio::{net::TcpListener, signal};

#[derive(Debug, Parser)]
#[command(about = "Run an ofdb SQL database server")]
struct Args {
    #[arg(long, env = "OFDB_DATA", value_name = "FILE")]
    database: PathBuf,

    #[arg(long, env = "OFDB_ADDR", default_value = "0.0.0.0:8081")]
    address: SocketAddr,

    /// Serve PostgreSQL simple queries on this loopback address.
    #[arg(long, conflicts_with_all = ["address", "tls_cert", "tls_key", "tls_client_ca"])]
    postgres_wire: Option<SocketAddr>,

    #[arg(long, env = "OFDB_TLS_CERT")]
    tls_cert: Option<PathBuf>,

    #[arg(long, env = "OFDB_TLS_KEY")]
    tls_key: Option<PathBuf>,

    #[arg(long, env = "OFDB_TLS_CLIENT_CA")]
    tls_client_ca: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn StdError + Send + Sync>> {
    run(Args::parse()).await
}

async fn run(args: Args) -> Result<(), Box<dyn StdError + Send + Sync>> {
    let database = ofdb_sql::Database::open(args.database)?;
    if let Some(address) = args.postgres_wire {
        let listener = TcpListener::bind(address).await?;
        database.serve_postgres_wire(listener, shutdown()).await?;
        return Ok(());
    }
    let database = Arc::new(database);
    let identity = load_identity(args.tls_cert, args.tls_key)?;
    let client_ca = load_client_ca(args.tls_client_ca, identity.is_some())?;

    database
        .serve_tcp_with_mtls(args.address, identity, client_ca, shutdown())
        .await
}

async fn shutdown() {
    signal::ctrl_c().await.expect("failed to listen for Ctrl-C");
}

fn load_identity(
    certificate: Option<PathBuf>,
    private_key: Option<PathBuf>,
) -> io::Result<Option<(Vec<u8>, Vec<u8>)>> {
    match (certificate, private_key) {
        (Some(certificate), Some(private_key)) => {
            Ok(Some((fs::read(certificate)?, fs::read(private_key)?)))
        }
        (None, None) => Ok(None),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "OFDB_TLS_CERT and OFDB_TLS_KEY must be set together",
        )),
    }
}

fn load_client_ca(
    certificate: Option<PathBuf>,
    identity_configured: bool,
) -> io::Result<Option<Vec<u8>>> {
    match (certificate, identity_configured) {
        (Some(_), false) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "client CA requires OFDB_TLS_CERT and OFDB_TLS_KEY",
        )),
        (Some(certificate), true) => Ok(Some(fs::read(certificate)?)),
        (None, _) => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use std::{io::ErrorKind, path::PathBuf};

    use super::{load_client_ca, load_identity};

    #[test]
    fn tls_identity_requires_certificate_and_key_as_a_pair() {
        let error = load_identity(Some(PathBuf::from("cert.pem")), None)
            .expect_err("certificate without key must fail");
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
        load_identity(None, Some(PathBuf::from("key.pem")))
            .expect_err("key without certificate must fail");
        assert!(
            load_identity(None, None)
                .expect("no TLS files means plaintext transport")
                .is_none()
        );
    }

    #[test]
    fn client_ca_requires_server_identity() {
        let error = load_client_ca(Some(PathBuf::from("client-ca.pem")), false)
            .expect_err("client CA without server TLS must fail");
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
        assert!(
            load_client_ca(None, false)
                .expect("client CA is optional")
                .is_none()
        );
    }
}
