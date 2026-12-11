#![allow(
    clippy::absolute_paths,
    clippy::large_futures,
    reason = "example dispatches service run futures with generated paths"
)]
#[tokio::main]
async fn main() -> std::io::Result<()> {
    match std::env::var("OF_SYSTEM_SERVICE").as_deref() {
        Ok("idp") => idp_server::cli::run::run().await,
        Ok("device") => device_server::cli::run::run().await,
        Ok("storage") => storage_server::cli::run().await,
        Ok("management") => management_server::cli::run().await,
        service => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("unknown OF_SYSTEM_SERVICE: {service:?}"),
        )),
    }
}
