#![allow(clippy::absolute_paths, reason = "std::io::Result in main signature")]
#![allow(clippy::large_futures, reason = "Main future is large by design")]

#[tokio::main]
async fn main() -> std::io::Result<()> {
    use idp_server::cli::run::run;

    run().await
}
