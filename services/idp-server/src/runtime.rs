use std::{io, path::Path, sync::Arc};

use axum::Router;
use db::EmbeddedDatabase;
use device_service::{DeviceIdentity, HostedControlPlane, ofdb::DbDeviceRepo};
use idp_service::{
    oauth2::service::OAuth2Service,
    ofdb::{
        DbApplicationRepo, DbClientRepo, DbKeyRepo, DbOAuth2AuthorizationCodeRepo,
        DbOAuth2RefreshTokenRepo, DbOAuth2UserConsentRepo, DbUserRepo, up,
        validators::validate_identity,
    },
    repo::{EncryptedKeys, KeyService},
};
use iroh_chain::Server;
use management_service::LocalPermissions;
use of_model::{
    id::Id,
    idp::contract::{error_response::ErrorResponse, introspection_response::IntrospectionResponse},
};

use crate::management_permission_client::ManagementPermissionClient;
use crate::router::openapi_router::openapi_router;
use crate::router::state::RouterState;
use crate::{
    config::app_config::AppConfig,
    management_owner::{active_management_user, authorize_management_bearer},
    storage_owner::authorize_storage_bearer,
};

pub struct IdpRuntime {
    pub(crate) router: Router,
    state: RouterState,
}

impl IdpRuntime {
    pub async fn authorize_management_bearer(
        &self,
        bearer: &str,
    ) -> Result<IntrospectionResponse, String> {
        authorize_management_bearer(&self.state, bearer).await
    }

    pub async fn active_user(&self, user_id: Id) -> Result<(), String> {
        active_management_user(&self.state, user_id).await
    }

    pub async fn authorize_storage_bearer(
        &self,
        bearer: &str,
    ) -> Result<IntrospectionResponse, ErrorResponse> {
        authorize_storage_bearer(&self.state, bearer).await
    }

    pub fn router(&self) -> Router {
        self.router.clone()
    }
}

/// Composes serving from an already initialized `IdP` database and optional host-owned Management capability.
pub async fn build_runtime(
    config: &AppConfig,
    engine: ofdb_sql::Client,
    devices: Option<Arc<DbDeviceRepo>>,
    device_identity: Arc<DeviceIdentity>,
    server: Server,
    local_permissions: Option<LocalPermissions>,
) -> io::Result<IdpRuntime> {
    if config.identity_database.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "injected identity owner and remote SQL are mutually exclusive",
        ));
    }
    if device_identity.endpoint_id() != server.endpoint().id() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "device identity does not match the injected Iroh server",
        ));
    }
    let state = build_state(
        config,
        engine,
        devices,
        Some(device_identity),
        local_permissions,
    )
    .await?;
    Ok(runtime_from_state(config, state))
}

pub async fn identity_client(config: &AppConfig) -> io::Result<ofdb_sql::Client> {
    if let Some(remote) = &config.identity_database {
        if Path::new(&config.data_dir).join("idp.redb").try_exists()? {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "remote identity consumer cannot also own idp.redb",
            ));
        }
        if config.management_data_dir.is_some() || config.management_permissions.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "remote Management evaluation and a local Management data directory are mutually exclusive",
            ));
        }
        let client = remote.connect().await?;
        validate_identity(&client).await.map_err(io::Error::other)?;
        return Ok(client);
    }
    let database = EmbeddedDatabase::open_file(Path::new(&config.data_dir).join("idp.redb"))
        .await
        .map_err(io::Error::other)?;
    up(&database.client()).await.map_err(io::Error::other)?;
    Ok(database.client())
}

/// Builds an `IdP` HTTPS owner without acquiring transport identity or Management state.
pub async fn build_oauth_runtime(
    config: &AppConfig,
    engine: ofdb_sql::Client,
) -> io::Result<IdpRuntime> {
    let permissions = config
        .identity_database
        .as_ref()
        .map(|_| LocalPermissions::new(engine.clone()));
    let state = build_state(config, engine, None, None, permissions).await?;
    Ok(runtime_from_state(config, state))
}

pub async fn build_state(
    config: &AppConfig,
    engine: ofdb_sql::Client,
    devices: Option<Arc<DbDeviceRepo>>,
    device_identity: Option<Arc<DeviceIdentity>>,
    local_permissions: Option<LocalPermissions>,
) -> io::Result<RouterState> {
    if config.management_data_dir.is_some() && config.management_permissions.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "remote Management evaluation and a local Management data directory are mutually exclusive",
        ));
    }
    if local_permissions.is_none()
        && config.management_data_dir.is_none()
        && let Some(remote) = config.management_permissions.as_ref()
    {
        ManagementPermissionClient::validate(remote)?;
    }
    let keys = crate::private_keys::private_key_repo(config)?;
    build_state_with_keys(
        config,
        engine,
        devices,
        device_identity,
        local_permissions,
        keys,
    )
    .await
}

/// Builds the OAuth owner state using a caller-supplied private-key provider.
///
/// # Errors
/// Returns an error if permission configuration or issuer signer validation fails.
pub async fn build_state_with_keys(
    config: &AppConfig,
    engine: ofdb_sql::Client,
    devices: Option<Arc<DbDeviceRepo>>,
    device_identity: Option<Arc<DeviceIdentity>>,
    local_permissions: Option<LocalPermissions>,
    keys: EncryptedKeys,
) -> io::Result<RouterState> {
    let key_service = Arc::new(KeyService::new(
        DbKeyRepo::new(engine.clone()),
        keys,
        config.key_namespace.clone(),
    ));
    if config.oauth2.trusted_issuer_jwks.is_none() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_secs()
            .try_into()
            .map_err(io::Error::other)?;
        key_service
            .load_issuer_key(&config.oauth2.issuer, now)
            .await
            .map_err(io::Error::other)?;
    }
    let oauth2_service = Arc::new(OAuth2Service::new(
        DbApplicationRepo::new(engine.clone()),
        DbClientRepo::new(engine.clone(), Arc::clone(&key_service)),
        DbOAuth2AuthorizationCodeRepo::new(engine.clone()),
        DbOAuth2RefreshTokenRepo::new(engine.clone()),
        DbUserRepo::new(engine.clone(), config.password.clone()),
        DbOAuth2UserConsentRepo::new(engine.clone()),
        key_service,
        config.oauth2.clone(),
    ));

    state_with_service(
        config,
        engine,
        devices,
        device_identity,
        local_permissions,
        oauth2_service,
    )
}

pub fn state_with_service(
    config: &AppConfig,
    engine: ofdb_sql::Client,
    devices: Option<Arc<DbDeviceRepo>>,
    device_identity: Option<Arc<DeviceIdentity>>,
    local_permissions: Option<LocalPermissions>,
    oauth2_service: Arc<crate::native_oauth2_service::NativeOAuth2Service>,
) -> io::Result<RouterState> {
    let remote_permissions = if local_permissions.is_some() {
        None
    } else if let Some(remote) = config.management_permissions.as_ref() {
        if config.management_data_dir.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "remote Management evaluation and a local Management data directory are mutually exclusive",
            ));
        }
        ManagementPermissionClient::validate(remote)?;
        Some(remote)
    } else {
        None
    };
    let control_plane = config
        .control_plane_uri
        .as_deref()
        .map(HostedControlPlane::new)
        .transpose()
        .map_err(io::Error::other)?
        .map(Arc::new);
    let service_audience = config
        .service_audience
        .as_deref()
        .unwrap_or(&config.api_public_uri);
    if service_audience.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "service_audience must not be empty",
        ));
    }

    let mut router_state = RouterState::new_oauth(
        &config.ui_public_uri,
        &config.api_public_uri,
        engine,
        Arc::clone(&oauth2_service),
    )
    .with_service_audience(service_audience);
    router_state.devices = devices;
    router_state.device_identity = device_identity;
    let router_state = match control_plane {
        Some(control_plane) => router_state.with_hosted_control_plane(control_plane),
        None => router_state,
    };

    let router_state = match local_permissions {
        Some(local) => router_state.with_local_permissions(local),
        None => router_state,
    };
    let router_state = match remote_permissions {
        Some(remote) => router_state
            .with_management_permissions(ManagementPermissionClient::new(remote, oauth2_service)?),
        None => router_state,
    };

    Ok(router_state)
}

pub fn runtime_from_state(config: &AppConfig, router_state: RouterState) -> IdpRuntime {
    let router = openapi_router(router_state.clone(), config.server.prefix())
        .split_for_parts()
        .0;

    IdpRuntime {
        router,
        state: router_state,
    }
}

#[cfg(test)]
mod tests {

    #[tokio::test]
    async fn remote_identity_startup_never_falls_back_to_a_private_database() {
        let root = std::env::temp_dir().join(format!(
            "remote-identity-startup-{}",
            of_model::id::Id::now_v7()
        ));
        let listener =
            std::net::TcpListener::bind("127.0.0.1:0").expect("reserve unavailable SQL endpoint");
        let address = listener.local_addr().expect("SQL endpoint");
        drop(listener);
        let mut config = crate::config::app_config::AppConfig {
            data_dir: root.to_string_lossy().into_owned(),
            identity_database: Some(db::RemoteDatabaseConfig {
                endpoint: format!("http://{address}"),
                ca_certificate: None,
                client_certificate: None,
                client_key: None,
                deadline_ms: 100,
            }),
            ..Default::default()
        };
        crate::runtime::identity_client(&config).await.unwrap_err();
        assert!(!root.exists());
        config
            .identity_database
            .as_mut()
            .expect("remote config")
            .endpoint = "http://sql.example:50051".into();
        crate::runtime::identity_client(&config).await.unwrap_err();
        assert!(!root.exists());
    }
}
