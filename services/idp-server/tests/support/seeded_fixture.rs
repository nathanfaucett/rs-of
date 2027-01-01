use std::{io, sync::Arc};

use axum::Router;

use idp_service::{
    NodeSignerBinding,
    ofdb::{DbKeyRepo, DbUserRepo},
    repo::{EncryptedKeys, KeyRepo, KeyService, UserRepo},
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
    app_origins: &[&str],
    db: Option<Arc<ofdb_sql::Database>>,
    storage: Option<ofdb_sql::SharedHost>,
    users: &[(String, String)],
) -> io::Result<Router> {
    build_seeded_router_with_management_application(
        data_dir,
        base,
        origin,
        app_origins,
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
    app_origins: &[&str],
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
    if idp_service::ofdb::DbKeyRepo::new(engine.clone())
        .issuer_keys(base, 0)
        .await
        .map_err(io::Error::other)?
        .is_empty()
    {
        crate::setup_signing_secret(&config)?;
    }
    let keys = EncryptedKeys::open(
        idp_service::repo::local_signing_database(&storage).map_err(io::Error::other)?,
        crate::signing_secret(&config)?,
    )
    .map_err(io::Error::other)?;
    signer(engine.clone(), keys.clone(), &config.key_namespace, base).await?;
    let permissions = LocalPermissions::new(engine.clone());
    let fixture_keys = KeyService::new(
        DbKeyRepo::new(engine.clone()),
        keys.clone(),
        &config.key_namespace,
    );
    let state = build_state_with_keys(&config, engine, None, None, Some(permissions), keys).await?;
    let management_application = seed(&state, &fixture_keys, origin, app_origins).await?;
    for (username, password) in users {
        let user = of_model::id::Id::new_v5(
            &of_model::id::Id::NAMESPACE_URL,
            format!("of:local:user:{username}").as_bytes(),
        );
        seed_user(&state, &fixture_keys, user, username, password).await?;
    }
    Ok((openapi_router(state, "/idp").into(), management_application))
}

async fn signer(
    client: ofdb_sql::Client,
    keys: EncryptedKeys,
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
    keys: &KeyService<DbKeyRepo, EncryptedKeys>,
    origin: &str,
    app_origins: &[&str],
) -> io::Result<Option<Id>> {
    let oauth = &state.oauth2_service;
    let user = Id::new_v5(&Id::NAMESPACE_URL, b"of:local:admin");
    seed_user(state, keys, user, "admin@local.test", "password").await?;

    DbUserRepo::new(state.engine.clone(), Default::default())
        .upsert_primary_user_email(user, "admin@local.test", true)
        .await
        .map_err(io::Error::other)?;

    let mut frontend = frontend_origin(origin)?;
    frontend.set_path("/callback");
    let app_redirect = frontend.to_string();
    let app_urls = if app_origins.is_empty() {
        let mut default_app = frontend_origin(origin)?;
        default_app
            .set_port(Some(5174))
            .map_err(|()| io::Error::other("frontend origin cannot use a port"))?;
        vec![default_app]
    } else {
        app_origins
            .iter()
            .map(|app| frontend_origin(app))
            .collect::<io::Result<Vec<_>>>()?
    };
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
    let mut entries: Vec<(String, String, Option<String>)> = vec![
        (
            "app".into(),
            "01a22309-c40d-7063-af4b-122c916579d2".into(),
            Some(app_redirect.clone()),
        ),
        (
            "Management browser".into(),
            "01a22309-c40d-7a69-be00-aafa0eda997c".into(),
            Some(app_redirect),
        ),
        (
            "local-device".into(),
            "01a22309-c40d-71b5-b1b5-1f76efc88f46".into(),
            None,
        ),
        (
            "Device and Management to IdP".into(),
            "01a22309-c40d-7249-b58f-a3d2c2ee94af".into(),
            None,
        ),
        (
            "local-storage".into(),
            "01a22309-c40d-76f8-9d1a-816e5b0fbeb6".into(),
            None,
        ),
    ];
    for app in app_urls {
        let name = app
            .host_str()
            .and_then(|host| host.strip_suffix(".localhost"))
            .unwrap_or("password-manager")
            .to_string();
        let client_id = if name == "password-manager" {
            "01a22309-c40d-7c9e-a4a2-8780536ed7ae".to_string()
        } else {
            Id::new_v5(
                &Id::NAMESPACE_URL,
                format!("of:seeded:app-client:{name}").as_bytes(),
            )
            .to_string()
        };
        let mut redirect = app;
        redirect.set_path("/callback");
        entries.push((name, client_id, Some(redirect.to_string())));
    }
    for (name, client_id, redirect) in entries {
        if oauth
            .active_client_binding(&client_id)
            .await
            .map_err(io::Error::other)?
            .is_some()
        {
            continue;
        }
        let public = redirect.is_some();
        let mut registration = ClientRegistration {
            application: ApplicationRegistration {
                name: Some(if name == "Management browser" {
                    "Management".to_string()
                } else {
                    name.clone()
                }),
                uri: if name == "Management browser" {
                    MANAGEMENT_UI_APPLICATION_URI.into()
                } else if public {
                    format!("{}/{}", origin.trim_end_matches('/'), name)
                } else {
                    state.api_base_uri.clone()
                },
                description: None,
            },
            client_id: Some(client_id),
            client_secret: (!public).then(|| "local-password".into()),
            client_id_issued_at: None,
            client_secret_expires_at: None,
            client_name: name.clone(),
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
            .provision_local_client(registration, |_, _| Ok(()))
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
    keys: &KeyService<DbKeyRepo, EncryptedKeys>,
    user: Id,
    username: &str,
    password: &str,
) -> io::Result<()> {
    let oauth = &state.oauth2_service;
    oauth
        .ensure_initial_user(user, username, password)
        .await
        .map_err(|error| io::Error::other(format!("local user: {error:?}")))?;
    if keys
        .key_repo()
        .find_by_entity_type_and_id(EntityType::User, user)
        .await
        .map_err(io::Error::other)?
        .is_none()
    {
        keys.ensure_entity_master_key(EntityType::User, user, password)
            .map_err(io::Error::other)?;
        keys.create_key(None, EntityType::User, user, true, username.into(), None)
            .await
            .map_err(io::Error::other)?;
    }
    Ok(())
}
