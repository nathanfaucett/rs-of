use std::io::Result;

use tokio::net::TcpListener;

use crate::config::Config;
use crate::router::router;

/// Start the standalone signaling server with limits from the environment.
///
/// # Errors
/// Returns an error if configuration, binding, or serving fails.
pub async fn run() -> Result<()> {
    let config = Config::load()?;
    let listener = TcpListener::bind(config.bind).await?;
    println!("listening on {}", listener.local_addr()?);
    axum::serve(listener, router(config)).await
}
