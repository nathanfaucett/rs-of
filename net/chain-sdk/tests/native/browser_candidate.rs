use std::env::var;
use std::fs::write;
use std::io::Error;
use std::time::Duration;

use iroh::RelayUrl;
use iroh::endpoint::{Connection, presets::Preset};
use iroh::protocol::{AcceptError, ProtocolHandler, Router};
use iroh_chain::{DATA_ALPN, EndpointIdStore, Server};
use serde_json::json;
use tokio::time::{sleep, timeout};

use super::{new_trust, test_keys};
use of_chain_sdk::Uuid;

#[derive(Debug)]
struct Control;

impl ProtocolHandler for Control {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        let (mut send, mut recv) = connection.accept_bi().await.map_err(Error::other)?;
        let request = recv.read_to_end(16).await.map_err(Error::other)?;
        assert_eq!(request, [1, 4, 9]);
        send.write_all(&[2, 5, 10]).await.map_err(Error::other)?;
        send.finish().map_err(Error::other)?;
        send.stopped().await.map_err(Error::other)?;
        Ok(())
    }
}

#[tokio::test]
#[ignore = "external Chromium gate fixture; run the evidence driver"]
async fn serve_browser_candidate_fixture() {
    let relay: RelayUrl = var("CHAIN_TEST_RELAY")
        .expect("relay URL")
        .parse()
        .expect("valid URL");
    let config = var("CHAIN_BROWSER_CONFIG").expect("browser config path");
    let root = tempfile::tempdir().expect("local trust directory");
    let keys = test_keys();
    let mut chain = new_trust(root.path(), "native", &keys, Uuid::new_v4());
    let browser = std::iter::repeat_with(iroh::SecretKey::generate)
        .find(|key| key.public().as_bytes() < &chain.public_key())
        .expect("browser is the lower-key initiator");
    chain
        .approve(*browser.public().as_bytes())
        .expect("approve browser");
    chain
        .register_sql(Uuid::new_v4(), ofdb_sql::Database::in_memory())
        .expect("register SQL");
    let preset = RelayOnly(relay.clone());
    let chain = chain.bind(preset.clone()).await.expect("bind Chain SDK");

    let allowed = EndpointIdStore::new();
    assert!(allowed.add(browser.public()));
    let control = Server::bind(preset, allowed).await.expect("bind control");
    let router = Router::builder(control.endpoint().clone())
        .accept(DATA_ALPN, Control)
        .spawn();
    {
        timeout(Duration::from_secs(15), control.endpoint().online())
            .await
            .expect("control relay registered");
    }
    timeout(Duration::from_secs(15), async {
        while chain.addr().relay_urls().next().is_none() {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("Chain relay registered");
    assert_eq!(chain.addr().ip_addrs().count(), 0);
    assert_eq!(router.endpoint().addr().ip_addrs().count(), 0);
    write(config, json!({
        "relay": relay.to_string(), "seed": browser.to_bytes().iter().map(|byte| format!("{byte:02x}")).collect::<String>(), "browser": browser.public().to_string(),
        "control": router.endpoint().id().to_string(), "chain": chain.addr().id.to_string()
    }).to_string()).expect("write ephemeral fixture config");
    sleep(Duration::from_secs(90)).await;
}

#[derive(Clone)]
struct RelayOnly(RelayUrl);

impl Preset for RelayOnly {
    fn apply(self, builder: iroh::endpoint::Builder) -> iroh::endpoint::Builder {
        iroh::endpoint::presets::Minimal
            .apply(builder)
            .clear_ip_transports()
            .relay_mode(iroh::RelayMode::custom([self.0]))
    }
}
