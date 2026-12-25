use std::{error::Error, fs, io, net::SocketAddr, path::PathBuf, sync::Arc};

use clap::Parser;
use tokio::signal::ctrl_c;

#[derive(Debug, Parser)]
#[command(about = "Run an ofdb KV database server")]
struct Args {
    #[arg(long, env = "OFDB_DATA", value_name = "FILE")]
    database: PathBuf,

    #[arg(long, env = "OFDB_ADDR", default_value = "0.0.0.0:8080")]
    address: SocketAddr,

    /// Serve the Redis RESP2 subset on a loopback address.
    #[arg(long, conflicts_with_all = ["tls_cert", "tls_key", "tls_client_ca"])]
    redis: bool,

    #[arg(long, env = "OFDB_TLS_CERT")]
    tls_cert: Option<PathBuf>,

    #[arg(long, env = "OFDB_TLS_KEY")]
    tls_key: Option<PathBuf>,

    #[arg(long, env = "OFDB_TLS_CLIENT_CA", requires = "tls_cert")]
    tls_client_ca: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error + Send + Sync>> {
    run(Args::parse()).await
}

async fn run(args: Args) -> Result<(), Box<dyn Error + Send + Sync>> {
    let database = Arc::new(ofdb_kv::Database::open(args.database)?);
    let shutdown = async {
        ctrl_c().await.expect("failed to listen for Ctrl-C");
    };
    if args.redis {
        return database.serve_redis(args.address, shutdown).await;
    }
    let identity = load_identity(args.tls_cert, args.tls_key)?;
    let client_ca = args.tls_client_ca.map(fs::read).transpose()?;

    database
        .serve_tcp_with_client_ca(args.address, identity, client_ca, shutdown)
        .await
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

#[cfg(test)]
mod tests {
    use std::{io::ErrorKind, path::PathBuf};

    use super::load_identity;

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
}
