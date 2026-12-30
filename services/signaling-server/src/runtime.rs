use std::{io::Result, net::SocketAddr};

use tokio::net::TcpListener;

use crate::config::bind_address;
use crate::router::router;

/// Start the standalone signaling server with limits from the environment.
///
/// # Errors
/// Returns an error if configuration, binding, or serving fails.
pub async fn run() -> Result<()> {
    let router = router()?;
    let listener = TcpListener::bind(bind_address()?).await?;
    println!("listening on {}", listener.local_addr()?);
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
}
