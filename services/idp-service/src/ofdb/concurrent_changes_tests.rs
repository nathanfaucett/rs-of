//! Two Nodes change the same accounts before they sync.

use std::sync::Arc;

use chrono::Utc;
use of_model::{
    id::Id,
    idp::{
        contract::{
            application_registration::ApplicationRegistration, client_profile::ClientProfile,
            client_registration::ClientRegistration, client_type::ClientType,
            entity_type::EntityType, grant_type::GrantType,
            token_endpoint_auth_method::TokenEndpointAuthMethod,
        },
        model::client::Client,
    },
};
use ofdb_sql::{Database, Value};

use super::{
    DbClientRepo, DbIssuerKeyRepo, DbKeyRepo, DbOAuth2AuthorizationCodeRepo,
    DbOAuth2RefreshTokenRepo, DbUserRepo, LocalIdentity, settle, up,
};
use crate::{
    oauth2::NodeSignerBinding,
    password_config::PasswordConfig,
    repo::{
        ClientRepo, EncryptedKeys, KeyRepo, KeyService, OAuth2AuthorizationCodeRepo,
        OAuth2RefreshToken, OAuth2RefreshTokenRepo, UserRepo,
    },
    util::{encrypt_password, verify_password},
};

struct Node {
    database: Database,
    users: DbUserRepo,
    clients: DbClientRepo<EncryptedKeys>,
    keys: DbKeyRepo,
    issuers: DbIssuerKeyRepo,
    codes: DbOAuth2AuthorizationCodeRepo,
    tokens: DbOAuth2RefreshTokenRepo,
}

impl Node {
    fn new() -> Self {
        let database = Database::in_memory();
        let client = || database.client();
        let service = KeyService::new(
            DbKeyRepo::new(client()),
            EncryptedKeys::in_memory([7; 32]),
            "test",
        );
        Self {
            database: database.clone(),
            users: DbUserRepo::new(client(), PasswordConfig::default()),
            clients: DbClientRepo::new(client(), Arc::new(service)),
            keys: DbKeyRepo::new(client()),
            issuers: DbIssuerKeyRepo::new(client()),
            codes: DbOAuth2AuthorizationCodeRepo::new(client()),
            tokens: DbOAuth2RefreshTokenRepo::new(client()),
        }
    }

    async fn receive(&self, other: &Self) {
        let history = other.database.export_history().await.expect("export");
        self.database.import_history(history).await.expect("import");
    }

    async fn password_works(&self, user: Id, password: &str) -> bool {
        let hash = self.users.find_user_password_hash(user).await;
        let hash = hash.expect("password").expect("password record");
        verify_password(password, &hash).expect("readable verifier")
    }

    async fn secret_works(&self, client: &str, secret: &str) -> bool {
        let client = self.clients.find_client_by_client_id(client).await;
        let client = client.expect("Client").expect("registered Client");
        verify_password(secret, &client.client_secret_hash).expect("readable verifier")
    }
}

/// Two Nodes with the same accounts.
async fn nodes() -> (Node, Node) {
    let (a, b) = (Node::new(), Node::new());
    up(&a.database.client()).await.expect("schema");
    b.receive(&a).await;
    (a, b)
}

/// Syncs in both directions, and expects the same state without conflicts on both Nodes.
async fn sync(a: &Node, b: &Node) {
    for _ in 0..2 {
        a.receive(b).await;
        b.receive(a).await;
        for node in [a, b] {
            node.database
                .settle_conflicts(settle)
                .await
                .expect("settle");
        }
    }
    let revision = a.database.history_revision().await;
    assert_eq!(b.database.history_revision().await, revision);
    a.users.list_users(0, 100).await.expect("readable Users");
    a.clients
        .list_clients(0, 100)
        .await
        .expect("readable Clients");
}

async fn user(node: &Node, name: &str) -> Id {
    let user = node.users.create_user_with_password(name, "password").await;
    user.expect("User").id
}

async fn confidential_client(node: &Node, client_id: &str) -> Client {
    let registration = ClientRegistration {
        application: ApplicationRegistration {
            name: None,
            uri: "https://app.test".into(),
            description: None,
        },
        client_id: Some(client_id.into()),
        client_secret: Some("secret".into()),
        client_id_issued_at: None,
        client_secret_expires_at: None,
        client_name: "App".into(),
        client_uri: None,
        logo_uri: None,
        contacts: vec![],
        terms_of_service_uri: None,
        policy_uri: None,
        client_type: ClientType::Confidential,
        profile: ClientProfile::Web,
        redirect_uris: vec!["https://app.test/a".into(), "https://app.test/b".into()],
        allowed_grant_types: vec![GrantType::ClientCredentials],
        response_types: vec![],
        allowed_scopes: vec!["openid".into(), "profile".into()],
        allowed_audiences: vec!["https://app.test".into()],
        token_endpoint_auth_method: TokenEndpointAuthMethod::ClientSecretBasic,
        software_statement: None,
        software_id: None,
        software_version: None,
    };
    node.clients
        .create_client(registration)
        .await
        .expect("Client")
}

fn token(value: &str, client_id: Id, user_id: Id) -> OAuth2RefreshToken {
    OAuth2RefreshToken {
        token: value.into(),
        client_id,
        user_id,
        scopes: vec!["openid".into()],
        resource: None,
        authorization_details: None,
        expires_at: 1_000,
        created_at: 100,
    }
}

#[tokio::test]
async fn a_used_or_revoked_refresh_token_stays_invalid() {
    let (a, b) = nodes().await;
    let (client, user) = (Id::now_v7(), Id::now_v7());
    for name in [
        "used twice",
        "used and revoked",
        "revoked twice",
        "other login",
    ] {
        let issued = a
            .tokens
            .issue_refresh_token(token(name, client, user), None);
        issued.await.expect("issue");
    }
    b.receive(&a).await;

    let next = |value| token(value, client, user);
    let issue = async |node: &Node, value, previous| {
        node.tokens
            .issue_refresh_token(next(value), Some(previous))
            .await
    };
    issue(&a, "a1", "used twice").await.expect("first use");
    let mut later = next("b1");
    later.created_at = 200;
    let second = b.tokens.issue_refresh_token(later, Some("used twice"));
    second
        .await
        .expect("a use that the other Node does not know");
    issue(&a, "a2", "used and revoked").await.expect("use");
    let revoke = async |node: &Node, value, at| {
        let revoked = node.tokens.revoke_refresh_token(value, client, at).await;
        revoked.expect("revoke");
    };
    revoke(&b, "used and revoked", 150).await;
    revoke(&a, "revoked twice", 150).await;
    revoke(&b, "revoked twice", 250).await;
    sync(&a, &b).await;

    for node in [&a, &b] {
        for (index, used) in ["used twice", "used and revoked", "revoked twice"]
            .into_iter()
            .enumerate()
        {
            let replay = issue(node, "replay", used).await;
            replay.expect_err(&format!("replay {index}"));
        }
    }
    issue(&b, "other next", "other login")
        .await
        .expect("other login");
}

#[tokio::test]
async fn an_old_copy_does_not_restore_a_used_record() {
    let (a, b) = nodes().await;
    let (client, user) = (Id::now_v7(), Id::now_v7());
    let issued = a
        .tokens
        .issue_refresh_token(token("old", client, user), None);
    issued.await.expect("issue");
    b.receive(&a).await;
    let rotation = a
        .tokens
        .issue_refresh_token(token("new", client, user), Some("old"));
    rotation.await.expect("use");
    sync(&a, &b).await;
    let replay = b
        .tokens
        .issue_refresh_token(token("replay", client, user), Some("old"));
    replay.await.expect_err("the old copy lost");
}

#[tokio::test]
async fn a_used_authorization_code_stays_used() {
    let (a, b) = nodes().await;
    let code = a.codes.create_authorization_code(
        "client".into(),
        Id::now_v7(),
        "https://app.test".into(),
        vec![],
        None,
        None,
        None,
        None,
        Utc::now(),
    );
    let code = code.await.expect("code");
    b.receive(&a).await;
    for (node, second) in [(&a, 1), (&b, 2)] {
        let now = chrono::DateTime::from_timestamp(second, 0).expect("time");
        let consumed = node.codes.consume_authorization_code(code.id, now).await;
        consumed.expect("a use that the other Node does not know");
    }
    sync(&a, &b).await;
    for node in [&a, &b] {
        let found = node.codes.find_authorization_code_by_code(&code.code).await;
        let found = found.expect("no conflict").expect("record");
        assert_eq!(found.consumed_at.map(|time| time.timestamp()), Some(1));
        let replay = node.codes.consume_authorization_code(code.id, Utc::now());
        replay.await.expect_err("a used code");
    }
}

#[tokio::test]
async fn a_deleted_or_blocked_user_does_not_come_back() {
    let (a, b) = nodes().await;
    let (deleted, blocked) = (user(&a, "deleted").await, user(&a, "blocked").await);
    b.receive(&a).await;

    a.users.delete_user_by_id(deleted).await.expect("delete");
    b.users
        .replace_user_password(deleted, "again")
        .await
        .expect("password");
    b.users
        .set_user_blocked(deleted, false, None)
        .await
        .expect("edit");
    let admin = Some(Id::now_v7());
    a.users
        .set_user_blocked(blocked, true, admin)
        .await
        .expect("block");
    let mut renamed = b
        .users
        .find_user_by_id(blocked)
        .await
        .expect("read")
        .expect("User");
    renamed.nickname = Some("new".into());
    b.users.update_user(renamed).await.expect("edit");
    sync(&a, &b).await;

    for node in [&a, &b] {
        let identity = LocalIdentity::new(node.database.client());
        assert!(!identity.is_active_user(deleted).await.expect("deleted"));
        assert!(!identity.is_active_user(blocked).await.expect("blocked"));
        let found = node.users.find_user_by_id(deleted).await.expect("read");
        assert!(found.is_none());
        let hash = node.users.find_user_password_hash(deleted).await;
        assert!(hash.expect("read").is_none());
    }

    a.users
        .set_user_blocked(blocked, false, None)
        .await
        .expect("unblock");
    b.users
        .set_user_blocked(blocked, false, None)
        .await
        .expect("unblock");
    b.users
        .set_user_blocked(blocked, true, admin)
        .await
        .expect("block again");
    sync(&a, &b).await;
    let found = a
        .users
        .find_user_by_id(blocked)
        .await
        .expect("read")
        .expect("User");
    assert!(found.blocked, "a block wins over an unblock");
}

#[tokio::test]
async fn two_passwords_set_at_the_same_time_are_both_refused() {
    let (a, b) = nodes().await;
    let user = user(&a, "user").await;
    b.receive(&a).await;
    a.users
        .replace_user_password(user, "from a")
        .await
        .expect("a");
    b.users
        .replace_user_password(user, "from b")
        .await
        .expect("b");
    sync(&a, &b).await;
    for password in ["password", "from a", "from b", ""] {
        assert!(!a.password_works(user, password).await, "{password}");
    }
    b.users
        .replace_user_password(user, "reset")
        .await
        .expect("reset");
    sync(&a, &b).await;
    assert!(a.password_works(user, "reset").await);
}

#[tokio::test]
async fn one_account_keeps_a_user_name_that_two_nodes_gave() {
    let (a, b) = nodes().await;
    let first = user(&a, "same").await;
    let second = user(&b, "same").await;
    sync(&a, &b).await;
    for node in [&a, &b] {
        let found = node.users.find_user_by_username_or_email("same").await;
        assert_eq!(found.expect("read").expect("User").id, second);
        assert!(
            node.users
                .find_user_by_id(first)
                .await
                .expect("read")
                .is_none()
        );
        let identity = LocalIdentity::new(node.database.client());
        assert!(!identity.is_active_user(first).await.expect("read"));
    }
}

#[tokio::test]
async fn an_email_address_that_two_users_have_does_not_sign_in() {
    let (a, b) = nodes().await;
    let (first, second) = (user(&a, "first").await, user(&b, "second").await);
    let address = "same@example.test";
    for (node, user) in [(&a, first), (&b, second)] {
        node.users
            .upsert_primary_user_email(user, address, true)
            .await
            .expect("email");
    }
    sync(&a, &b).await;
    for (node, user, name) in [(&a, first, "first"), (&b, second, "second")] {
        let by_email = node.users.find_user_by_username_or_email(address).await;
        assert!(by_email.expect("read").is_none(), "ambiguous address");
        let by_name = node.users.find_user_by_username_or_email(name).await;
        assert_eq!(by_name.expect("read").expect("User").id, user);
    }
    a.users
        .upsert_primary_user_email(first, address, false)
        .await
        .expect("unverified");
    let found = a.users.find_user_by_username_or_email(address).await;
    assert_eq!(
        found.expect("read").expect("User").id,
        second,
        "the verified owner"
    );
    a.users
        .upsert_primary_user_email(first, address, true)
        .await
        .expect("verified");
    a.users.delete_user_by_id(second).await.expect("delete");
    let found = a.users.find_user_by_username_or_email(address).await;
    assert_eq!(
        found.expect("read").expect("User").id,
        first,
        "the only owner"
    );
}

#[tokio::test]
async fn accounts_created_at_the_same_time_keep_their_key_records() {
    let (a, b) = nodes().await;
    let (first, second) = (user(&a, "first").await, user(&b, "second").await);
    for (node, user) in [(&a, first), (&b, second)] {
        let key = node
            .keys
            .create_key(None, EntityType::User, user, true, "root".into(), None);
        key.await.expect("root key");
    }
    sync(&a, &b).await;
    for user in [first, second] {
        let key = b
            .keys
            .find_by_entity_type_and_id(EntityType::User, user)
            .await;
        assert_eq!(
            key.expect("read").expect("root key").derivation_path,
            "m/0'"
        );
    }
}

#[tokio::test]
async fn a_client_gets_no_access_that_only_one_node_removed() {
    let (a, b) = nodes().await;
    let (kept, deleted) = ("kept", "deleted");
    let client = confidential_client(&a, kept).await;
    confidential_client(&a, deleted).await;
    b.receive(&a).await;

    let edit = |uris: [&str; 2], scopes: &[&str]| Client {
        redirect_uris: uris.map(|path| format!("https://app.test/{path}")).into(),
        allowed_scopes: scopes.iter().map(|&scope| scope.into()).collect(),
        ..client.clone()
    };
    let changed = a.clients.update_client(edit(["a", "c"], &["openid"]), None);
    changed.await.expect("edit on a");
    let changed = b
        .clients
        .update_client(edit(["d", "a"], &["profile", "email"]), None);
    changed.await.expect("edit on b");
    a.clients
        .delete_client_by_client_id(deleted)
        .await
        .expect("delete");
    let mut renamed = b
        .clients
        .find_client_by_client_id(deleted)
        .await
        .expect("read")
        .expect("Client");
    renamed.client_name = "Renamed".into();
    b.clients.update_client(renamed, None).await.expect("edit");
    sync(&a, &b).await;

    for node in [&a, &b] {
        let found = node.clients.find_client_by_client_id(kept).await;
        let found = found.expect("read").expect("Client");
        assert_eq!(found.redirect_uris, ["https://app.test/a"]);
        assert_eq!(found.allowed_scopes.len(), 0);
        assert!(node.secret_works(kept, "secret").await);
        let found = node.clients.find_client_by_client_id(deleted).await;
        assert!(found.expect("read").is_none());
    }
}

#[tokio::test]
async fn two_client_secrets_set_at_the_same_time_are_both_refused() {
    let (a, b) = nodes().await;
    let client = confidential_client(&a, "client").await;
    b.receive(&a).await;
    let hash = |secret| encrypt_password(&PasswordConfig::default(), secret).expect("hash");
    for (node, secret) in [(&a, "from a"), (&b, "from b")] {
        let changed = node
            .clients
            .update_client(client.clone(), Some(hash(secret)));
        changed.await.expect("new secret");
        assert!(node.secret_works("client", secret).await);
    }
    sync(&a, &b).await;
    for secret in ["secret", "from a", "from b", ""] {
        assert!(!a.secret_works("client", secret).await, "{secret}");
    }
    let client = b.clients.find_client_registration("client").await;
    let client = client.expect("read").expect("Client");
    let changed = b.clients.update_client(client, Some(hash("reset")));
    changed.await.expect("another new secret");
    sync(&a, &b).await;
    assert!(a.secret_works("client", "reset").await);
}

#[tokio::test]
async fn a_retired_issuer_key_does_not_sign_or_verify_again() {
    const ISSUER: &str = "https://idp.test";
    let (a, b) = nodes().await;
    let keys = KeyService::new(
        DbKeyRepo::new(a.database.client()),
        EncryptedKeys::in_memory([7; 32]),
        "test",
    );
    let public = |id| {
        let binding = NodeSignerBinding {
            member_id: id,
            key_id: id,
            endpoint_id: "node".into(),
        };
        keys.prepare_node_signer(&binding).expect("key")
    };
    let [first, second, third] = [(); 3].map(|()| public(Id::now_v7()));
    a.issuers
        .install_initial(ISSUER, &first)
        .await
        .expect("first key");
    b.receive(&a).await;

    a.issuers
        .rotate(ISSUER, &second, &first.kid)
        .await
        .expect("rotate on a");
    b.issuers
        .rotate(ISSUER, &third, &first.kid)
        .await
        .expect("rotate on b");
    sync(&a, &b).await;
    for node in [&a, &b] {
        let keys = node.issuers.keys(ISSUER, 0).await.expect("no conflict");
        assert_eq!(keys, [(third.clone(), true)], "one key signs and verifies");
    }

    let id = |key: &str| key.parse().expect("key ID");
    a.issuers
        .withdraw(ISSUER, id(&third.kid), 50)
        .await
        .expect("withdraw");
    b.issuers
        .finish_rotation(ISSUER, id(&first.kid))
        .await
        .expect("finish");
    sync(&a, &b).await;
    assert_eq!(b.issuers.keys(ISSUER, 60).await.expect("read").len(), 0);
    let active = b.database.client();
    let active = active
        .execute_sql("SELECT active_issuer FROM issuer_keys", None)
        .await
        .expect("read");
    assert_eq!(active[0].rows[0].values, [Value::Null]);
}
