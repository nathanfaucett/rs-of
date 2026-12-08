use std::{io, sync::Arc};

use axum::Router;

use idp_service::{
    NodeSignerBinding,
    repo::{ClientRepo, KeyRepo, PrivateKeyKeyringRepo, UserRepo},
};
use management_service::{LocalPermissions, ofdb::provision_initial_operator};
use of_model::id::Id;
use of_model::idp::contract::application_registration::ApplicationRegistration;
use of_model::idp::contract::client_profile::ClientProfile;
use of_model::idp::contract::client_registration::ClientRegistration;
use of_model::idp::contract::client_type::ClientType;
use of_model::idp::contract::entity_type::EntityType;
use of_model::idp::contract::grant_type::GrantType;
use of_model::idp::contract::permission_evaluation::{
    MANAGEMENT_POLICY_ADMINISTRATION_SCOPE, MANAGEMENT_UI_APPLICATION_URI,
};
use of_model::idp::contract::response_type::ResponseType;
use of_model::idp::contract::service_scopes::{
    MANAGEMENT_DEVICE_LIST_SCOPE, MANAGEMENT_DEVICE_LOOKUP_SCOPE,
};
use of_model::idp::contract::token_endpoint_auth_method::TokenEndpointAuthMethod;

use crate::{
    AppConfig, build_state_with_keys, openapi_router, provisioning::ensure_initial_signer,
    router::state::RouterState,
};

/// Builds the seeded `IdP` fixture without Installation setup.
///
/// # Errors
/// Returns an error if the fixture database, signer, or registrations cannot be initialized.
pub async fn build_seeded_router(
    data_dir: &std::path::Path,
    base: &str,
    origin: &str,
    password_manager_origin: Option<&str>,
    db: Option<Arc<ofdb_sql::Database>>,
    storage: Option<ofdb_sql::SharedHost>,
    users: &[(String, String)],
) -> io::Result<Router> {
    build_seeded_router_with_management_application(
        data_dir,
        base,
        origin,
        password_manager_origin,
        db,
        storage,
        users,
    )
    .await
    .map(|(router, _)| router)
}

/// Builds the seeded IdP fixture and returns its Management Application identity.
///
/// # Errors
/// Returns an error if the fixture database, signer, or registrations cannot be initialized.
pub async fn build_seeded_router_with_management_application(
    data_dir: &std::path::Path,
    base: &str,
    origin: &str,
    password_manager_origin: Option<&str>,
    db: Option<Arc<ofdb_sql::Database>>,
    storage: Option<ofdb_sql::SharedHost>,
    users: &[(String, String)],
) -> io::Result<(Router, Option<Id>)> {
    std::fs::create_dir_all(data_dir)?;
    let directory = std::fs::canonicalize(data_dir)?;
    let data_dir = directory.as_path();
    let (engine, storage) = match (db, storage) {
        (Some(database), Some(storage)) => (database.client(), storage),
        (None, None) => {
            let database = db::EmbeddedDatabase::open_file(data_dir.join("idp.redb"))
                .await
                .map_err(io::Error::other)?;
            (database.client(), database.storage())
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "shared SQL database and retained storage must be provided together",
            ));
        }
    };
    idp_service::ofdb::up(&engine)
        .await
        .map_err(io::Error::other)?;
    management_service::ofdb::up(&engine)
        .await
        .map_err(io::Error::other)?;

    let mut config = AppConfig {
        data_dir: data_dir.to_string_lossy().into_owned(),
        ui_public_uri: origin.trim_end_matches('/').into(),
        api_public_uri: base.into(),
        key_namespace: "of:local".into(),
        password: idp_service::password_config::PasswordConfig {
            memory_mib: 1,
            iterations: 1,
            parallelism: 1,
            ..Default::default()
        },
        ..AppConfig::default()
    };
    config.oauth2.issuer = base.into();
    config.oauth2.local_signer = Some(
        signer(
            engine.clone(),
            &storage,
            &config.key_namespace,
            &config.oauth2.issuer,
        )
        .await?,
    );
    let permissions = LocalPermissions::new(engine.clone());
    let keys = PrivateKeyKeyringRepo::new_local(&storage).map_err(io::Error::other)?;
    let state = build_state_with_keys(&config, engine, None, None, Some(permissions), keys).await?;
    let management_application = seed(&state, origin, password_manager_origin).await?;
    for (username, password) in users {
        let user = of_model::id::Id::new_v5(
            &of_model::id::Id::NAMESPACE_URL,
            format!("of:local:user:{username}").as_bytes(),
        );
        seed_user(&state, user, username, password).await?;
    }
    Ok((openapi_router(state, "/idp").into(), management_application))
}

async fn signer(
    client: ofdb_sql::Client,
    storage: &ofdb_sql::SharedHost,
    namespace: &str,
    issuer: &str,
) -> io::Result<NodeSignerBinding> {
    use sha2::{Digest, Sha256};

    let member_id = Id::new_v5(&Id::NAMESPACE_URL, namespace.as_bytes());
    let binding = NodeSignerBinding {
        member_id,
        key_id: Id::new_v5(&member_id, b"local-signer"),
        endpoint_id: iroh::SecretKey::from_bytes(&Sha256::digest(namespace.as_bytes()).into())
            .public()
            .to_string(),
    };
    let keys = PrivateKeyKeyringRepo::new_local(storage).map_err(io::Error::other)?;
    ensure_initial_signer(client, keys, namespace, issuer, &binding).await?;
    Ok(binding)
}

fn frontend_origin(value: &str) -> io::Result<reqwest::Url> {
    let origin = reqwest::Url::parse(value).map_err(io::Error::other)?;
    if !matches!(origin.scheme(), "http" | "https")
        || origin.host_str().is_none()
        || !origin.username().is_empty()
        || origin.password().is_some()
        || origin.query().is_some()
        || origin.fragment().is_some()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "local frontend origin must be an HTTP origin",
        ));
    }
    Ok(origin)
}

async fn seed(
    state: &RouterState,
    origin: &str,
    password_manager_origin: Option<&str>,
) -> io::Result<Option<Id>> {
    let oauth = &state.oauth2_service;
    let user = Id::new_v5(&Id::NAMESPACE_URL, b"of:local:admin");
    seed_user(state, user, "admin@local.test", "password").await?;

    oauth
        .user_repo
        .upsert_primary_user_email(user, "admin@local.test", true)
        .await
        .map_err(io::Error::other)?;

    let mut frontend = frontend_origin(origin)?;
    frontend.set_path("/callback");
    let app_redirect = frontend.to_string();
    let mut password_manager = if let Some(origin) = password_manager_origin {
        frontend_origin(origin)?
    } else {
        let mut origin = frontend_origin(origin)?;
        origin
            .set_port(Some(5174))
            .map_err(|()| io::Error::other("frontend origin cannot use a port"))?;
        origin
    };
    password_manager.set_path("/callback");
    let password_redirect = password_manager.to_string();
    let audiences = vec![
        state.api_base_uri.clone(),
        state.api_base_uri.trim_end_matches("/idp").to_owned() + "/device",
        state.api_base_uri.trim_end_matches("/idp").to_owned() + "/storage",
        management_service::service::MANAGEMENT_APPLICATION_URI.into(),
        "storage:databases".into(),
        "storage:kv".into(),
        "storage:filesystems".into(),
        "storage:sync".into(),
    ];
    for (name, client_id, redirect) in [
        (
            "app",
            "01a22309-c40d-7063-af4b-122c916579d2",
            Some(app_redirect.clone()),
        ),
        (
            "Management browser",
            "01a22309-c40d-7a69-be00-aafa0eda997c",
            Some(app_redirect),
        ),
        (
            "password-manager",
            "01a22309-c40d-7c9e-a4a2-8780536ed7ae",
            Some(password_redirect),
        ),
        ("local-device", "01a22309-c40d-71b5-b1b5-1f76efc88f46", None),
        (
            "Device and Management to IdP",
            "01a22309-c40d-7249-b58f-a3d2c2ee94af",
            None,
        ),
        (
            "local-storage",
            "01a22309-c40d-76f8-9d1a-816e5b0fbeb6",
            None,
        ),
    ] {
        if oauth
            .client_repo
            .find_client_by_client_id(client_id)
            .await
            .map_err(io::Error::other)?
            .is_some()
        {
            continue;
        }
        let public = redirect.is_some();
        let mut registration = ClientRegistration {
            application: ApplicationRegistration {
                name: Some(
                    if name == "Management browser" {
                        "Management"
                    } else {
                        name
                    }
                    .into(),
                ),
                uri: if name == "Management browser" {
                    MANAGEMENT_UI_APPLICATION_URI.into()
                } else if public {
                    format!("{}/{}", origin.trim_end_matches('/'), name)
                } else {
                    state.api_base_uri.clone()
                },
                description: None,
            },
            client_id: Some(client_id.into()),
            client_secret: (!public).then(|| "local-password".into()),
            client_id_issued_at: None,
            client_secret_expires_at: None,
            client_name: name.into(),
            client_uri: None,
            logo_uri: None,
            contacts: vec![],
            terms_of_service_uri: None,
            policy_uri: None,
            client_type: if public {
                ClientType::Public
            } else {
                ClientType::Confidential
            },
            profile: if public {
                ClientProfile::UserAgentBased
            } else {
                ClientProfile::Web
            },
            redirect_uris: redirect.into_iter().collect(),
            allowed_grant_types: if name == "Management browser" {
                vec![
                    GrantType::Password,
                    GrantType::RefreshToken,
                    GrantType::TokenExchange,
                ]
            } else if public {
                vec![
                    GrantType::AuthorizationCode,
                    GrantType::RefreshToken,
                    GrantType::TokenExchange,
                ]
            } else {
                vec![GrantType::ClientCredentials]
            },
            response_types: if public {
                vec![ResponseType::Code]
            } else {
                vec![]
            },
            allowed_scopes: if public {
                vec![
                    "openid".into(),
                    "profile".into(),
                    "email".into(),
                    "offline_access".into(),
                    "storage".into(),
                ]
            } else {
                let mut scopes = vec!["idp.token.validate".into(), "idp.user.lookup".into()];
                if name == "local-storage" {
                    scopes.extend([
                        MANAGEMENT_DEVICE_LIST_SCOPE.into(),
                        MANAGEMENT_DEVICE_LOOKUP_SCOPE.into(),
                    ]);
                }
                scopes
            },
            allowed_audiences: audiences.clone(),
            token_endpoint_auth_method: if public {
                TokenEndpointAuthMethod::None
            } else {
                TokenEndpointAuthMethod::ClientSecretPost
            },
            software_statement: None,
            software_id: None,
            software_version: None,
        };

        if name == "Management browser" {
            registration
                .allowed_scopes
                .push(MANAGEMENT_POLICY_ADMINISTRATION_SCOPE.into());
        }
        oauth
            .client_repo
            .create_client(registration)
            .await
            .map_err(io::Error::other)?;
    }
    match oauth
        .application_id_for_uri(MANAGEMENT_UI_APPLICATION_URI)
        .await
    {
        Ok(application) => {
            provision_initial_operator(&state.engine, user, application)
                .await
                .map_err(io::Error::other)?;
            Ok(Some(application))
        }
        Err(error) if error.error == of_model::idp::contract::error_code::ErrorCode::NotFound => {
            Ok(None)
        }
        Err(error) => Err(io::Error::other(format!("{error:?}"))),
    }
}

async fn seed_user(
    state: &RouterState,
    user: Id,
    username: &str,
    password: &str,
) -> io::Result<()> {
    let oauth = &state.oauth2_service;
    oauth
        .ensure_initial_user(user, username, password)
        .await
        .map_err(|error| io::Error::other(format!("local user: {error:?}")))?;
    if oauth
        .key_service
        .key_repo()
        .find_by_entity_type_and_id(EntityType::User, user)
        .await
        .map_err(io::Error::other)?
        .is_none()
    {
        oauth
            .key_service
            .ensure_entity_master_key(EntityType::User, user, password)
            .map_err(io::Error::other)?;
        oauth
            .key_service
            .create_key(None, EntityType::User, user, true, username.into(), None)
            .await
            .map_err(io::Error::other)?;
    }
    Ok(())
}
