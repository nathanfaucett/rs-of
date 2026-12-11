use std::process::ExitCode;

use signaling_server::run;

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    if let Err(error) = run().await {
        eprintln!("signaling-server: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
