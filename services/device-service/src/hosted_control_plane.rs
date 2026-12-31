use core::fmt;

use std::{
    net::IpAddr,
    pin::Pin,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use iroh::EndpointId;
use of_idp_client::apis::{
    Error,
    configuration::Configuration,
    default_api::{TokenParams, token},
    super_routes_active_user_api::{ActiveUserParams, active_user},
    super_routes_oauth2_introspect_api::{IntrospectParams, introspect},
};
use of_model::contract::{
    standard_claims::StandardClaims, token_response::TokenResponse, token_type::TokenType,
    token_use::TokenUse,
};
use of_model::http::idp::introspection_request::IntrospectionRequest;
use of_model::id::Id;
use of_model::idp::contract::introspection_response::IntrospectionResponse;
use reqwest::{Client, Url, redirect::Policy};

use of_model::device::contract::device_endpoint_identity::DeviceEndpointIdentity;

use crate::device_identity::DeviceIdentity;

#[cfg(feature = "ofdb")]
use crate::device_repo::DeviceRepo;
#[cfg(feature = "ofdb")]
use crate::ofdb::DbDeviceRepo;
#[cfg(feature = "ofdb")]
use of_model::device::contract::device_state::DeviceState;

const REJECTION_RENEWAL: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub struct HostedControlPlane {
    idp_base_url: Url,
    expected_issuer: String,
    permission_evaluator_client_id: Option<String>,
    service_token_client: Option<Arc<ServiceTokenClient>>,
    client: Client,
    local_idp: Option<LocalIdp>,
    #[cfg(feature = "ofdb")]
    local_devices: Option<Arc<DbDeviceRepo>>,
    device_identity: Option<Arc<DeviceIdentity>>,
}

impl fmt::Debug for HostedControlPlane {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostedControlPlane").finish_non_exhaustive()
    }
}

type LocalCall<I, O> =
    Arc<dyn Fn(I) -> Pin<Box<dyn Future<Output = Result<O, String>> + Send>> + Send + Sync>;

#[derive(Clone)]
struct LocalIdp {
    inspect: LocalCall<String, IntrospectionResponse>,
    active_user: LocalCall<Id, ()>,
}

impl HostedControlPlane {
    /// # Errors
    ///
    /// Returns an error when the `IdP` URL or issuer is invalid.
    pub fn new(base_url: &str) -> Result<Self, String> {
        Self::new_with_issuer(base_url, base_url.trim_end_matches('/'))
    }

    /// # Errors
    ///
    /// Returns an error when the `IdP` URL or issuer is invalid, or the HTTP client cannot be built.
    pub fn new_with_issuer(idp_base_url: &str, expected_issuer: &str) -> Result<Self, String> {
        Self::new_with_services(idp_base_url, idp_base_url, expected_issuer)
    }

    /// # Errors
    ///
    /// Returns an error when a service URL or the issuer is invalid, or the HTTP client cannot be built.
    pub fn new_with_services(
        idp_base_url: &str,
        _storage_base_url: &str,
        expected_issuer: &str,
    ) -> Result<Self, String> {
        let issuer = Url::parse(expected_issuer).map_err(|_error| {
            "issuer must be an HTTP URL without a query or fragment".to_owned()
        })?;
        if !matches!(issuer.scheme(), "http" | "https")
            || issuer.host().is_none()
            || issuer.query().is_some()
            || issuer.fragment().is_some()
            || !issuer.username().is_empty()
            || issuer.password().is_some()
        {
            return Err("issuer must be an HTTP URL without a query or fragment".to_owned());
        }
        let idp_base_url = normalize_service_url(idp_base_url)?;
        Ok(Self {
            idp_base_url,
            expected_issuer: expected_issuer.to_owned(),
            permission_evaluator_client_id: None,
            service_token_client: None,
            client: Client::builder()
                .tls_built_in_native_certs(true)
                .connect_timeout(Duration::from_secs(3))
                .timeout(Duration::from_secs(10))
                .redirect(Policy::none())
                .build()
                .map_err(|error| error.to_string())?,
            local_idp: None,
            #[cfg(feature = "ofdb")]
            local_devices: None,
            device_identity: None,
        })
    }

    /// Callbacks must read current `IdP` authority on every call without writing.
    #[must_use]
    pub fn with_local_idp<F, T, U, V>(mut self, inspect: F, active_user: U) -> Self
    where
        F: Fn(String) -> T + Send + Sync + 'static,
        T: Future<Output = Result<IntrospectionResponse, String>> + Send + 'static,
        U: Fn(Id) -> V + Send + Sync + 'static,
        V: Future<Output = Result<(), String>> + Send + 'static,
    {
        self.local_idp = Some(LocalIdp {
            inspect: Arc::new(move |token| Box::pin(inspect(token))),
            active_user: Arc::new(move |id| Box::pin(active_user(id))),
        });
        self
    }

    #[cfg(feature = "ofdb")]
    #[must_use]
    pub fn with_local_devices(mut self, devices: Arc<DbDeviceRepo>) -> Self {
        self.local_devices = Some(devices);
        self
    }

    #[cfg(feature = "ofdb")]
    /// # Errors
    ///
    /// Returns an error when no local Device repository is configured.
    pub fn device_repo(&self) -> Result<&Arc<DbDeviceRepo>, String> {
        self.local_devices
            .as_ref()
            .ok_or_else(|| "Device owner is unavailable".into())
    }

    #[must_use]
    pub fn with_device_identity(mut self, identity: Arc<DeviceIdentity>) -> Self {
        self.device_identity = Some(identity);
        self
    }

    /// # Errors
    ///
    /// Returns an error when no local endpoint identity is configured.
    pub fn device_identity(&self) -> Result<&DeviceIdentity, String> {
        self.device_identity
            .as_deref()
            .ok_or_else(|| "local endpoint identity is unavailable".into())
    }

    /// # Errors
    ///
    /// Returns an error when the User is invalid, inactive, or cannot be checked.
    pub async fn active_user(&self, user: Id) -> Result<(), String> {
        self.check_active_user(user, true).await
    }

    async fn check_active_user(&self, user: Id, renew: bool) -> Result<(), String> {
        if user.is_nil() {
            return Err("invalid User ID".into());
        }
        if let Some(local) = &self.local_idp {
            return (local.active_user)(user).await;
        }
        self.with_reader_token(renew, |configuration| async move {
            active_user(
                &configuration,
                ActiveUserParams {
                    user_id: user.to_string(),
                },
            )
            .await
        })
        .await?
        .map_err(|_error| "IdP User is not currently active or lookup is unavailable".to_owned())
    }

    /// # Errors
    ///
    /// Returns an error when the client ID is empty or duplicates the service client.
    pub fn with_permission_evaluator(mut self, client_id: &str) -> Result<Self, String> {
        if client_id.trim().is_empty()
            || self
                .service_token_client
                .as_ref()
                .is_some_and(|client| client.client_id == client_id)
        {
            return Err("IdP permission evaluator must use a distinct client ID".to_owned());
        }
        self.permission_evaluator_client_id = Some(client_id.to_owned());
        Ok(self)
    }

    #[must_use]
    pub fn permission_evaluator_client_id(&self) -> Option<&str> {
        self.permission_evaluator_client_id.as_deref()
    }

    #[must_use]
    pub fn with_http_client(mut self, client: Client) -> Self {
        self.client = client;
        self
    }

    /// # Errors
    ///
    /// Returns an error when the client ID, secret, or audience is invalid.
    pub fn with_idp_service_client(
        self,
        client_id: impl Into<String>,
        client_secret: impl Into<String>,
        audience: impl Into<String>,
    ) -> Result<Self, String> {
        self.with_scoped_service_client(
            client_id,
            client_secret,
            audience,
            "idp.token.validate idp.user.lookup",
        )
    }

    pub(crate) fn with_scoped_service_client(
        mut self,
        client_id: impl Into<String>,
        client_secret: impl Into<String>,
        audience: impl Into<String>,
        scope: &'static str,
    ) -> Result<Self, String> {
        let client_id = client_id.into();
        let client_secret = client_secret.into();
        let audience = audience.into();
        if client_id.trim().is_empty()
            || client_secret.is_empty()
            || audience.trim().is_empty()
            || self.permission_evaluator_client_id.as_deref() == Some(client_id.as_str())
        {
            return Err("IdP service client ID, secret and audience are required".to_owned());
        }
        self.service_token_client = Some(Arc::new(ServiceTokenClient {
            client_id,
            client_secret,
            audience,
            scope,
            cached: Mutex::new(None),
        }));
        Ok(self)
    }

    async fn idp_reader_token(&self, renew: bool) -> Result<String, String> {
        const RENEWAL_MARGIN: Duration = Duration::from_secs(15);

        let token_client = self
            .service_token_client
            .as_ref()
            .ok_or_else(|| "IdP service OAuth client is not configured".to_owned())?;
        let cached_token = {
            let cached = token_client
                .cached
                .lock()
                .map_err(|_error| "IdP service token cache is unavailable".to_owned())?;
            cached
                .as_ref()
                .filter(|token| {
                    token
                        .valid_until
                        .duration_since(SystemTime::now())
                        .is_ok_and(|remaining| remaining > RENEWAL_MARGIN)
                })
                .map(|token| token.value.clone())
        };
        if let Some(token) = cached_token {
            return Ok(token);
        }
        if !renew {
            return Err("IdP reader service token is not current".into());
        }

        let configuration = self.idp_configuration(None);
        let response = token(
            &configuration,
            TokenParams {
                grant_type: Some("client_credentials".to_owned()),
                client_id: Some(token_client.client_id.clone()),
                client_secret: Some(token_client.client_secret.clone()),
                scope: Some(token_client.scope.to_owned()),
                audience: Some(token_client.audience.clone()),
                ..Default::default()
            },
        )
        .await
        .map_err(|_error| {
            "IdP token endpoint is unavailable or rejected the Storage service client".to_owned()
        })?;
        let token: TokenResponse = serde_json::from_value(
            serde_json::to_value(response)
                .map_err(|_error| "invalid IdP token response".to_owned())?,
        )
        .map_err(|_error| "invalid IdP token response".to_owned())?;
        if token.token_type != TokenType::Bearer
            || token.issuer.as_deref() != Some(self.expected_issuer.as_str())
            || !token.scope.as_deref().is_some_and(|scope| {
                let granted = scope.split_ascii_whitespace().collect::<Vec<_>>();
                token_client
                    .scope
                    .split_ascii_whitespace()
                    .all(|required| granted.contains(&required))
            })
        {
            return Err("IdP returned an unauthorized service token".to_owned());
        }
        let expires_in = token
            .expires_in
            .ok_or_else(|| "IdP service token has no expiry".to_owned())?;
        let valid_until = SystemTime::now()
            .checked_add(Duration::from_secs(expires_in))
            .ok_or_else(|| "IdP service token expiry is invalid".to_owned())?;
        let value = token.access_token.0;
        *token_client
            .cached
            .lock()
            .map_err(|_error| "IdP service token cache is unavailable".to_owned())? =
            Some(CachedServiceToken {
                value: value.clone(),
                valid_until,
                issued_at: Instant::now(),
            });
        Ok(value)
    }

    /// Forgets a rejected service token so an issuer key rotation does not outlast it.
    ///
    /// Returns `false` for a recent token, so invalid actor tokens cannot force constant renewal.
    fn discard_rejected_token(&self, rejected: &str) -> bool {
        self.service_token_client.as_ref().is_some_and(|client| {
            client.cached.lock().is_ok_and(|mut cached| {
                cached
                    .take_if(|token| {
                        token.value == rejected && token.issued_at.elapsed() >= REJECTION_RENEWAL
                    })
                    .is_some()
            })
        })
    }

    /// Runs an authenticated `IdP` request and renews a rejected service token once.
    async fn with_reader_token<T, E, F>(
        &self,
        renew: bool,
        request: impl Fn(Configuration) -> F,
    ) -> Result<Result<T, Error<E>>, String>
    where
        F: Future<Output = Result<T, Error<E>>>,
    {
        let token = self.idp_reader_token(renew).await?;
        let response = request(self.idp_configuration(Some(token.clone()))).await;
        if renew
            && matches!(&response, Err(Error::ResponseError(rejection)) if rejection.status.as_u16() == 401)
            && self.discard_rejected_token(&token)
        {
            let token = self.idp_reader_token(true).await?;
            return Ok(request(self.idp_configuration(Some(token))).await);
        }
        Ok(response)
    }

    /// Validates an actor token through the local `IdP` owner or authenticated introspection.
    ///
    /// # Errors
    ///
    /// Returns an error when actor validation fails or the response contains invalid claims.
    pub async fn validate_actor_token(
        &self,
        actor_token: &str,
    ) -> Result<(StandardClaims, Id), String> {
        self.inspect_actor_token(actor_token, true).await
    }

    /// Validates current authority without renewing the `IdP` service credential.
    ///
    /// # Errors
    /// Returns an error when the credential is not current or actor validation fails.
    pub async fn validate_actor_token_read_only(
        &self,
        actor_token: &str,
    ) -> Result<(StandardClaims, Id), String> {
        self.inspect_actor_token(actor_token, false).await
    }

    async fn inspect_actor_token(
        &self,
        actor_token: &str,
        renew: bool,
    ) -> Result<(StandardClaims, Id), String> {
        let response = match &self.local_idp {
            Some(local) => (local.inspect)(actor_token.to_owned()).await?,
            None => self.introspect_actor_token(actor_token, renew).await?,
        };
        self.validate_actor_response(response)
    }

    async fn introspect_actor_token(
        &self,
        actor_token: &str,
        renew: bool,
    ) -> Result<IntrospectionResponse, String> {
        let response = self
            .with_reader_token(renew, |configuration| async move {
                introspect(
                    &configuration,
                    IntrospectParams {
                        introspection_request: IntrospectionRequest {
                            token: actor_token.to_owned(),
                            token_type_hint: Some(Some("access_token".to_owned())),
                        },
                    },
                )
                .await
            })
            .await?
            .map_err(|error| match error {
                Error::ResponseError(response) if response.status.as_u16() == 401 => {
                    "actor token was rejected by IdP".to_owned()
                }
                error => format!("IdP token validation is unavailable: {error}"),
            })?;
        serde_json::from_value(
            serde_json::to_value(response)
                .map_err(|_error| "invalid IdP token validation response".to_owned())?,
        )
        .map_err(|_error| "invalid IdP token validation response".to_owned())
    }

    fn validate_actor_response(
        &self,
        response: IntrospectionResponse,
    ) -> Result<(StandardClaims, Id), String> {
        let application_id = response
            .application_id
            .parse()
            .map_err(|_error| "invalid application ID in IdP response".to_owned())?;
        self.check_issuer(&response.claims)?;
        let now = i64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|_error| "invalid local clock".to_owned())?
                .as_secs(),
        )
        .map_err(|_error| "invalid local clock".to_owned())?;
        if response.claims.r#type != TokenType::Bearer
            || response.claims.r#use != TokenUse::Access
            || response.claims.exp <= now
            || response.claims.nbf > now
            || response.claims.iat > now
            || response.claims.aud.is_empty()
            || response.claims.client_id.is_empty()
            || response.claims.sub.parse::<Id>().is_err()
            || application_id == Id::nil()
        {
            return Err("invalid claims in IdP token validation response".to_owned());
        }
        Ok((response.claims, application_id))
    }

    /// # Errors
    ///
    /// Returns an error when the endpoint is invalid or unapproved.
    pub async fn get_storage_endpoint_identity(
        &self,
        endpoint_id: &str,
    ) -> Result<DeviceEndpointIdentity, String> {
        let endpoint = endpoint_id
            .parse::<EndpointId>()
            .map_err(|_error| "invalid endpoint ID")?;
        if endpoint.to_string() != endpoint_id {
            return Err("invalid endpoint ID".into());
        }
        #[cfg(feature = "ofdb")]
        {
            let device = self
                .device_repo()?
                .find_approved_by_public_key(endpoint_id)
                .await
                .map_err(|error| error.to_string())?
                .ok_or("endpoint has no uniquely approved Installation Device")?;
            if device.id.is_nil() {
                return Err("invalid Device ID".into());
            }
            Ok(DeviceEndpointIdentity {
                device_id: device.id,
                endpoint_id: endpoint_id.to_owned(),
                admin_allowed: device.admin_allowed,
            })
        }
        #[cfg(not(feature = "ofdb"))]
        Err("Device owner is unavailable".into())
    }

    #[cfg(feature = "ofdb")]
    /// # Errors
    ///
    /// Returns an error when Device lookup or endpoint validation fails.
    pub async fn approved_device_endpoints(&self) -> Result<Vec<String>, String> {
        let mut endpoints = Vec::new();
        for device in self
            .device_repo()?
            .list()
            .await
            .map_err(|error| error.to_string())?
        {
            if device.state == DeviceState::Approved && device.revoked_at.is_none() {
                let identity = self
                    .get_storage_endpoint_identity(&device.public_key)
                    .await?;
                if identity.device_id != device.id {
                    return Err("ambiguous Management Device binding".into());
                }
                endpoints.push(identity.endpoint_id);
            }
        }
        Ok(endpoints)
    }

    /// # Errors
    ///
    /// Returns an error when the Device is missing, invalid, or has no approved endpoint binding.
    pub async fn get_storage_device_identity(
        &self,
        device_id: Id,
    ) -> Result<DeviceEndpointIdentity, String> {
        if device_id.is_nil() {
            return Err("invalid Device ID".into());
        }
        #[cfg(feature = "ofdb")]
        {
            let device = self
                .device_repo()?
                .list()
                .await
                .map_err(|error| error.to_string())?
                .into_iter()
                .find(|device| device.id == device_id)
                .ok_or("Management Device was not found")?;
            let identity = self
                .get_storage_endpoint_identity(&device.public_key)
                .await?;
            if identity.device_id != device_id {
                return Err("mismatched Management Device binding".into());
            }
            Ok(identity)
        }
        #[cfg(not(feature = "ofdb"))]
        Err("Device owner is unavailable".into())
    }

    fn check_issuer(&self, claims: &StandardClaims) -> Result<(), String> {
        if claims.iss != self.expected_issuer {
            return Err("token issuer is not the configured issuer".to_owned());
        }
        Ok(())
    }

    fn idp_configuration(&self, bearer_access_token: Option<String>) -> Configuration {
        Configuration {
            base_path: self.idp_base_url.as_str().trim_end_matches('/').to_owned(),
            client: self.client.clone(),
            response_limit: 64 * 1024,
            bearer_access_token,
            ..Default::default()
        }
    }
}

pub(crate) fn normalize_service_url(value: &str) -> Result<Url, String> {
    let mut url = Url::parse(value).map_err(|_error| "invalid service URI".to_owned())?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || (url.scheme() == "http" && !is_loopback(&url))
    {
        return Err("service URI must use HTTPS except for loopback and must not contain credentials, a query, or a fragment".to_owned());
    }
    if !url.path().ends_with('/') {
        url.set_path(&format!("{}/", url.path()));
    }
    Ok(url)
}

fn is_loopback(url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    host.eq_ignore_ascii_case("localhost")
        || host.to_ascii_lowercase().ends_with(".localhost")
        || host
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

struct ServiceTokenClient {
    client_id: String,
    client_secret: String,
    audience: String,
    scope: &'static str,
    cached: Mutex<Option<CachedServiceToken>>,
}

struct CachedServiceToken {
    value: String,
    valid_until: SystemTime,
    issued_at: Instant,
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };

    use of_model::contract::{
        principal_type::PrincipalType, standard_claims::StandardClaims, token_type::TokenType,
        token_use::TokenUse,
    };

    use crate::hosted_control_plane::HostedControlPlane;

    use super::normalize_service_url;

    const ID: &str = "00000000-0000-0000-0000-000000000001";
    const APP_ID: &str = "00000000-0000-0000-0000-000000000003";

    fn claims() -> StandardClaims {
        StandardClaims {
            r#type: TokenType::Bearer,
            r#use: TokenUse::Access,
            exp: i64::MAX,
            iat: 0,
            nbf: 0,
            iss: "https://lidp.example".into(),
            aud: "storage".into(),
            client_id: "verified-client".into(),
            sub: "owner".into(),
            principal_type: PrincipalType::User,
            resource: Some("storage".into()),
            authorization_details: None,
            scope: vec!["storage".into()],
        }
    }

    #[tokio::test]
    async fn local_idp_rechecks_owner_callbacks_without_service_credentials() {
        use of_model::id::Id;
        use of_model::idp::contract::introspection_response::IntrospectionResponse;
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        let active = Arc::new(AtomicBool::new(true));
        let current = active.clone();
        let control =
            HostedControlPlane::new_with_issuer("http://127.0.0.1:1", "https://lidp.example")
                .expect("unused remote")
                .with_local_idp(
                    |_| async {
                        let mut claims = claims();
                        claims.sub = ID.into();
                        Ok(IntrospectionResponse {
                            claims,
                            application_id: APP_ID.into(),
                        })
                    },
                    move |id| {
                        let active = current.clone();
                        async move {
                            assert_eq!(id, ID.parse::<Id>().expect("User ID"));
                            if active.load(Ordering::SeqCst) {
                                Ok(())
                            } else {
                                Err("inactive User".into())
                            }
                        }
                    },
                );
        control.validate_actor_token("actor").await.unwrap();
        control
            .active_user(ID.parse().expect("User ID"))
            .await
            .unwrap();
        active.store(false, Ordering::SeqCst);
        assert!(
            control
                .active_user(ID.parse().expect("User ID"))
                .await
                .is_err()
        );
        assert!(control.active_user(Id::nil()).await.is_err());
    }

    #[tokio::test]
    async fn local_idp_preserves_claim_and_identity_response_checks() {
        use of_model::id::Id;
        use of_model::idp::contract::introspection_response::IntrospectionResponse;

        let endpoint = iroh::SecretKey::from_bytes(&[8; 32]).public().to_string();
        let control =
            HostedControlPlane::new_with_issuer("http://127.0.0.1:1", "https://lidp.example")
                .expect("unused HTTP endpoint")
                .with_local_idp(
                    |token: String| async move {
                        let mut claims = claims();
                        claims.sub = ID.into();
                        let mut application_id = APP_ID.to_owned();
                        match token.as_str() {
                            "issuer" => claims.iss = "https://other.example".into(),
                            "expired" => claims.exp = 0,
                            "token-type" => claims.r#type = TokenType::DPoP,
                            "token-use" => claims.r#use = TokenUse::Refresh,
                            "future-nbf" => claims.nbf = i64::MAX,
                            "future-iat" => claims.iat = i64::MAX,
                            "audience" => claims.aud.clear(),
                            "client" => claims.client_id.clear(),
                            "subject" => claims.sub = "not-an-id".into(),
                            "application" => application_id = Id::nil().to_string(),
                            "invalid-application" => application_id = "not-an-id".into(),
                            "client-principal" => claims.principal_type = PrincipalType::Client,
                            _ => {}
                        }
                        Ok(IntrospectionResponse {
                            claims,
                            application_id,
                        })
                    },
                    |_| async { Err("inactive User".into()) },
                );
        for token in [
            "issuer",
            "expired",
            "token-type",
            "token-use",
            "future-nbf",
            "future-iat",
            "audience",
            "client",
            "subject",
            "application",
            "invalid-application",
        ] {
            assert!(
                control.validate_actor_token(token).await.is_err(),
                "{token}"
            );
        }
        control
            .validate_actor_token("client-principal")
            .await
            .unwrap();
        control
            .get_storage_endpoint_identity(&endpoint)
            .await
            .unwrap_err();
        for device in [
            Id::nil(),
            ID.parse().expect("Device ID"),
            APP_ID.parse().expect("Application ID"),
        ] {
            control
                .get_storage_device_identity(device)
                .await
                .unwrap_err();
        }
    }

    #[tokio::test]
    async fn introspection_rejection_is_not_treated_as_upstream_unavailable() {
        fn read_request(stream: &mut std::net::TcpStream) {
            let mut headers = Vec::new();
            while !headers.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                stream
                    .read_exact(&mut byte)
                    .expect("complete request header byte");
                headers.push(byte[0]);
                assert!(headers.len() <= 16 * 1024, "bounded fixture headers");
            }
            let headers = String::from_utf8(headers).expect("HTTP request headers");
            let length = headers
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().expect("request length"))
                })
                .unwrap_or(0);
            assert!(length <= 16 * 1024, "bounded fixture body");
            stream
                .read_exact(&mut vec![0; length])
                .expect("complete request body");
        }
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test HTTP server");
        let address = listener.local_addr().expect("read test HTTP address");
        let server = thread::spawn(move || {
            let (mut token_stream, _) = listener.accept().expect("accept token request");
            read_request(&mut token_stream);
            let token_response = r#"{"access_token":"management-token","token_type":"Bearer","expires_in":300,"scope":"idp.token.validate idp.user.lookup","iss":"https://issuer.example"}"#;
            write!(token_stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{token_response}", token_response.len()).expect("write token response");

            let (mut introspection_stream, _) =
                listener.accept().expect("accept introspection request");
            read_request(&mut introspection_stream);
            let error_response = r#"{"error":"invalid_token"}"#;
            write!(introspection_stream, "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{error_response}", error_response.len()).expect("write rejection response");
        });

        let base_url = format!("http://{address}");
        let control_plane =
            HostedControlPlane::new_with_issuer(&base_url, "https://issuer.example")
                .expect("create hosted control plane")
                .with_idp_service_client("management-client", "management-secret", "idp-audience")
                .expect("configure IdP service client");

        let error = control_plane
            .validate_actor_token("revoked-or-invalid-token")
            .await
            .expect_err("IdP rejection must fail validation");
        assert_eq!(error, "actor token was rejected by IdP");
        server.join().expect("join test HTTP server");
    }

    #[tokio::test]
    async fn active_user_lookup_uses_only_the_authenticated_idp_user_contract() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("HTTP seam");
        let address = listener.local_addr().expect("address");
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("token");
            let mut request = [0; 4096];
            let n = stream.read(&mut request).expect("token request");
            let token_request = String::from_utf8_lossy(&request[..n]).into_owned();
            let body = r#"{"access_token":"service-token","token_type":"Bearer","expires_in":300,"scope":"idp.token.validate idp.user.lookup","iss":"https://issuer.example"}"#;
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).expect("token response");
            let (mut stream, _) = listener.accept().expect("User lookup");
            let n = stream.read(&mut request).expect("User request");
            let lookup_request = String::from_utf8_lossy(&request[..n]).into_owned();
            write!(
                stream,
                "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n"
            )
            .expect("active User response");
            (token_request, lookup_request)
        });
        let base = format!("http://{address}");
        let control = HostedControlPlane::new_with_issuer(&base, "https://issuer.example")
            .expect("control")
            .with_idp_service_client("management", "secret", "idp-services")
            .expect("service Client");
        control
            .active_user(ID.parse().expect("User ID"))
            .await
            .expect("current active User");
        let (token, lookup) = server.join().expect("HTTP seam");
        assert!(token.contains("scope=idp.token.validate+idp.user.lookup"));
        assert!(lookup.starts_with(&format!("GET /users/{ID}/active HTTP/1.1")));
        assert!(
            lookup
                .to_ascii_lowercase()
                .contains("authorization: bearer service-token")
        );
    }

    #[tokio::test]
    async fn actor_validation_uses_scoped_client_bearer_and_returns_verified_claims() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test HTTP server");
        let address = listener.local_addr().expect("read test HTTP address");
        let mut actor_claims = claims();
        actor_claims.iss = "https://issuer.example".into();
        actor_claims.sub = ID.into();
        let introspection_body =
            serde_json::json!({ "claims": actor_claims, "applicationId": APP_ID }).to_string();
        let server = thread::spawn(move || {
            let (mut token_stream, _) = listener.accept().expect("accept token request");
            let mut token_request = [0; 4096];
            let token_length = token_stream
                .read(&mut token_request)
                .expect("read token request");
            let token_request =
                String::from_utf8_lossy(&token_request[..token_length]).into_owned();
            let token_body = serde_json::json!({
                "access_token": "service-token",
                "token_type": "Bearer",
                "expires_in": 300,
                "scope": "idp.token.validate idp.user.lookup",
                "iss": "https://issuer.example"
            })
            .to_string();
            write!(token_stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{token_body}", token_body.len()).expect("write token response");

            let (mut introspection_stream, _) =
                listener.accept().expect("accept introspection request");
            let mut introspection_request = [0; 4096];
            let introspection_length = introspection_stream
                .read(&mut introspection_request)
                .expect("read introspection request");
            let introspection_request =
                String::from_utf8_lossy(&introspection_request[..introspection_length])
                    .into_owned();
            write!(introspection_stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{introspection_body}", introspection_body.len()).expect("write introspection response");
            (token_request, introspection_request)
        });
        let endpoint = format!("http://{address}");
        let control_plane =
            HostedControlPlane::new_with_issuer(&endpoint, "https://issuer.example")
                .expect("create test control plane")
                .with_idp_service_client("management-client", "management-secret", "idp-audience")
                .expect("configure service OAuth client");
        let (validated, application_id) = control_plane
            .validate_actor_token("actor-token")
            .await
            .expect("IdP validates actor token");
        let (token_request, introspection_request) = server.join().expect("join test HTTP server");
        assert_eq!(validated.client_id, "verified-client");
        assert_eq!(application_id.to_string(), APP_ID);
        assert!(token_request.starts_with("POST /oauth2/token HTTP/1.1"));
        assert!(token_request.contains("grant_type=client_credentials"));
        assert!(token_request.contains("scope=idp.token.validate+idp.user.lookup"));
        assert!(token_request.contains("audience=idp-audience"));
        assert!(introspection_request.starts_with("POST /oauth2/introspect HTTP/1.1"));
        assert!(
            introspection_request
                .to_ascii_lowercase()
                .contains("authorization: bearer service-token")
        );
        assert!(introspection_request.contains("actor-token"));
        assert!(
            !introspection_request
                .to_ascii_lowercase()
                .contains("x-internal-service")
        );
    }

    #[tokio::test]
    async fn issuer_rotation_renews_the_rejected_service_token() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test HTTP server");
        let address = listener.local_addr().expect("read test HTTP address");
        let server = thread::spawn(move || {
            let mut issued = 0;
            for _ in 0..5 {
                let (mut stream, _) = listener.accept().expect("accept request");
                let mut request = [0; 4096];
                let length = stream.read(&mut request).expect("read request");
                let request = String::from_utf8_lossy(&request[..length]).to_ascii_lowercase();
                let (status, body) = if request.starts_with("post /oauth2/token") {
                    issued += 1;
                    (
                        "200 OK",
                        format!(
                            r#"{{"access_token":"service-{issued}","token_type":"Bearer","expires_in":3600,"scope":"idp.token.validate idp.user.lookup","iss":"https://issuer.example"}}"#
                        ),
                    )
                } else if request.contains("authorization: bearer service-2") {
                    ("204 No Content", String::new())
                } else {
                    ("401 Unauthorized", String::new())
                };
                write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).expect("write response");
            }
            issued
        });
        let control = HostedControlPlane::new_with_issuer(
            &format!("http://{address}"),
            "https://issuer.example",
        )
        .expect("control")
        .with_idp_service_client("management", "secret", "idp-services")
        .expect("service Client");
        let user = ID.parse().expect("User ID");
        control.active_user(user).await.unwrap_err();
        control
            .service_token_client
            .as_ref()
            .expect("service Client")
            .cached
            .lock()
            .expect("token cache")
            .as_mut()
            .expect("cached token")
            .issued_at = std::time::Instant::now()
            .checked_sub(super::REJECTION_RENEWAL)
            .expect("earlier instant");
        control
            .active_user(user)
            .await
            .expect("renewed service token");
        assert_eq!(server.join().expect("join test HTTP server"), 2);
    }

    #[tokio::test]
    async fn device_lookup_without_management_owner_cannot_fall_back_to_idp() {
        let control = HostedControlPlane::new("http://127.0.0.1:1").expect("unused IdP");
        control
            .get_storage_device_identity(ID.parse().expect("Device ID"))
            .await
            .unwrap_err();
        let endpoint = iroh::SecretKey::generate().public().to_string();
        control
            .get_storage_endpoint_identity(&endpoint)
            .await
            .unwrap_err();
    }

    #[tokio::test]
    async fn selection_device_lookup_rejects_idp_outage() {
        let control_plane =
            HostedControlPlane::new("http://127.0.0.1:1").expect("create test control plane");
        control_plane
            .get_storage_device_identity(ID.parse().expect("valid device ID"))
            .await
            .unwrap_err();
    }

    #[test]
    fn service_urls_require_tls_except_for_loopback() {
        for url in ["http://localhost/idp", "http://127.0.0.1:3000/idp"] {
            normalize_service_url(url).unwrap();
        }
        normalize_service_url("https://idp.example/idp").unwrap();
        for url in [
            "http://idp.example",
            "http://user:secret@localhost/idp",
            "https://idp.example/idp?token=secret",
            "https://idp.example/idp#fragment",
            "ftp://idp.example/idp",
        ] {
            assert!(normalize_service_url(url).is_err(), "accepted {url}");
        }
    }

    #[test]
    fn issuer_is_independent_of_api_base() {
        let issuer = idp_service::oauth2::config::OAuth2Config::default().issuer;
        let control_plane = HostedControlPlane::new_with_issuer("https://api.example", &issuer)
            .expect("create control plane with distinct issuer");
        let mut signed_claims = claims();
        signed_claims.iss = issuer.clone();
        control_plane.check_issuer(&signed_claims).unwrap();
        signed_claims.iss = "https://api.example".into();
        assert!(control_plane.check_issuer(&signed_claims).is_err());
        let other_api = HostedControlPlane::new_with_issuer("https://other-api.example", &issuer)
            .expect("create control plane with different API base");
        assert!(other_api.check_issuer(&signed_claims).is_err());
        signed_claims.iss = issuer;
        other_api.check_issuer(&signed_claims).unwrap();
    }

    #[test]
    fn rejects_invalid_issuers() {
        for issuer in [
            "",
            "not-a-url",
            "ftp://idp.example",
            "https://",
            "https://idp.example/?x=1",
            "https://idp.example/#fragment",
            "https://user@idp.example",
        ] {
            assert!(
                HostedControlPlane::new_with_issuer("https://api.example", issuer).is_err(),
                "accepted issuer {issuer}"
            );
        }
        HostedControlPlane::new_with_issuer("ftp://api.example", "https://idp.example")
            .unwrap_err();
    }

    #[test]
    fn accepts_only_http_control_plane_urls() {
        let control_plane = HostedControlPlane::new("https://lidp.example/")
            .expect("create control plane using API URL as issuer");
        let mut signed_claims = claims();
        signed_claims.iss = "https://lidp.example".into();
        control_plane.check_issuer(&signed_claims).unwrap();
        HostedControlPlane::new("https://lidp.example").unwrap();
        HostedControlPlane::new("ftp://lidp.example").unwrap_err();
        HostedControlPlane::new("https://lidp.example/?x=1").unwrap_err();
    }
}
