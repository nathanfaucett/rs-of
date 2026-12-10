use iroh_relay::server::{RelayConfig, Server, ServerConfig};
#[tokio::main(flavor = "current_thread")]
async fn main() {
    let mut config = ServerConfig::default();
    config.relay = Some(RelayConfig::new(([127, 0, 0, 1], 0)));
    let mut server = Server::spawn(config).await.expect("local relay");
    println!("http://{}/", server.http_addr().expect("listen address"));
    server
        .join()
        .await
        .expect("relay task")
        .expect("running relay");
}
