//! Accounts, policy and encrypted issuer keys on the Nodes of a group.

use std::{
    fs,
    io::{self, BufRead, BufReader},
    net::TcpListener,
    path::Path,
    process::{Child, Stdio},
    sync::Arc,
    time::Duration,
};

use bip32::DerivationPath;
use data_node::{AccountStore, AccountStores, Node, NodeGroup};
use db::{DatabaseTransport, NodeConnection, Store};
use idp_service::{
    ofdb::up as identity_schema,
    repo::{EncryptedKeys, PrivateKeyRepo},
};
use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh_chain::DATA_ALPN;
use management_service::ofdb::up as policy_schema;
use ofdb_sql::{Database, SessionConfig, SyncRole, Value as SqlValue};
use serde_json::{Value, json};
use tokio::{task::spawn_blocking, time::timeout};

use crate::support::{
    Member, Resources, Services, StoppedMember, eventually, everything, on_large_stack, owner,
    rule, set_rule, stays, text,
};
use crate::{
    credentials::{Credentials, SERVICES, configure_services},
    node_command,
};

const SECRET: [u8; 32] = [0x5a; 32];
const STORES: [Store; 3] = [Store::Identity, Store::Policy, Store::SigningKeys];
/// The kind of a stream that carries accounts, then the identity store.
const IDENTITY_STREAM: [u8; 2] = [5, 1];

fn sql(accounts: &AccountStores, store: Store) -> Database {
    match accounts.get(store) {
        Some(AccountStore::Sql(database)) => database,
        _ => panic!("the Node has no {} store", store.name()),
    }
}

fn keys(accounts: &AccountStores) -> EncryptedKeys {
    let Some(AccountStore::Kv(database)) = accounts.get(Store::SigningKeys) else {
        panic!("the Node has no signing keys");
    };
    EncryptedKeys::open(database.client(), SECRET).expect("signing keys")
}

async fn add_account(accounts: &AccountStores, user: &str) {
    let statement =
        format!("INSERT INTO local_user_password_verifiers VALUES ('{user}', 'hash of {user}')");
    let identity = sql(accounts, Store::Identity).client();
    identity.execute_sql(&statement, None).await.expect("user");
}

async fn has_account(accounts: &AccountStores, user: &str) -> bool {
    let Some(AccountStore::Sql(identity)) = accounts.get(Store::Identity) else {
        return false;
    };
    let query =
        format!("SELECT user_id FROM local_user_password_verifiers WHERE user_id = '{user}'");
    let result = identity.client().execute_sql(&query, None).await;
    result.is_ok_and(|result| result[0].rows.len() == 1)
}

/// Starts the services on the first Node. Returns the readable text of the issuer key.
async fn set_up(node: &Node) -> String {
    let client = |store| sql(&node.accounts, store).client();
    identity_schema(&client(Store::Identity))
        .await
        .expect("IdP schema");
    policy_schema(&client(Store::Policy))
        .await
        .expect("Management schema");
    add_account(&node.accounts, "first").await;
    private_key(&node.accounts, "issuer")
}

fn private_key(accounts: &AccountStores, name: &str) -> String {
    let key = keys(accounts).ensure_master_key(name).expect("issuer key");
    key.to_xprv_string().to_string()
}

async fn same_accounts(left: &AccountStores, right: &AccountStores) -> bool {
    left.revision().await.expect("accounts") == right.revision().await.expect("accounts")
}

async fn current(services: &Services, member: &str) {
    eventually("the Node has other accounts", async || {
        services.has_current_accounts(member).await == json!(true)
    })
    .await;
}

/// The files of the account stores on a disk.
fn files(root: &Path) -> Vec<String> {
    STORES
        .map(|store| format!("services/{}.redb", store.name()))
        .into_iter()
        .filter(|file| root.join(file).exists())
        .collect()
}

fn disk_contains(directory: &Path, text: &[u8]) -> bool {
    fs::read_dir(directory).expect("directory").any(|entry| {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            return disk_contains(&path, text);
        }
        let bytes = fs::read(&path).expect("file");
        bytes.windows(text.len()).any(|window| window == text)
    })
}

#[test]
fn a_full_node_receives_the_accounts_and_the_operator_sees_a_missed_key_rotation() {
    on_large_stack(async || {
        let services = Services::start().await;
        let issuer = set_up(&services.node).await;
        let member = Member::join(&services, "Member", everything()).await;
        current(&services, &member.id).await;
        assert!(same_accounts(&services.node.accounts, &member.node.accounts).await);
        assert!(has_account(&member.node.accounts, "first").await);
        assert_eq!(private_key(&member.node.accounts, "issuer"), issuer);

        // Changes go in both directions.
        add_account(&member.node.accounts, "second").await;
        eventually("the change did not arrive", async || {
            has_account(&services.node.accounts, "second").await
        })
        .await;
        current(&services, &member.id).await;

        let member = member.stop_node().await;
        let rotated = private_key(&services.node.accounts, "rotated");
        eventually("the operator sees no missed rotation", async || {
            services.has_current_accounts(&member.id).await == json!(false)
        })
        .await;
        let member = member.start().await;
        current(&services, &member.id).await;
        assert_eq!(private_key(&member.node.accounts, "rotated"), rotated);

        let member = member.stop_node().await;
        for root in [services.root(), member.directory.path()] {
            assert!(disk_contains(root, b"hash of first"), "readable control");
            for private in [issuer.as_bytes(), rotated.as_bytes(), &SECRET] {
                assert!(!disk_contains(root, private), "a readable key or secret");
            }
        }
        services.stop().await;
    });
}

async fn set_password(accounts: &AccountStores, hash: &str) {
    let statement = format!(
        "UPDATE local_user_password_verifiers SET password_hash = '{hash}' WHERE user_id = 'first'"
    );
    let identity = sql(accounts, Store::Identity).client();
    identity
        .execute_sql(&statement, None)
        .await
        .expect("password");
}

async fn password(accounts: &AccountStores) -> Option<SqlValue> {
    let query = "SELECT password_hash FROM local_user_password_verifiers WHERE user_id = 'first'";
    let result = sql(accounts, Store::Identity)
        .client()
        .execute_sql(query, None)
        .await;
    Some(result.ok()?.first()?.rows.first()?.values.first()?.clone())
}

fn has_key(accounts: &AccountStores, name: &str) -> bool {
    let key = keys(accounts).load(name, &DerivationPath::default());
    key.expect("signing keys").is_some()
}

#[test]
fn nodes_settle_changes_that_both_made_while_they_were_apart() {
    on_large_stack(async || {
        let services = Services::start().await;
        set_up(&services.node).await;
        let member = Member::join(&services, "Member", everything()).await;
        current(&services, &member.id).await;

        let member = member.stop_node().await;
        let accounts = AccountStores::in_node(member.directory.path());
        accounts.open(true).expect("accounts");
        for (accounts, name) in [(&*services.node.accounts, "here"), (&accounts, "there")] {
            set_password(accounts, name).await;
            private_key(accounts, name);
            keys(accounts)
                .delete("issuer", &DerivationPath::default())
                .expect("retire the issuer key");
        }
        drop(accounts);
        eventually("the operator sees no difference", async || {
            services.has_current_accounts(&member.id).await == json!(false)
        })
        .await;

        let member = member.start().await;
        // The settlement follows the exchange.
        for accounts in [&services.node.accounts, &member.node.accounts] {
            eventually("two passwords are not settled to none", async || {
                password(accounts).await == Some(SqlValue::Text(String::new()))
            })
            .await;
        }
        current(&services, &member.id).await;
        for accounts in [&services.node.accounts, &member.node.accounts] {
            assert_eq!(
                ["here", "there", "issuer"].map(|name| has_key(accounts, name)),
                [true, true, false]
            );
        }
        member.stop().await;
        services.stop().await;
    });
}

/// Another program with the key of a member. It exchanges the group and then asks for accounts.
struct Impostor {
    group: Arc<NodeGroup>,
    connection: Connection,
    _directory: tempfile::TempDir,
}

impl Impostor {
    async fn connect(services: &Services, member: StoppedMember) -> Self {
        let StoppedMember {
            key,
            group,
            directory,
            ..
        } = member;
        drop(group);
        let group = NodeGroup::open(directory.path(), key).await.expect("group");
        let services = text(&services.list().await["devices"][0]["publicKey"]);
        let services = services.parse().expect("public key");
        let connection = group
            .server()
            .connect_direct_with_alpn(services, DATA_ALPN)
            .await
            .expect("connection");
        let (send, recv) = connection.open_bi().await.expect("stream");
        let exchange = group.initiate(&connection, send, recv);
        exchange.await.expect("group exchange");
        Self {
            group,
            connection,
            _directory: directory,
        }
    }

    async fn ask(&self) -> (SendStream, RecvStream) {
        let (mut send, recv) = self.connection.open_bi().await.expect("stream");
        send.write_all(&IDENTITY_STREAM).await.expect("request");
        (send, recv)
    }

    async fn receive_accounts(&self) -> io::Result<Database> {
        let database = Database::in_memory();
        let (send, recv) = self.ask().await;
        let mut wire = DatabaseTransport::new(send, recv);
        let config = SessionConfig::default();
        let exchange = database.history_session().exchange(
            &mut wire,
            &config,
            SyncRole::Initiator,
            || async { Ok(()) },
        );
        timeout(Duration::from_secs(30), Box::pin(exchange))
            .await?
            .map_err(io::Error::other)?;
        Ok(database)
    }
}

#[test]
fn a_limited_node_gets_no_account_data_even_if_it_asks() {
    on_large_stack(async || {
        let services = Services::start().await;
        set_up(&services.node).await;
        let kept = Resources::create(&services.node, owner()).await;
        kept.write(&services.node, "first").await;
        let narrow = rule(&[&kept.owner], &[]);
        let limited = Member::join(&services, "Limited", narrow).await;
        kept.arrives(&limited.node, "first").await;
        stays("no accounts", async || {
            files(limited.directory.path()).is_empty()
                && services.has_current_accounts(&limited.id).await == Value::Null
        })
        .await;
        let limited = limited.stop_node().await;
        assert!(!disk_contains(limited.directory.path(), b"hash of first"));

        let limited = Impostor::connect(&services, limited).await;
        stays("no byte and no account", async || {
            let (_send, mut recv) = limited.ask().await;
            let byte = timeout(Duration::from_secs(30), recv.read(&mut [0])).await;
            let byte = byte.expect("the full Node closes the stream");
            !matches!(byte, Ok(Some(_))) && limited.receive_accounts().await.is_err()
        })
        .await;

        // The same request from a full Node works, so the checks above see real refusals.
        let full = Member::join(&services, "Full", everything()).await;
        current(&services, &full.id).await;
        let full = Impostor::connect(&services, full.stop_node().await).await;
        eventually("no accounts for a full Node", async || {
            match full.receive_accounts().await {
                Ok(received) => !received.export_history().await.expect("rows").is_empty(),
                Err(_) => false,
            }
        })
        .await;
        for impostor in [limited, full] {
            impostor.group.server().close().await;
        }
        services.stop().await;
    });
}

#[test]
fn a_narrowed_node_frees_its_accounts_only_when_a_full_node_holds_them() {
    on_large_stack(async || {
        let services = Services::start().await;
        set_up(&services.node).await;
        let member = Member::join(&services, "Member", everything()).await;
        current(&services, &member.id).await;

        // A change that only this Node holds.
        let member = member.stop_node().await;
        let accounts = AccountStores::in_node(member.directory.path());
        accounts.open(true).expect("accounts");
        add_account(&accounts, "only here").await;
        drop(accounts);
        let narrow = rule(&[&owner()], &[]);
        set_rule(&services, &member.id, narrow.clone()).await;
        let member = member.start().await;
        let root = member.directory.path().to_owned();
        eventually("no warning", async || {
            services.holds_data_outside_rule(&member.id).await == json!(true)
        })
        .await;
        stays("accounts that only this Node holds", async || {
            files(&root).contains(&"services/identity.redb".to_owned())
                && services.holds_data_outside_rule(&member.id).await == json!(true)
        })
        .await;

        set_rule(&services, &member.id, everything()).await;
        eventually("the change did not arrive", async || {
            has_account(&services.node.accounts, "only here").await
        })
        .await;
        current(&services, &member.id).await;
        set_rule(&services, &member.id, narrow).await;
        eventually("the accounts stay", async || {
            files(&root).is_empty()
                && services.holds_data_outside_rule(&member.id).await == json!(false)
        })
        .await;
        assert!(!disk_contains(&root, b"hash of first"));
        for user in ["first", "only here"] {
            assert!(has_account(&services.node.accounts, user).await, "{user}");
        }

        // A wider rule brings the accounts back.
        set_rule(&services, &member.id, everything()).await;
        eventually("the accounts did not come back", async || {
            has_account(&member.node.accounts, "only here").await
        })
        .await;
        current(&services, &member.id).await;
        assert!(same_accounts(&services.node.accounts, &member.node.accounts).await);
        member.stop().await;
        services.stop().await;
    });
}

/// Runs `data-node run` and returns the process with its service address.
fn serve(root: &Path, credentials: &Credentials) -> (Child, NodeConnection) {
    let address = TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("free address");
    configure_services(root, credentials, address, &SERVICES);
    let child = start(root);
    (child, credentials.connection("idp", address))
}

fn start(root: &Path) -> Child {
    let mut child = node_command()
        .arg("run")
        .arg(root)
        .stdout(Stdio::piped())
        .spawn()
        .expect("start Node");
    let mut line = String::new();
    BufReader::new(child.stdout.take().expect("stdout"))
        .read_line(&mut line)
        .expect("ready");
    assert!(line.starts_with("Ready"), "{line}");
    child
}

#[test]
fn a_node_serves_accounts_only_after_it_received_them_and_stops_when_it_is_limited() {
    on_large_stack(async || {
        let services = Services::start().await;
        let member = Member::join(&services, "Member", everything()).await;
        let StoppedMember {
            id,
            key,
            group,
            directory,
        } = member.stop_node().await;
        drop(group);
        let root = directory.path();
        fs::write(root.join("device.key"), key.to_bytes()).expect("key");
        let certificates = tempfile::tempdir().expect("certificates");
        let credentials = Credentials::issue(certificates.path());
        let (mut node, connection) = serve(root, &credentials);

        // The IdP must not create other accounts here.
        let connected = connection.sql(Store::Identity).await;
        let refused = match connected {
            Ok(client) => identity_schema(&client).await.map_err(io::Error::other),
            Err(error) => Err(error),
        };
        let refused = refused.expect_err("no accounts yet").to_string();
        assert!(
            refused.contains("did not receive the accounts"),
            "{refused}"
        );
        set_up(&services.node).await;
        let query = "SELECT user_id FROM local_user_password_verifiers";
        eventually(
            "the Node does not serve the accounts",
            async || match connection.sql(Store::Identity).await {
                Ok(client) => client.execute_sql(query, None).await.is_ok(),
                Err(_) => false,
            },
        )
        .await;
        assert!(data_node::status(root).expect("status").contains("My Node"));

        set_rule(&services, &id, rule(&[&owner()], &[])).await;
        let status = spawn_blocking(move || node.wait()).await.expect("wait");
        assert!(!status.expect("Node").success(), "a limited Node serves");
        let mut node = start(root);
        eventually("the accounts stay", async || {
            files(root).is_empty() && services.holds_data_outside_rule(&id).await == json!(false)
        })
        .await;
        connection
            .sql(Store::Identity)
            .await
            .expect_err("a limited Node accepts no service");
        node.kill().expect("stop Node");
        node.wait().expect("stopped Node");
        services.stop().await;
    });
}
