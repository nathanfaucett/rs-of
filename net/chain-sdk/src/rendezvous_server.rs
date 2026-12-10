#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use std::{env::args, error::Error, net::SocketAddr, time::Duration};

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use tokio::net::TcpListener;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use of_chain_sdk::rendezvous::Rendezvous;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let address: SocketAddr = args()
        .nth(1)
        .as_deref()
        .unwrap_or("127.0.0.1:8080")
        .parse()?;
    let listener = TcpListener::bind(address).await?;
    axum::serve(listener, Rendezvous::new(Duration::from_secs(60)).router()).await?;
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn main() {
    use std::process::exit;

    eprintln!("Chain rendezvous is not supported on this platform");
    exit(1);
}
