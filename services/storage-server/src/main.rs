#![allow(clippy::absolute_paths, reason = "std::io::Result in main signature")]

#[tokio::main]
async fn main() -> std::io::Result<()> {
    use storage_server::cli::run;

    run().await
}
