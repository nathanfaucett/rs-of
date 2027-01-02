#![cfg(unix)]

mod resources;
mod support;

use std::{process::Command, time::Duration};

use data_node::{NodeGroupClient, PairingError};
use db::Store;
use iroh::{Endpoint, EndpointAddr, SecretKey, endpoint::presets};
use ofdb_kv::{Client as KvClient, Value};
use support::{
    Credentials, Node, configure_services, on_large_stack, provision, provision_with_peer,
};
use tokio::time::timeout;

fn node_command() -> Command {
    Command::new(env!("CARGO_BIN_EXE_data-node"))
}

const SQL: [(&str, Store); 2] = [("idp", Store::Identity), ("management", Store::Policy)];

#[test]
fn each_service_reaches_only_its_own_stores() {
    on_large_stack(async {
        let root = tempfile::tempdir().expect("Node root");
        let keys = tempfile::tempdir().expect("credentials");
        let credentials = Credentials::issue(keys.path());
        let address = provision(root.path(), &credentials).await;
        let node = Node::start(root.path());
        for (service, own) in SQL {
            for (_, store) in SQL {
                let client = credentials
                    .connection(service, address)
                    .sql(store)
                    .await
                    .expect("TLS connection");
                let created = client
                    .execute_sql("CREATE TABLE notes (id TEXT PRIMARY KEY)", None)
                    .await;
                assert_eq!(created.is_ok(), own == store, "{service} on {store:?}");
            }
        }
        for service in ["idp", "management", "device", "storage"] {
            let written = signing_keys(&credentials.connection(service, address))
                .await
                .set("key", Value::Blob(vec![7]), None)
                .await;
            assert_eq!(written.is_ok(), service == "idp", "{service}: {written:?}");
        }
        node.stop();

        // The services hold nothing, so a new process finds the same data.
        let node = Node::start(root.path());
        for (service, store) in SQL {
            credentials
                .connection(service, address)
                .sql(store)
                .await
                .expect("reconnect")
                .execute_sql("SELECT id FROM notes", None)
                .await
                .expect("retained table");
        }
        let key = signing_keys(&credentials.connection("idp", address))
            .await
            .get("key")
            .await
            .expect("read");
        assert_eq!(key, Some(Value::Blob(vec![7])));
        node.stop();
    });
}

#[test]
fn only_the_device_service_reaches_the_group() {
    on_large_stack(async {
        let root = tempfile::tempdir().expect("Node root");
        let keys = tempfile::tempdir().expect("credentials");
        let credentials = Credentials::issue(keys.path());
        let address = provision(root.path(), &credentials).await;
        let node = Node::start(root.path());
        for service in support::SERVICES {
            let group = NodeGroupClient::connect(&credentials.connection(service, address))
                .await
                .expect("TLS connection");
            let listed = group.members().await;
            let invited = group.invite().await;
            assert_eq!(listed.is_ok(), service == "device", "{service}: {listed:?}");
            assert_eq!(invited.is_ok(), service == "device", "{service}");
        }
        let device = credentials.connection("device", address);
        for store in [Store::Identity, Store::Policy] {
            let client = device.sql(store).await.expect("TLS connection");
            client
                .schema(&[], None)
                .await
                .expect_err("the Device service owns no SQL store");
        }

        // The group is on the Node, so a new Node process has the same one.
        let group = NodeGroupClient::connect(&device).await.expect("connect");
        let before = group.members().await.expect("members").remove(0);
        assert!(before.local);
        group
            .rename(before.id.clone(), "Cellar".into())
            .await
            .expect("rename");
        let refused = group.remove(before.id.clone()).await;
        assert!(
            matches!(refused, Err(PairingError::ServicesNode)),
            "{refused:?}"
        );
        node.stop();
        let stopped = group.members().await;
        assert!(
            matches!(stopped, Err(PairingError::Unavailable(_))),
            "{stopped:?}"
        );
        let node = Node::start(root.path());
        let group = NodeGroupClient::connect(&device).await.expect("reconnect");
        let after = group.members().await.expect("members").remove(0);
        assert_eq!((after.id, after.name.as_str()), (before.id, "Cellar"));
        node.stop();
    });
}

async fn signing_keys(node: &db::NodeConnection) -> KvClient {
    let tls = node.tls().expect("credentials");
    KvClient::connect_with_identity(
        node.store_endpoint(Store::SigningKeys),
        tls.ca,
        tls.certificate,
        tls.key,
    )
    .await
    .expect("TLS connection")
}

#[test]
fn a_node_refuses_every_service_that_it_does_not_list() {
    on_large_stack(async {
        let root = tempfile::tempdir().expect("Node root");
        let keys = tempfile::tempdir().expect("credentials");
        let foreign = tempfile::tempdir().expect("foreign credentials");
        let credentials = Credentials::issue(keys.path());
        let address = provision(root.path(), &credentials).await;
        configure_services(root.path(), &credentials, address, &["idp"]);
        let node = Node::start(root.path());
        let opens = async |connection: db::NodeConnection, store| {
            let Ok(client) = connection.sql(store).await else {
                return false;
            };
            client.schema(&[], None).await.is_ok()
        };
        assert!(opens(credentials.connection("idp", address), Store::Identity).await);
        assert!(!opens(credentials.connection("unlisted", address), Store::Identity).await);
        assert!(!opens(credentials.connection("management", address), Store::Policy).await);

        // The same name from another authority is another identity.
        Credentials::issue(foreign.path());
        let mut stolen = credentials.connection("idp", address);
        stolen.client_certificate = foreign.path().join("idp.pem");
        stolen.client_key = foreign.path().join("idp.key");
        assert!(!opens(stolen, Store::Identity).await);

        let plaintext = format!("http://localhost:{}/identity", address.port());
        let anonymous = match ofdb_sql::Client::connect(plaintext).await {
            Ok(client) => client.schema(&[], None).await.is_ok(),
            Err(_) => false,
        };
        assert!(!anonymous);
        node.stop();
    });
}

/// Tries to read the group revision that a Node offers to its peers.
async fn syncs_as_peer(secret: SecretKey, node: EndpointAddr) -> bool {
    let endpoint = Endpoint::builder(presets::Minimal)
        .secret_key(secret)
        .bind()
        .await
        .expect("probe");
    let received = timeout(Duration::from_secs(5), async {
        let connection = endpoint.connect(node, iroh_chain::DATA_ALPN).await.ok()?;
        let (mut send, mut recv) = connection.open_bi().await.ok()?;
        send.write_all(&[3]).await.ok()?;
        recv.read_exact(&mut [0; 36]).await.ok()
    })
    .await;
    endpoint.close().await;
    matches!(received, Ok(Some(())))
}

#[test]
fn peer_keys_and_service_certificates_are_separate_identities() {
    on_large_stack(async {
        let root = tempfile::tempdir().expect("Node root");
        let keys = tempfile::tempdir().expect("credentials");
        let credentials = Credentials::issue(keys.path());
        let peer = SecretKey::generate();
        let service = SecretKey::generate();
        // Both keys hold a certificate of the services' own authority.
        credentials.certify_endpoint("peer", &peer);
        credentials.certify_endpoint("idp", &service);
        let (iroh, address) =
            provision_with_peer(root.path(), &credentials, Some(&peer.public().to_string())).await;
        let node = Node::start(root.path());

        assert!(syncs_as_peer(peer, iroh.clone()).await);
        assert!(!syncs_as_peer(service, iroh).await);

        for (credential, accepted) in [("idp", true), ("peer", false)] {
            let connection = credentials.connection(credential, address);
            let read = async {
                let client = connection.sql(Store::Identity).await.ok()?;
                client.schema(&[], None).await.ok()
            }
            .await;
            assert_eq!(read.is_some(), accepted, "{credential}");
        }
        node.stop();
    });
}
