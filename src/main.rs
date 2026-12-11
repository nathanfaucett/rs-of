use std::io;

#[tokio::main]
async fn main() -> io::Result<()> {
    unified_server::run().await
}
