#![allow(
    clippy::absolute_paths,
    reason = "binary entry point uses fully qualified paths"
)]
#[tokio::main]
async fn main() -> std::io::Result<()> {
    management_server::cli::run().await
}
