use std::{fs, io, net::SocketAddr, path::PathBuf};

use clap::Parser;
use idp_service::ofdb::up;
use tokio::signal::ctrl_c;

#[derive(Parser)]
struct Args {
    #[arg(long)]
    database: PathBuf,
    #[arg(long, default_value = "127.0.0.1:50051")]
    listen: SocketAddr,
    #[arg(long)]
    certificate: Option<PathBuf>,
    #[arg(long)]
    private_key: Option<PathBuf>,
    #[arg(long)]
    client_ca: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> io::Result<()> {
    let args = Args::parse();
    let (identity, client_ca) = match (&args.certificate, &args.private_key, &args.client_ca) {
        (Some(certificate), Some(key), Some(ca)) => (
            Some((fs::read(certificate)?, fs::read(key)?)),
            Some(fs::read(ca)?),
        ),
        (None, None, None) if args.listen.ip().is_loopback() => (None, None),
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "identity SQL requires mTLS; plaintext is allowed only on loopback",
            ));
        }
    };
    let database = ofdb_sql::Database::open(&args.database).map_err(io::Error::other)?;
    up(&database.client()).await.map_err(io::Error::other)?;
    database
        .serve_tcp_with_mtls(args.listen, identity, client_ca, async {
            if let Err(error) = ctrl_c().await {
                eprintln!("shutdown signal: {error}");
            }
        })
        .await
        .map_err(io::Error::other)
}
