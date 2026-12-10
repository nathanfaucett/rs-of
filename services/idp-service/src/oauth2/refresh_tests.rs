#![allow(
    clippy::renamed_function_params,
    reason = "trait impl parameter names differ from default"
)]
#![allow(clippy::too_many_lines, reason = "comprehensive integration test")]
#![allow(
    clippy::absolute_paths,
    reason = "test code uses fully qualified paths"
)]
#![allow(
    clippy::large_futures,
    reason = "comprehensive integration test with large futures"
)]
#![allow(
    clippy::assertions_on_result_states,
    reason = "explicit error check for clarity"
)]
#![allow(clippy::assert_is_empty, reason = "explicit empty check for clarity")]
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use crate::ofdb::up;
use base64::{Engine as Base64Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use bip32::DerivationPath;
use key::derived_key::DerivedKey;
use of_model::contract::{
    refresh_token::RefreshToken, standard_claims::StandardClaims, token_response::TokenResponse,
};
use of_model::id::Id;
use of_model::idp::contract::application_registration::ApplicationRegistration;
use of_model::idp::contract::client_profile::ClientProfile;
use of_model::idp::contract::client_registration::ClientRegistration;
use of_model::idp::contract::client_type::ClientType;
use of_model::idp::contract::entity_type::EntityType;
use of_model::idp::contract::error_code::ErrorCode;
use of_model::idp::contract::grant_type::GrantType;
use of_model::idp::contract::oauth2_client_auth::OAuth2ClientAuth;
use of_model::idp::contract::refresh_token_grant_request::RefreshTokenGrantRequest;
use of_model::idp::contract::response_type::ResponseType;
use of_model::idp::contract::revocation_request::RevocationRequest;
use of_model::idp::contract::token_endpoint_auth_method::TokenEndpointAuthMethod;
use of_model::idp::contract::token_request::TokenRequest;
use of_model::idp::model::client::Client;
use ofdb_sql::Query;
use ofdb_sql::QueryColumn;
use ofdb_sql::QueryFrom;
use ofdb_sql::QuerySelect;
use ofdb_sql::Statement;
use ofdb_sql::Value;

use crate::{
    oauth2::{
        config::OAuth2Config,
        jwt::{decode_jwt, encode_jwt},
        principal::UserPrincipal,
        service::OAuth2Service,
    },
    ofdb::{
        DbApplicationRepo, DbClientRepo, DbKeyRepo, DbOAuth2AuthorizationCodeRepo,
        DbOAuth2RefreshTokenRepo, DbOAuth2UserConsentRepo, DbUserRepo,
    },
    password_config::PasswordConfig,
    repo::{
        client_repo::ClientRepo,
        error::RepoResult,
        key_service::KeyService,
        oauth2_refresh_token_repo::{OAuth2RefreshToken, OAuth2RefreshTokenRepo},
        private_key_repo::PrivateKeyRepo,
        user_repo::UserRepo,
    },
};

#[path = "public_key_tests.rs"]
pub mod public_key_tests;

#[derive(Clone, Default)]
struct TestPrivateKeyRepo(Arc<Mutex<HashMap<(String, String), DerivedKey>>>);

impl PrivateKeyRepo for TestPrivateKeyRepo {
    fn load(&self, namespace: &str, path: &DerivationPath) -> RepoResult<Option<DerivedKey>> {
        Ok(self
            .0
            .lock()
            .expect("test key store lock")
            .get(&(namespace.into(), path.to_string()))
            .cloned())
    }
    fn store(&self, namespace: &str, key: &DerivedKey) -> RepoResult<()> {
        self.0.lock().expect("test key store lock").insert(
            (namespace.into(), key.derivation_path().to_string()),
            key.clone(),
        );
        Ok(())
    }
    fn delete(&self, namespace: &str, path: &DerivationPath) -> RepoResult<()> {
        self.0
            .lock()
            .expect("test key store lock")
            .remove(&(namespace.into(), path.to_string()));
        Ok(())
    }
}

type TestEngine = ofdb_sql::Database;
type TestService = OAuth2Service<
    DbApplicationRepo,
    DbClientRepo<TestPrivateKeyRepo>,
    DbOAuth2AuthorizationCodeRepo,
    DbOAuth2RefreshTokenRepo,
    DbUserRepo,
    DbOAuth2UserConsentRepo,
    DbKeyRepo,
    TestPrivateKeyRepo,
>;

async fn setup() -> (Arc<TestEngine>, TestService, Client, UserPrincipal) {
    let engine = Arc::new(ofdb_sql::Database::in_memory());
    up(&engine.client()).await.expect("initialize IdP schema");
    let keys = Arc::new(KeyService::new(
        DbKeyRepo::new(engine.client()),
        TestPrivateKeyRepo::default(),
        "refresh-test",
    ));
    let mut service = OAuth2Service::new(
        DbApplicationRepo::new(engine.client()),
        DbClientRepo::new(engine.client(), Arc::clone(&keys)),
        DbOAuth2AuthorizationCodeRepo::new(engine.client()),
        DbOAuth2RefreshTokenRepo::new(engine.client()),
        DbUserRepo::new(engine.client(), PasswordConfig::default()),
        DbOAuth2UserConsentRepo::new(engine.client()),
        keys,
        OAuth2Config::default(),
    );
    let binding = crate::oauth2::node_signer::NodeSignerBinding {
        member_id: Id::now_v7(),
        key_id: Id::now_v7(),
        endpoint_id: "node-endpoint".into(),
    };
    let public_jwk = service
        .key_service
        .prepare_node_signer(&binding)
        .expect("prepare independent local signer");

    crate::ofdb::DbIssuerKeyRepo::new(engine.client())
        .install_initial(&service.oauth_config.issuer, &public_jwk)
        .await
        .expect("install issuer key");
    service.oauth_config.local_signer = Some(binding);
    let client = service
        .client_repo
        .create_client(ClientRegistration {
            application: ApplicationRegistration {
                name: Some("Refresh test".into()),
                uri: "https://refresh.example".into(),
                description: None,
            },
            client_id: Some("01a22309-c40d-7063-af4b-122c916579d2".into()),
            client_secret: Some("test-secret".into()),
            client_id_issued_at: None,
            client_secret_expires_at: None,
            client_name: "Refresh client".into(),
            client_uri: None,
            logo_uri: None,
            contacts: vec![],
            terms_of_service_uri: None,
            policy_uri: None,
            client_type: ClientType::Confidential,
            profile: ClientProfile::Web,
            redirect_uris: vec!["https://refresh.example/callback".into()],
            allowed_grant_types: vec![
                GrantType::AuthorizationCode,
                GrantType::RefreshToken,
                GrantType::Password,
            ],
            response_types: vec![ResponseType::Code],
            allowed_scopes: vec!["openid".into(), "profile".into()],
            allowed_audiences: vec![],
            token_endpoint_auth_method: TokenEndpointAuthMethod::ClientSecretBasic,
            software_statement: None,
            software_id: None,
            software_version: None,
        })
        .await
        .expect("create refresh client");
    let user = service
        .user_repo
        .create_user_with_password("refresh-user", "test-password")
        .await
        .expect("create user");
    service
        .user_repo
        .upsert_primary_user_email(user.id, "refresh-user@example.test", true)
        .await
        .expect("add sign-in email");
    let key = service
        .key_service
        .create_initial_root_with_capture(
            EntityType::User,
            user.id,
            "refresh root".into(),
            |_, _| Ok(()),
        )
        .await
        .expect("create User metadata root");
    assert!(key.public_jwk.is_none());
    assert_eq!(
        service
            .key_service
            .private_key_repo()
            .0
            .lock()
            .expect("private store")
            .len(),
        1,
        "only the independent Node signer has private material"
    );
    (engine, service, client, UserPrincipal { user, key })
}

#[tokio::test]
async fn created_user_can_sign_in_without_private_user_keys() {
    use of_model::idp::contract::password_grant_request::PasswordGrantRequest;
    use of_model::oauth_user::CreateUserRequest;

    let (_, service, client, _) = setup().await;
    let email = "created-user@example.test";
    let password = "created-user-password";
    service
        .create_user(CreateUserRequest::new(
            "Created User".into(),
            email.into(),
            password.into(),
        ))
        .await
        .expect("create User with a sign-in root");
    service
        .token(
            TokenRequest::Password(PasswordGrantRequest {
                client_id: client.client_id.clone(),
                username: email.into(),
                password: password.into(),
                scope: Some("openid".into()),
                resource: None,
            }),
            Some(auth(&client)),
        )
        .await
        .expect("created User can sign in");
    assert_eq!(
        service
            .key_service
            .private_key_repo()
            .0
            .lock()
            .expect("private store")
            .len(),
        1,
        "only the Node signer needs private material"
    );
}

#[tokio::test]
async fn password_reset_replaces_the_sign_in_password() {
    use of_model::idp::contract::password_grant_request::PasswordGrantRequest;

    let (_, service, client, principal) = setup().await;
    let sign_in = |password: &str| {
        service.token(
            TokenRequest::Password(PasswordGrantRequest {
                client_id: client.client_id.clone(),
                username: "refresh-user@example.test".into(),
                password: password.into(),
                scope: Some("openid".into()),
                resource: None,
            }),
            Some(auth(&client)),
        )
    };
    sign_in("test-password").await.expect("initial sign-in");
    for blank in ["", " "] {
        service
            .reset_user_password(principal.user.id, blank)
            .await
            .expect_err("blank password is rejected");
    }
    sign_in("test-password").await.expect("unchanged password");
    service
        .reset_user_password(principal.user.id, "new-password")
        .await
        .expect("reset password");
    assert_eq!(
        sign_in("test-password")
            .await
            .expect_err("old password")
            .error,
        ErrorCode::InvalidGrant
    );
    sign_in("new-password").await.expect("sign in after reset");
}

#[tokio::test]
async fn initial_user_provisioning_is_stable_and_conflict_safe() {
    let (engine, authority, _, _) = setup().await;
    let user_id = Id::now_v7();
    let created = authority
        .ensure_initial_user(user_id, "administrator", "strong-password")
        .await
        .expect("provision initial user");
    let retried = authority
        .ensure_initial_user(user_id, "administrator", "strong-password")
        .await
        .expect("retry initial user");
    assert_eq!(created, retried);
    assert_eq!(created.id, user_id);

    authority
        .ensure_initial_user(user_id, "other-name", "strong-password")
        .await
        .unwrap_err();
    authority
        .ensure_initial_user(user_id, "administrator", "different-password")
        .await
        .unwrap_err();

    let replica = reopened_service(&engine, &authority);
    replica
        .ensure_initial_user(Id::now_v7(), "local-user", "password")
        .await
        .expect("local provisioning needs no peer");
}

fn infrastructure_client_registration() -> ClientRegistration {
    ClientRegistration {
        application: ApplicationRegistration {
            name: Some("Storage service".into()),
            uri: "https://storage.example/".into(),
            description: Some("Storage API service identity".into()),
        },
        client_id: Some("01a22309-c40d-7a69-be00-aafa0eda997c".into()),
        client_secret: Some("stable-secret".into()),
        client_id_issued_at: None,
        client_secret_expires_at: None,
        client_name: "Storage service".into(),
        client_uri: None,
        logo_uri: None,
        contacts: vec![],
        terms_of_service_uri: None,
        policy_uri: None,
        client_type: ClientType::Confidential,
        profile: ClientProfile::Web,
        redirect_uris: vec![],
        allowed_grant_types: vec![GrantType::ClientCredentials],
        response_types: vec![],
        allowed_scopes: vec![],
        allowed_audiences: vec![],
        token_endpoint_auth_method: TokenEndpointAuthMethod::ClientSecretBasic,
        software_statement: None,
        software_id: None,
        software_version: None,
    }
}

#[tokio::test]
async fn infrastructure_client_provisioning_is_retry_safe_on_each_node() {
    let (engine, authority, _, _) = setup().await;
    let created = authority
        .ensure_infrastructure_client(infrastructure_client_registration())
        .await
        .expect("provision service client");
    let retried = authority
        .ensure_infrastructure_client(infrastructure_client_registration())
        .await
        .expect("retry service client");
    assert_eq!(created.client_id, retried.client_id);
    assert_eq!(created.client_secret, retried.client_secret);

    let mut conflict = infrastructure_client_registration();
    conflict.client_secret = Some("different-secret".into());
    assert!(
        authority
            .ensure_infrastructure_client(conflict)
            .await
            .is_err()
    );

    let replica = reopened_service(&engine, &authority);
    replica
        .ensure_infrastructure_client(infrastructure_client_registration())
        .await
        .expect("local retry");
}

#[tokio::test]
async fn public_registration_does_not_require_a_secret_store() {
    let (engine, service, _, _) = setup().await;
    engine
        .client()
        .translate_and_execute(
            "DROP TABLE local_client_secret_verifiers",
            &ofdb_sql::SqlTranslator,
        )
        .await
        .expect("make the local secret store unavailable");
    let registered = service
        .register_public_client(public_registration(), true)
        .await
        .expect("register a public Client without a verifier");
    assert!(registered.client_secret.is_none());
    service
        .get_client(registered.client_id.as_deref().expect("Client ID"))
        .await
        .expect("read a public Client without a verifier");
}

#[tokio::test]
async fn client_authentication_rejects_rotated_and_stale_secrets() {
    let (engine, service, client, principal) = setup().await;
    let issued = issue(&service, &client, &principal).await;
    let refresh = issued.refresh_token.expect("refresh grant");
    let replacement = service
        .rotate_client_secret(&client.client_id)
        .await
        .expect("rotate secret");
    let request = || grant(&refresh.0, None);
    assert_eq!(
        service
            .token(request(), Some(auth(&client)))
            .await
            .expect_err("old secret after rotation")
            .error,
        ErrorCode::InvalidClient
    );
    let mut current = auth(&client);
    current.client_secret = Some(replacement);
    let refreshed = service
        .token(request(), Some(current.clone()))
        .await
        .expect("authenticate with replacement");

    engine
        .client()
        .execute_sql(
            "UPDATE clients SET secret_revision = $1 WHERE id = $2",
            Some(&ofdb_sql::QueryParams::Positional(vec![
                Value::Uuid(Id::now_v7()),
                Value::Uuid(client.id),
            ])),
        )
        .await
        .expect("simulate learning a peer's newer registration revision");
    let refresh = refreshed.refresh_token.expect("replacement grant");
    assert_eq!(
        service
            .token(grant(&refresh.0, None), Some(current))
            .await
            .expect_err("local verifier does not match the learned revision")
            .error,
        ErrorCode::InvalidClient
    );
}

fn public_registration() -> ClientRegistration {
    ClientRegistration {
        application: ApplicationRegistration {
            name: Some("Aicacia Password Manager".into()),
            uri: "password-manager.aicacia.com".into(),
            description: None,
        },
        client_id: None,
        client_secret: None,
        client_name: "Password Manager".into(),
        client_uri: Some("https://password-manager.aicacia.com/home".into()),
        client_type: ClientType::Public,
        allowed_grant_types: vec![GrantType::AuthorizationCode, GrantType::RefreshToken],
        response_types: vec![ResponseType::Code],
        redirect_uris: vec!["https://password-manager.aicacia.com/callback".into()],
        allowed_scopes: vec!["openid".into()],
        token_endpoint_auth_method: TokenEndpointAuthMethod::None,
        ..infrastructure_client_registration()
    }
}

#[tokio::test]
async fn client_registration_rejects_non_uuid_v7_ids() {
    let (_, service, _, _) = setup().await;
    for client_id in ["local-login", "dfc5d9d7-d0ee-489f-b13c-63f375b55ea8"] {
        let mut request = infrastructure_client_registration();
        request.client_id = Some(client_id.into());
        let error = service
            .register_infrastructure_client(request)
            .await
            .expect_err("semantic and non-v7 Client IDs are invalid");
        assert_eq!(error.error, ErrorCode::InvalidRequest);
    }
}

#[tokio::test]
async fn public_onboarding_generates_ids_and_preserves_canonical_application() {
    let (_, service, _, _) = setup().await;
    let request = public_registration();
    let created = service
        .register_public_client(request.clone(), true)
        .await
        .expect("authorized onboarding");
    let id = created.client_id.as_deref().expect("server-issued ID");
    let parsed: Id = id.parse().expect("canonical Client UUID");
    assert_eq!(parsed.get_version_num(), 7);
    assert_eq!(parsed.to_string(), id);
    assert!(created.client_secret.is_none());
    assert_eq!(created.application, request.application);
    assert_eq!(
        service
            .get_client(id)
            .await
            .expect("administrative registration")
            .application,
        request.application
    );
    let metadata = service
        .get_client_consent_metadata(id)
        .await
        .expect("consent metadata");
    assert_eq!(metadata.application, request.application);
    assert_eq!(metadata.client_uri, request.client_uri);
    let second = service
        .register_public_client(request, false)
        .await
        .expect("reuse existing Application without creation authority");
    assert_ne!(second.client_id, created.client_id);
    assert_eq!(
        service
            .application_id_for_client(id)
            .await
            .expect("first Application"),
        service
            .application_id_for_client(second.client_id.as_deref().expect("second ID"))
            .await
            .expect("second Application")
    );
    assert_eq!(
        service
            .get_client_consent_metadata("01a22309-c40d-7063-af4b-122c916579d2")
            .await
            .expect_err("confidential metadata withheld")
            .error,
        ErrorCode::NotFound
    );
}

#[tokio::test]
async fn application_client_list_filters_hydrates_canonical_application_and_omits_secrets() {
    let (_, service, existing, _) = setup().await;
    let mut same_application = public_registration();
    same_application.application = ApplicationRegistration {
        name: Some("Stale Application metadata".into()),
        uri: "https://refresh.example".into(),
        description: Some("Stale description".into()),
    };
    let same_application = service
        .register_public_client(same_application, false)
        .await
        .expect("second Client in the existing Application");
    let mut other_application = public_registration();
    other_application.application.uri = "https://other-application.example".into();
    service
        .register_public_client(other_application, true)
        .await
        .expect("Client in another Application");

    let clients = service
        .list_application_clients(existing.application_id, 0, 100)
        .await
        .expect("filtered Client registrations");
    assert_eq!(clients.len(), 2);
    let same_id = same_application.client_id.expect("second Client ID");
    for client in &clients {
        assert_eq!(client.application.name.as_deref(), Some("Refresh test"));
        assert_eq!(client.application.uri, "https://refresh.example");
        assert_eq!(client.application.description, None);
        assert_eq!(client.client_secret, None);
    }
    assert!(
        clients
            .iter()
            .any(|client| client.client_id.as_deref() == Some(existing.client_id.as_str()))
    );
    assert!(
        clients
            .iter()
            .any(|client| client.client_id.as_deref() == Some(same_id.as_str()))
    );
    let json = serde_json::to_value(&clients).expect("Client list JSON");
    assert!(
        json.as_array()
            .expect("Client list array")
            .iter()
            .all(|client| client.get("client_secret").is_none())
    );

    let page = service
        .list_application_clients(existing.application_id, 1, 1)
        .await
        .expect("second filtered page");
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].client_id, clients[1].client_id);
    assert!(
        service
            .list_application_clients(existing.application_id, 2, 1)
            .await
            .expect("filtered page end")
            .is_empty()
    );
}

#[tokio::test]
async fn rejected_public_onboarding_leaves_no_application_or_client() {
    let (_, service, _, _) = setup().await;
    let before_apps = service
        .list_applications(0, 100)
        .await
        .expect("Applications before");
    let before_clients = service.list_clients(0, 100).await.expect("Clients before");
    assert!(
        service
            .register_public_client(public_registration(), false)
            .await
            .is_err()
    );
    let mut invalid = Vec::new();
    let mut chosen = public_registration();
    chosen.client_id = Some("password-manager-web".into());
    invalid.push(chosen);
    let mut secret = public_registration();
    secret.client_secret = Some("caller-secret".into());
    invalid.push(secret);
    let mut confidential = public_registration();
    confidential.client_type = ClientType::Confidential;
    invalid.push(confidential);
    let mut auth = public_registration();
    auth.token_endpoint_auth_method = TokenEndpointAuthMethod::ClientSecretBasic;
    invalid.push(auth);
    let mut grants = public_registration();
    grants
        .allowed_grant_types
        .push(GrantType::ClientCredentials);
    invalid.push(grants);
    let mut missing_uri = public_registration();
    missing_uri.application.uri.clear();
    invalid.push(missing_uri);
    for request in invalid {
        assert!(service.register_public_client(request, true).await.is_err());
    }
    assert_eq!(
        service
            .list_applications(0, 100)
            .await
            .expect("Applications unchanged"),
        before_apps
    );
    assert_eq!(
        service
            .list_clients(0, 100)
            .await
            .expect("Clients unchanged"),
        before_clients
    );
}

fn auth(client: &Client) -> OAuth2ClientAuth {
    OAuth2ClientAuth {
        client_id: client.client_id.clone(),
        client_secret: Some("test-secret".into()),
        method: TokenEndpointAuthMethod::ClientSecretBasic,
    }
}
fn grant(token: &str, scope: Option<&str>) -> TokenRequest {
    TokenRequest::RefreshToken(RefreshTokenGrantRequest {
        refresh_token: RefreshToken(token.into()),
        scope: scope.map(str::to_owned),
    })
}
async fn issue(service: &TestService, client: &Client, principal: &UserPrincipal) -> TokenResponse {
    service
        .issue_tokens_for_client(
            client,
            principal,
            &["openid".into(), "profile".into()],
            Some("https://storage.example"),
            None,
            None,
        )
        .await
        .expect("issue persisted tokens")
}
#[tokio::test]
async fn blocked_user_or_disabled_client_cannot_issue_or_refresh_but_access_survives() {
    use of_model::idp::contract::password_grant_request::PasswordGrantRequest;

    for block_user in [true, false] {
        let (_, service, mut client, principal) = setup().await;
        client.allowed_grant_types.push(GrantType::Password);
        let client = service
            .client_repo
            .update_client(client, None)
            .await
            .expect("enable password grant");
        let password = || {
            TokenRequest::Password(PasswordGrantRequest {
                client_id: client.client_id.clone(),
                username: "refresh-user".into(),
                password: "test-password".into(),
                scope: Some("openid".into()),
                resource: None,
            })
        };
        let issued = service
            .token(password(), Some(auth(&client)))
            .await
            .expect("initial issuance");
        let refresh = issued.refresh_token.expect("initial refresh grant");
        if block_user {
            service
                .user_repo
                .set_user_blocked(principal.user.id, true, None)
                .await
                .expect("block User");
        } else {
            service
                .delete_client(&client.client_id)
                .await
                .expect("disable Client");
        }
        assert!(
            service
                .token(password(), Some(auth(&client)))
                .await
                .is_err()
        );
        assert!(
            service
                .token(grant(&refresh.0, None), Some(auth(&client)))
                .await
                .is_err()
        );
        assert!(
            service
                .validate_access_token(&issued.access_token.0, &client.client_id)
                .await
                .is_ok()
        );
    }
}

async fn states(engine: &TestEngine) -> Vec<ofdb_sql::Row> {
    engine
        .client()
        .execute(vec![Statement::Query(Query::Select(QuerySelect {
            from: QueryFrom {
                table: "oauth2_refresh_tokens".into(),
                joins: vec![],
            },
            projection: ["token_hash", "consumed_at", "revoked_at"]
                .into_iter()
                .map(|name| QueryColumn::new("oauth2_refresh_tokens".into(), name.into()))
                .collect(),
            distinct: false,
            predicate: None,
            aggregates: vec![],
            text_concats: vec![],
            group_by: vec![],
            order_by: vec![],
            limit: None,
            offset: None,
            having: None,
        }))])
        .await
        .expect("read refresh state")
        .remove(0)
        .rows
}

fn reopened_service(engine: &Arc<TestEngine>, authority: &TestService) -> TestService {
    OAuth2Service::new(
        DbApplicationRepo::new(engine.client()),
        DbClientRepo::new(engine.client(), Arc::clone(&authority.key_service)),
        DbOAuth2AuthorizationCodeRepo::new(engine.client()),
        DbOAuth2RefreshTokenRepo::new(engine.client()),
        DbUserRepo::new(engine.client(), PasswordConfig::default()),
        DbOAuth2UserConsentRepo::new(engine.client()),
        Arc::clone(&authority.key_service),
        authority.oauth_config.clone(),
    )
}

#[tokio::test]
async fn reopened_local_node_can_issue_and_rotate_user_grants_offline() {
    let (engine, first, client, principal) = setup().await;
    let tokens = issue(&first, &client, &principal).await;
    let reopened = reopened_service(&engine, &first);
    let replacement = reopened
        .token(
            grant(&tokens.refresh_token.expect("refresh grant").0, None),
            Some(auth(&client)),
        )
        .await
        .expect("local state survives service reopen without peer contact");
    assert!(replacement.refresh_token.is_some());
    assert!(
        reopened
            .find_public_jwk(
                first
                    .oauth_config
                    .local_signer
                    .as_ref()
                    .expect("node binding")
                    .key_id
            )
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn refresh_issuance_rotation_reuse_and_revocation() {
    let (engine, service, client, principal) = setup().await;
    let first = issue(&service, &client, &principal)
        .await
        .refresh_token
        .expect("refresh token")
        .0;
    let second = issue(&service, &client, &principal)
        .await
        .refresh_token
        .expect("second refresh token")
        .0;
    assert_ne!(first, second, "each issuance has a unique token ID");
    let rows = states(&engine).await;
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .all(|row| row.values[0] != Value::Text(first.clone()) && row.values[1] == Value::Null)
    );
    let mut wrong = auth(&client);
    wrong.client_id = "wrong-client".into();
    assert_eq!(
        service
            .token(grant(&first, None), Some(wrong))
            .await
            .expect_err("wrong client")
            .error,
        ErrorCode::InvalidClient
    );
    let mut wrong_secret = auth(&client);
    wrong_secret.client_secret = Some("wrong-secret".into());
    assert_eq!(
        service
            .token(grant(&first, None), Some(wrong_secret))
            .await
            .expect_err("wrong secret")
            .error,
        ErrorCode::InvalidClient
    );
    assert_eq!(
        service
            .token(grant(&first, None), None)
            .await
            .expect_err("missing auth")
            .error,
        ErrorCode::InvalidClient
    );
    assert_eq!(
        service
            .token(grant(&first, Some("other")), Some(auth(&client)))
            .await
            .expect_err("scope expansion")
            .error,
        ErrorCode::InvalidScope
    );
    assert!(
        states(&engine)
            .await
            .iter()
            .all(|row| row.values[1] == Value::Null)
    );
    let rotated = service
        .token(grant(&first, Some("openid")), Some(auth(&client)))
        .await
        .expect("rotate persisted token");
    let replacement = rotated.refresh_token.expect("replacement token").0;
    assert_ne!(first, replacement);
    let (_, claims) = decode_jwt::<StandardClaims>(&replacement).expect("decode replacement");
    assert_eq!(claims.scope, vec!["openid"]);
    assert_eq!(claims.resource.as_deref(), Some("https://storage.example"));
    assert_eq!(states(&engine).await.len(), 3);
    assert_eq!(
        service
            .token(grant(&first, None), Some(auth(&client)))
            .await
            .expect_err("reuse")
            .error,
        ErrorCode::InvalidGrant
    );
    let request = RevocationRequest {
        token: replacement.clone(),
        token_type_hint: Some("refresh_token".into()),
    };
    assert_eq!(
        service
            .revoke(request.clone(), None)
            .await
            .expect_err("revoke requires client auth")
            .error,
        ErrorCode::InvalidClient
    );
    service
        .revoke(request.clone(), Some(auth(&client)))
        .await
        .expect("revoke replacement");
    service
        .revoke(request, Some(auth(&client)))
        .await
        .expect("idempotent revocation");
    assert_eq!(
        service
            .token(grant(&replacement, None), Some(auth(&client)))
            .await
            .expect_err("revoked")
            .error,
        ErrorCode::InvalidGrant
    );
    service
        .token(grant(&second, None), Some(auth(&client)))
        .await
        .expect("separate token remains valid");
}

#[tokio::test]
async fn refresh_redemption_has_one_winner() {
    let (engine, service, client, principal) = setup().await;
    let token = issue(&service, &client, &principal)
        .await
        .refresh_token
        .expect("refresh token")
        .0;
    let (first, second) = tokio::join!(
        service.token(grant(&token, None), Some(auth(&client))),
        service.token(grant(&token, None), Some(auth(&client))),
    );
    assert_ne!(first.is_ok(), second.is_ok());
    let winner = first.or(second).expect("one redemption winner");
    assert_eq!(states(&engine).await.len(), 2);
    service
        .token(
            grant(
                &winner.refresh_token.expect("persisted replacement").0,
                None,
            ),
            Some(auth(&client)),
        )
        .await
        .expect("replacement is redeemable");
}

#[tokio::test]
async fn refresh_verification_precedes_consumption() {
    let (engine, service, client, principal) = setup().await;
    let original = issue(&service, &client, &principal)
        .await
        .refresh_token
        .expect("refresh token")
        .0;
    let (header, claims) = decode_jwt::<StandardClaims>(&original).expect("decode token");
    let signing_key = service.local_signing_jwk().await.expect("load signing key");
    let mut invalid_claims = Vec::new();
    let mut expired = claims.clone();
    expired.exp = expired.iat;
    invalid_claims.push(expired);
    let mut issuer = claims.clone();
    issuer.iss = "https://wrong.example".into();
    invalid_claims.push(issuer);
    let mut audience = claims.clone();
    audience.aud = "wrong-client".into();
    invalid_claims.push(audience);
    let mut subject = claims.clone();
    subject.sub = Id::now_v7().to_string();
    invalid_claims.push(subject);
    let mut future = claims.clone();
    future.nbf += 3600;
    invalid_claims.push(future);
    let mut issued_at = claims.clone();
    issued_at.iat += 3600;
    invalid_claims.push(issued_at);
    let mut use_claim = claims.clone();
    use_claim.r#use = of_model::contract::token_use::TokenUse::Access;
    invalid_claims.push(use_claim);
    let mut principal_type = claims.clone();
    principal_type.principal_type = of_model::contract::principal_type::PrincipalType::Client;
    invalid_claims.push(principal_type);
    let mut tokens: Vec<String> = invalid_claims
        .iter()
        .map(|claims| {
            encode_jwt(
                &signing_key,
                &crate::oauth2::token::PrincipalBoundClaims {
                    standard_claims: claims.clone(),
                    principal_key_id: principal.key.id,
                },
            )
            .expect("sign invalid claims")
        })
        .collect();
    let mut parts: Vec<String> = original.split('.').map(str::to_owned).collect();
    let mut signature = URL_SAFE_NO_PAD.decode(&parts[2]).expect("decode signature");
    signature[0] ^= 1;
    parts[2] = URL_SAFE_NO_PAD.encode(signature);
    tokens.push(parts.join("."));
    let forged_header = serde_json::json!({ "alg": "ES256K", "typ": "JWT", "kid": header.kid });
    tokens.push(format!(
        "{}.{}.{}",
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(&forged_header).expect("header")),
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims).expect("claims")),
        URL_SAFE_NO_PAD.encode([0u8; 64])
    ));
    for token in &tokens {
        service
            .refresh_token_repo
            .issue_refresh_token(
                OAuth2RefreshToken {
                    token: token.clone(),
                    client_id: client.id,
                    user_id: principal.user.id,
                    scopes: claims.scope.clone(),
                    resource: claims.resource.clone(),
                    authorization_details: None,
                    expires_at: claims.exp,
                    created_at: claims.iat,
                },
                None,
            )
            .await
            .expect("persist invalid token to prove validation precedes consumption");
        assert!(
            service
                .token(grant(token, None), Some(auth(&client)))
                .await
                .is_err()
        );
    }
    assert_eq!(states(&engine).await.len(), tokens.len() + 1);
    assert!(
        states(&engine)
            .await
            .iter()
            .all(|row| row.values[1] == Value::Null)
    );
    let unpersisted = encode_jwt(
        &signing_key,
        &super::super::token::RefreshClaims {
            standard_claims: claims,
            principal_key_id: principal.key.id,
            jti: Id::now_v7().to_string(),
        },
    )
    .expect("sign unpersisted token");
    assert_eq!(
        service
            .token(grant(&unpersisted, None), Some(auth(&client)))
            .await
            .expect_err("unpersisted token")
            .error,
        ErrorCode::InvalidGrant
    );
    service
        .token(grant(&original, None), Some(auth(&client)))
        .await
        .expect("invalid requests did not consume original");
}

#[tokio::test]
async fn user_token_signer_is_not_the_user_principal() {
    let (_, service, client, principal) = setup().await;
    let tokens = issue(&service, &client, &principal).await;
    let (header, claims) =
        decode_jwt::<StandardClaims>(&tokens.access_token.0).expect("decode token");
    assert_eq!(claims.sub, principal.user.id.to_string());
    assert_ne!(header.kid, principal.key.id.to_string());
}

#[tokio::test]
async fn missing_local_signer_does_not_consume_authorization_code() {
    use crate::repo::OAuth2AuthorizationCodeRepo;
    use of_model::idp::contract::authorization_code_grant_request::AuthorizationCodeGrantRequest;
    let (_, mut service, client, principal) = setup().await;
    let code = service
        .authorization_code_repo
        .create_authorization_code(
            client.client_id.clone(),
            principal.key.id,
            client.redirect_uris[0].clone(),
            vec!["openid".into()],
            None,
            None,
            None,
            None,
            chrono::Utc::now() + chrono::Duration::minutes(1),
        )
        .await
        .expect("create local code");
    service.oauth_config.local_signer = None;
    let request = TokenRequest::AuthorizationCode(AuthorizationCodeGrantRequest {
        code: code.code.clone(),
        client_id: Some(client.client_id.clone()),
        redirect_uri: Some(client.redirect_uris[0].clone()),
        code_verifier: "fixture-verifier".into(),
    });
    let error = service
        .token(request, Some(auth(&client)))
        .await
        .expect_err("missing local signer denies");
    assert_eq!(
        error.error_description.as_deref(),
        Some("local node signer is not configured")
    );
    assert!(
        service
            .authorization_code_repo
            .find_authorization_code_by_code(&code.code)
            .await
            .expect("read code after denial")
            .expect("code remains")
            .consumed_at
            .is_none()
    );
}

#[tokio::test]
async fn persisted_node_binding_reopens_for_real_offline_issuance_and_rotation() {
    let (source, service, client, principal) = setup().await;
    let tokens = issue(&service, &client, &principal).await;
    let token = tokens.access_token.0;
    let refresh = tokens.refresh_token.expect("initial refresh grant").0;
    let private_store = service.key_service.private_key_repo().clone();
    let root = std::env::temp_dir().join(format!("local-node-{}", Id::now_v7()));
    std::fs::create_dir_all(&root).expect("create persisted Node fixture");
    let path = root.join("idp.redb");
    let config_path = root.join("oauth.json");
    std::fs::write(
        &config_path,
        serde_json::to_vec(&service.oauth_config).expect("serialize binding config"),
    )
    .expect("persist local signer binding");
    let expected_signer = service
        .oauth_config
        .local_signer
        .as_ref()
        .expect("prepared binding")
        .key_id;
    {
        let engine = Arc::new(ofdb_sql::Database::open(&path).expect("persist Node identity"));
        let state = source
            .export_history()
            .await
            .expect("export local fixture state");
        engine
            .import_history(state)
            .await
            .expect("restore local fixture state");
    };
    drop(service);
    drop(source);
    let mut replacement = None;
    for reopen in 0..2 {
        let engine = Arc::new(ofdb_sql::Database::open(&path).expect("reopen offline Node"));
        let config: OAuth2Config =
            serde_json::from_slice(&std::fs::read(&config_path).expect("read binding config"))
                .expect("restore persisted Node binding");
        let binding = config
            .local_signer
            .as_ref()
            .expect("binding survives reopen");
        assert_eq!(binding.key_id, expected_signer);
        let keys = Arc::new(KeyService::new(
            DbKeyRepo::new(engine.client()),
            private_store.clone(),
            "refresh-test",
        ));
        let signing = keys
            .load_node_signer(binding, &config.issuer, chrono::Utc::now().timestamp())
            .await
            .expect("matching private signer and persisted trust survive reopen");
        assert_eq!(signing.kid, expected_signer.to_string());
        assert_eq!(
            keys.prepare_node_signer(binding)
                .expect("exact preparation retry"),
            of_model::idp::contract::jwk_public::JwkPublic::from(signing)
        );
        let missing_secret = KeyService::new(
            DbKeyRepo::new(engine.client()),
            TestPrivateKeyRepo::default(),
            "refresh-test",
        );
        assert!(
            missing_secret
                .load_node_signer(binding, &config.issuer, chrono::Utc::now().timestamp())
                .await
                .is_err(),
            "persisted public binding does not restore private capability"
        );
        let reopened = OAuth2Service::new(
            DbApplicationRepo::new(engine.client()),
            DbClientRepo::new(engine.client(), Arc::clone(&keys)),
            DbOAuth2AuthorizationCodeRepo::new(engine.client()),
            DbOAuth2RefreshTokenRepo::new(engine.client()),
            DbUserRepo::new(engine.client(), PasswordConfig::default()),
            DbOAuth2UserConsentRepo::new(engine.client()),
            keys,
            config,
        );
        reopened
            .validate_access_token(&token, &client.client_id)
            .await
            .expect("owner validates earlier token offline");
        let previous = if reopen == 0 {
            &refresh
        } else {
            assert!(
                reopened
                    .token(grant(&refresh, None), Some(auth(&client)))
                    .await
                    .is_err(),
                "replay denial survives database reopen"
            );
            replacement
                .as_ref()
                .expect("persisted rotation replacement")
        };
        let renewed = reopened
            .token(grant(previous, None), Some(auth(&client)))
            .await
            .expect("real offline refresh issuance after reopen");
        let (header, claims) =
            decode_jwt::<StandardClaims>(&renewed.access_token.0).expect("renewed claims");
        assert_eq!(header.kid, expected_signer.to_string());
        assert_eq!(claims.sub, principal.user.id.to_string());
        reopened
            .validate_access_token(&renewed.access_token.0, &client.client_id)
            .await
            .expect("validate renewed issuance locally");
        assert!(
            reopened
                .token(grant(previous, None), Some(auth(&client)))
                .await
                .is_err(),
            "one local consumption"
        );
        replacement = Some(renewed.refresh_token.expect("renewed grant").0);
    }
    std::fs::remove_dir_all(root).expect("remove persisted Node fixture");
}
