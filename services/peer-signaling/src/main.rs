mod config;
mod server;

use std::process::ExitCode;

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    if let Err(error) = server::run().await {
        eprintln!("peer-signaling: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
