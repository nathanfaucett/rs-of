#![allow(
    clippy::map_err_ignore,
    reason = "error conversion without original error preservation"
)]
#![allow(clippy::absolute_paths, reason = "fully qualified external paths")]
#![allow(clippy::must_use_candidate, reason = "builder pattern returns Self")]
#![allow(
    clippy::return_self_not_must_use,
    reason = "builder pattern returns Self"
)]
#![allow(
    clippy::missing_errors_doc,
    reason = "errors are propagated via Result"
)]
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};

use iroh::EndpointId;
use of_device_client::apis::{
    configuration::Configuration,
    default_api::{
        LookupDeviceEndpointParams, LookupDeviceIdentityParams, list_approved_device_endpoints,
        lookup_device_endpoint, lookup_device_identity,
    },
};
use of_idp_client::apis::default_api::{TokenParams, token};
use of_model::contract::{token_response::TokenResponse, token_type::TokenType};
use of_model::{
    device::contract::{
        approved_device_endpoints::ApprovedDeviceEndpoints,
        device_endpoint_identity::DeviceEndpointIdentity,
    },
    id::Id,
};
use reqwest::{Client, Url, redirect::Policy};

const MAX_RESPONSE_SIZE: usize = 64 * 1024;
const RENEWAL_MARGIN: Duration = Duration::from_secs(15);
const REJECTION_RENEWAL: Duration = Duration::from_secs(5);
const SERVICE_SCOPES: &str = "management.device.list management.device.lookup";

#[derive(Clone)]
pub struct DeviceClient {
    device_base_url: Url,
    idp_base_url: Url,
    client_id: String,
    client_secret: String,
    issuer: String,
    audience: String,
    client: Client,
    cached_token: Arc<Mutex<Option<CachedToken>>>,
}

struct CachedToken {
    value: String,
    valid_until: SystemTime,
    issued_at: Instant,
}

impl DeviceClient {
    pub fn with_http_client(mut self, client: Client) -> Self {
        self.client = client;
        self
    }
    pub fn new(
        device_api_base: &str,
        idp_api_base: &str,
        client_id: &str,
        client_secret: &str,
        issuer: &str,
        audience: &str,
    ) -> Result<Self, String> {
        if client_id.trim().is_empty() || client_secret.is_empty() || audience.trim().is_empty() {
            return Err("Device OAuth client ID, secret and audience are required".to_owned());
        }
        let issuer = validate_http_url(issuer, "IdP issuer URL")?;
        let device_base_url = normalize_base_url(device_api_base, "Device API URL")?;
        let idp_base_url = normalize_base_url(idp_api_base, "IdP API URL")?;
        let client = Client::builder()
            .tls_built_in_native_certs(true)
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(10))
            .redirect(Policy::none())
            .build()
            .map_err(|_| "could not create Device HTTP client".to_owned())?;
        Ok(Self {
            device_base_url,
            idp_base_url,
            client_id: client_id.to_owned(),
            client_secret: client_secret.to_owned(),
            issuer: issuer.to_string().trim_end_matches('/').to_owned(),
            audience: audience.to_owned(),
            client,
            cached_token: Arc::new(Mutex::new(None)),
        })
    }

    fn cached_service_token(&self) -> Result<Option<String>, String> {
        Ok(self
            .cached_token
            .lock()
            .map_err(|_error| "Management service token cache is unavailable".to_owned())?
            .as_ref()
            .filter(|token| {
                token
                    .valid_until
                    .duration_since(SystemTime::now())
                    .is_ok_and(|remaining| remaining > RENEWAL_MARGIN)
            })
            .map(|token| token.value.clone()))
    }

    async fn service_access_token(&self) -> Result<String, String> {
        if let Some(token) = self.cached_service_token()? {
            return Ok(token);
        }
        let configuration = of_idp_client::apis::configuration::Configuration {
            base_path: self.idp_base_url.as_str().trim_end_matches('/').to_owned(),
            client: self.client.clone(),
            response_limit: MAX_RESPONSE_SIZE,
            ..Default::default()
        };
        let response = token(
            &configuration,
            TokenParams {
                grant_type: Some("client_credentials".to_owned()),
                client_id: Some(self.client_id.clone()),
                client_secret: Some(self.client_secret.clone()),
                scope: Some(SERVICE_SCOPES.to_owned()),
                audience: Some(self.audience.clone()),
                ..Default::default()
            },
        )
        .await
        .map_err(|_| {
            "IdP token endpoint is unavailable or rejected the Storage service client".to_owned()
        })?;
        let token: TokenResponse = serde_json::from_value(
            serde_json::to_value(response).map_err(|_| "invalid IdP token response".to_owned())?,
        )
        .map_err(|_| "invalid IdP token response".to_owned())?;
        if token.token_type != TokenType::Bearer
            || token.issuer.as_deref() != Some(self.issuer.as_str())
            || !token.scope.as_deref().is_some_and(|granted| {
                let granted = granted.split_ascii_whitespace().collect::<Vec<_>>();
                SERVICE_SCOPES
                    .split_ascii_whitespace()
                    .all(|required| granted.contains(&required))
            })
        {
            return Err("IdP returned an unauthorized Storage service token".to_owned());
        }
        let expires_in = token
            .expires_in
            .ok_or_else(|| "IdP service token has no expiry".to_owned())?;
        let valid_until = SystemTime::now()
            .checked_add(Duration::from_secs(expires_in))
            .ok_or_else(|| "IdP service token expiry is invalid".to_owned())?;
        let value = token.access_token.0;
        *self
            .cached_token
            .lock()
            .map_err(|_| "Management service token cache is unavailable".to_owned())? =
            Some(CachedToken {
                value: value.clone(),
                valid_until,
                issued_at: Instant::now(),
            });
        Ok(value)
    }

    /// Forgets a rejected service token so an issuer key rotation does not outlast it.
    ///
    /// Returns `false` for a recent token, so a misconfigured service does not renew on every call.
    fn discard_rejected_token(&self, rejected: &str) -> bool {
        self.cached_token.lock().is_ok_and(|mut cached| {
            cached
                .take_if(|token| {
                    token.value == rejected && token.issued_at.elapsed() >= REJECTION_RENEWAL
                })
                .is_some()
        })
    }

    /// Runs an authenticated Device request and renews a rejected service token once.
    async fn authorized<T, E, F>(
        &self,
        request: impl Fn(Configuration) -> F,
    ) -> Result<Result<T, of_device_client::apis::Error<E>>, String>
    where
        F: Future<Output = Result<T, of_device_client::apis::Error<E>>>,
    {
        let token = self.service_access_token().await?;
        let response = request(self.configuration(token.clone())).await;
        if matches!(
            &response,
            Err(of_device_client::apis::Error::ResponseError(rejection))
                if rejection.status == reqwest::StatusCode::UNAUTHORIZED
        ) && self.discard_rejected_token(&token)
        {
            let token = self.service_access_token().await?;
            return Ok(request(self.configuration(token)).await);
        }
        Ok(response)
    }

    pub async fn approved_device_endpoints(&self) -> Result<Vec<String>, String> {
        let response = self
            .authorized(|configuration| async move {
                list_approved_device_endpoints(&configuration).await
            })
            .await?
            .map_err(|_| "Management endpoint list is unavailable or denied".to_owned())?;
        let response: ApprovedDeviceEndpoints = serde_json::from_value(
            serde_json::to_value(response)
                .map_err(|_| "invalid Management endpoint list response".to_owned())?,
        )
        .map_err(|_| "invalid Management endpoint list response".to_owned())?;
        let mut seen = HashSet::with_capacity(response.endpoint_ids.len());
        for endpoint in &response.endpoint_ids {
            let parsed = endpoint
                .parse::<EndpointId>()
                .map_err(|_| "Management returned an invalid endpoint ID".to_owned())?;
            if parsed.to_string() != *endpoint || !seen.insert(parsed) {
                return Err(
                    "Management returned a noncanonical or duplicate endpoint ID".to_owned(),
                );
            }
        }
        Ok(response.endpoint_ids)
    }

    pub async fn device_identity(&self, device_id: Id) -> Result<DeviceEndpointIdentity, String> {
        self.device_identity_for_selection(device_id)
            .await
            .map_err(|error| match error {
                DeviceIdentityFailure::NotFound => "approved Device was not found".to_owned(),
                DeviceIdentityFailure::Forbidden => "Device policy denied access".to_owned(),
                DeviceIdentityFailure::Unavailable => {
                    "approved Device configuration is unavailable".to_owned()
                }
            })
    }

    pub(crate) async fn device_identity_for_selection(
        &self,
        device_id: Id,
    ) -> Result<DeviceEndpointIdentity, DeviceIdentityFailure> {
        if device_id.is_nil() {
            return Err(DeviceIdentityFailure::NotFound);
        }
        let response = self
            .authorized(|configuration| async move {
                lookup_device_identity(
                    &configuration,
                    LookupDeviceIdentityParams {
                        device_id: device_id.to_string(),
                    },
                )
                .await
            })
            .await
            .map_err(|_| DeviceIdentityFailure::Unavailable)?
            .map_err(classify_device_lookup_error)?;
        let identity =
            parse_device_identity(response).map_err(|_| DeviceIdentityFailure::Unavailable)?;
        validate_device_identity(identity, Some(device_id), None)
            .map_err(|_| DeviceIdentityFailure::Unavailable)
    }

    pub(crate) async fn endpoint_identity(
        &self,
        endpoint_id: EndpointId,
    ) -> Result<DeviceEndpointIdentity, DeviceIdentityFailure> {
        let response = self
            .authorized(|configuration| async move {
                lookup_device_endpoint(
                    &configuration,
                    LookupDeviceEndpointParams {
                        endpoint_id: endpoint_id.to_string(),
                    },
                )
                .await
            })
            .await
            .map_err(|_| DeviceIdentityFailure::Unavailable)?
            .map_err(classify_device_lookup_error)?;
        let identity =
            parse_device_identity(response).map_err(|_| DeviceIdentityFailure::Unavailable)?;
        validate_device_identity(identity, None, Some(endpoint_id))
            .map_err(|_| DeviceIdentityFailure::Unavailable)
    }

    fn configuration(&self, token: String) -> Configuration {
        Configuration {
            base_path: self
                .device_base_url
                .as_str()
                .trim_end_matches('/')
                .to_owned(),
            client: self.client.clone(),
            response_limit: MAX_RESPONSE_SIZE,
            bearer_access_token: Some(token),
            ..Default::default()
        }
    }
}

#[allow(
    clippy::redundant_pub_crate,
    reason = "public enum for error classification"
)]
#[derive(Clone, Copy)]
pub(crate) enum DeviceIdentityFailure {
    NotFound,
    Forbidden,
    Unavailable,
}

fn classify_device_lookup_error<E>(
    error: of_device_client::apis::Error<E>,
) -> DeviceIdentityFailure {
    match error {
        of_device_client::apis::Error::ResponseError(response)
            if response.status == reqwest::StatusCode::NOT_FOUND =>
        {
            DeviceIdentityFailure::NotFound
        }
        of_device_client::apis::Error::ResponseError(response)
            if response.status == reqwest::StatusCode::FORBIDDEN =>
        {
            DeviceIdentityFailure::Forbidden
        }
        _ => DeviceIdentityFailure::Unavailable,
    }
}

fn parse_device_identity(
    response: of_device_client::models::DeviceEndpointIdentity,
) -> Result<DeviceEndpointIdentity, String> {
    serde_json::from_value(
        serde_json::to_value(response)
            .map_err(|_| "invalid Device endpoint configuration".to_owned())?,
    )
    .map_err(|_| "invalid Device endpoint configuration".to_owned())
}

fn validate_device_identity(
    identity: DeviceEndpointIdentity,
    expected_device: Option<Id>,
    expected_endpoint: Option<EndpointId>,
) -> Result<DeviceEndpointIdentity, String> {
    let endpoint = identity
        .endpoint_id
        .parse::<EndpointId>()
        .map_err(|_| "Device returned an invalid endpoint ID".to_owned())?;
    if identity.device_id.is_nil()
        || identity.endpoint_id != endpoint.to_string()
        || expected_device.is_some_and(|expected| identity.device_id != expected)
        || expected_endpoint.is_some_and(|expected| endpoint != expected)
    {
        return Err("Device returned a mismatched endpoint configuration".to_owned());
    }
    Ok(identity)
}

fn normalize_base_url(value: &str, description: &str) -> Result<Url, String> {
    let mut url = validate_http_url(value, description)?;
    if !url.path().ends_with('/') {
        let path = format!("{}/", url.path());
        url.set_path(&path);
    }
    Ok(url)
}

fn validate_http_url(value: &str, description: &str) -> Result<Url, String> {
    let url = Url::parse(value).map_err(|_| format!("invalid {description}"))?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || (url.scheme() == "http" && !is_loopback(&url))
    {
        return Err(format!("{description} must use HTTPS except for loopback"));
    }
    Ok(url)
}

fn is_loopback(url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };

    use crate::device_client::DeviceClient;

    const CLIENT_ID: &str = "storage-service";
    const CLIENT_SECRET: &str = "test-secret";
    const ISSUER: &str = "https://idp.example";
    const AUDIENCE: &str = "https://device-api.example";

    #[tokio::test]
    async fn issuer_rotation_renews_the_rejected_service_token() {
        use axum::{
            Json,
            http::{HeaderMap, StatusCode},
            routing::{get, post},
        };
        use std::{
            sync::atomic::{AtomicUsize, Ordering},
            time::Instant,
        };

        let issued = AtomicUsize::new(0);
        let issued = std::sync::Arc::new(issued);
        let app = axum::Router::new()
            .route(
                "/idp/oauth2/token",
                post(move || async move {
                    let number = issued.fetch_add(1, Ordering::SeqCst);
                    Json(serde_json::json!({
                        "access_token": format!("service-{number}"), "token_type": "Bearer",
                        "expires_in": 3600,
                        "scope": "management.device.list management.device.lookup", "iss": ISSUER
                    }))
                }),
            )
            .route(
                "/device/devices/endpoints",
                get(|headers: HeaderMap| async move {
                    if headers["authorization"] == "Bearer service-1" {
                        Ok(Json(serde_json::json!({ "endpointIds": [] })))
                    } else {
                        Err(StatusCode::UNAUTHORIZED)
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind Device API");
        let base = format!(
            "http://{}",
            listener.local_addr().expect("Device API address")
        );
        let server =
            tokio::spawn(
                async move { axum::serve(listener, app).await.expect("serve Device API") },
            );
        let client = DeviceClient::new(
            &format!("{base}/device"),
            &format!("{base}/idp"),
            CLIENT_ID,
            CLIENT_SECRET,
            ISSUER,
            AUDIENCE,
        )
        .expect("Device client");
        client.approved_device_endpoints().await.unwrap_err();
        client
            .cached_token
            .lock()
            .expect("token cache")
            .as_mut()
            .expect("cached token")
            .issued_at = Instant::now()
            .checked_sub(super::REJECTION_RENEWAL)
            .expect("earlier instant");
        assert_eq!(
            client
                .approved_device_endpoints()
                .await
                .expect("renewed service token"),
            Vec::<String>::new()
        );
        server.abort();
    }

    #[tokio::test]
    async fn approved_endpoints_require_device_list_in_service_token() {
        use axum::{Json, routing::post};

        let app = axum::Router::new().route(
            "/idp/oauth2/token",
            post(|| async {
                Json(serde_json::json!({
                    "access_token": "service-token", "token_type": "Bearer", "expires_in": 300,
                    "scope": "management.device.lookup", "iss": ISSUER
                }))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind token API");
        let base = format!(
            "http://{}",
            listener.local_addr().expect("token API address")
        );
        let server =
            tokio::spawn(async move { axum::serve(listener, app).await.expect("serve token API") });
        let client = DeviceClient::new(
            &format!("{base}/device"),
            &format!("{base}/idp"),
            CLIENT_ID,
            CLIENT_SECRET,
            ISSUER,
            AUDIENCE,
        )
        .expect("authenticated Management client");
        assert_eq!(
            client
                .approved_device_endpoints()
                .await
                .expect_err("missing list permission"),
            "IdP returned an unauthorized Storage service token"
        );
        server.abort();
        let _ = server.await;
    }

    #[tokio::test]
    async fn approved_endpoints_use_authenticated_device_and_validate_current_response() {
        use std::sync::{Arc, Mutex};

        use axum::{
            Json,
            extract::State,
            http::{HeaderMap, StatusCode},
            routing::{get, post},
        };

        let remote = iroh::SecretKey::from_bytes(&[7; 32]).public().to_string();
        let evidence = Arc::new(Mutex::new((
            StatusCode::OK,
            serde_json::json!({
                "endpointIds": [remote.clone()]
            })
            .to_string(),
        )));
        let app = axum::Router::new()
            .route(
                "/idp/oauth2/token",
                post(|body: String| async move {
                    assert!(body.contains("scope=management.device.list"));
                    assert!(body.contains("management.device.lookup"));
                    assert!(body.contains("client_id=storage-service"));
                    assert!(body.contains("client_secret=test-secret"));
                    assert!(body.contains("audience=https%3A%2F%2Fdevice-api.example"));
                    assert!(!body.contains("idp.device"));
                    Json(serde_json::json!({
                        "access_token": "service-token", "token_type": "Bearer", "expires_in": 300,
                        "scope": "management.device.list management.device.lookup",
                        "iss": ISSUER
                    }))
                }),
            )
            .route(
                "/device/devices/endpoints",
                get(
                    |State(evidence): State<Arc<Mutex<(StatusCode, String)>>>,
                     headers: HeaderMap| async move {
                        assert_eq!(headers["authorization"], "Bearer service-token");
                        assert!(!headers.contains_key("client_secret"));
                        {
                            let (status, body) =
                                evidence.lock().expect("current endpoint evidence").clone();
                            (
                                status,
                                [(axum::http::header::CONTENT_TYPE, "application/json")],
                                body,
                            )
                        }
                    },
                ),
            )
            .with_state(evidence.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind owner API");
        let base = format!("http://{}", listener.local_addr().expect("owner address"));
        let server =
            tokio::spawn(async move { axum::serve(listener, app).await.expect("serve owner API") });
        let client = DeviceClient::new(
            &format!("{base}/device"),
            &format!("{base}/idp"),
            CLIENT_ID,
            CLIENT_SECRET,
            ISSUER,
            AUDIENCE,
        )
        .expect("authenticated Management client");
        assert_eq!(
            client
                .approved_device_endpoints()
                .await
                .expect("approved remote endpoint"),
            vec![remote.clone()]
        );
        for body in [
            serde_json::json!({"endpointIds": [remote.clone(), remote.clone()]}).to_string(),
            serde_json::json!({"endpointIds": [remote.to_uppercase()]}).to_string(),
            serde_json::json!({"endpointIds": ["invalid"]}).to_string(),
            serde_json::json!({"endpointIds": [remote.clone(), "invalid"], "unexpected": true})
                .to_string(),
            "{}".to_owned(),
            " ".repeat(65_537),
        ] {
            *evidence.lock().expect("replace endpoint evidence") = (StatusCode::OK, body);
            client.approved_device_endpoints().await.unwrap_err();
        }
        for status in [
            StatusCode::UNAUTHORIZED,
            StatusCode::FORBIDDEN,
            StatusCode::SERVICE_UNAVAILABLE,
            StatusCode::FOUND,
        ] {
            *evidence.lock().expect("replace endpoint denial") = (status, "{}".into());
            client.approved_device_endpoints().await.unwrap_err();
        }
        *evidence.lock().expect("learn endpoint revocation") =
            (StatusCode::OK, r#"{"endpointIds":[]}"#.into());
        assert_eq!(
            client
                .approved_device_endpoints()
                .await
                .expect("current empty membership"),
            [] as [std::string::String; 0]
        );
        server.abort();
        let _ = server.await;
    }

    #[test]
    fn validates_service_urls_and_credentials() {
        DeviceClient::new(
            "http://127.0.0.1:3000/device",
            "http://127.0.0.1:3000/idp",
            CLIENT_ID,
            CLIENT_SECRET,
            ISSUER,
            AUDIENCE,
        )
        .unwrap();
        assert!(
            DeviceClient::new(
                "http://device.example",
                "https://idp.example",
                CLIENT_ID,
                CLIENT_SECRET,
                ISSUER,
                AUDIENCE,
            )
            .is_err()
        );
        assert!(
            DeviceClient::new(
                "https://device.example",
                "https://idp.example",
                CLIENT_ID,
                CLIENT_SECRET,
                "http://issuer.example",
                AUDIENCE,
            )
            .is_err()
        );
        assert!(
            DeviceClient::new(
                "https://device.example",
                "https://idp.example",
                "",
                CLIENT_SECRET,
                ISSUER,
                AUDIENCE,
            )
            .is_err()
        );
    }

    #[tokio::test]
    async fn reacquires_expired_service_token() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test HTTP server");
        let address = listener.local_addr().expect("read test HTTP address");
        let server = thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().expect("accept token request");
                let mut request = [0; 4096];
                let length = stream.read(&mut request).expect("read token request");
                let request = String::from_utf8_lossy(&request[..length]).into_owned();
                assert!(request.starts_with("POST /idp/oauth2/token HTTP/1.1"));
                let body = r#"{"access_token":"service-token","token_type":"Bearer","expires_in":0,"scope":"management.device.list management.device.lookup","iss":"https://idp.example"}"#;
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).expect("write token response");
            }
        });
        let client = DeviceClient::new(
            "http://127.0.0.1:3000/device",
            &format!("http://{address}/idp"),
            CLIENT_ID,
            CLIENT_SECRET,
            ISSUER,
            AUDIENCE,
        )
        .expect("create test Management client");

        assert_eq!(
            client.service_access_token().await.expect("first token"),
            "service-token"
        );
        assert_eq!(
            client.service_access_token().await.expect("renewed token"),
            "service-token"
        );
        server.join().expect("join test HTTP server");
    }

    #[tokio::test]
    async fn rejects_token_endpoint_redirects() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind token endpoint");
        let address = listener.local_addr().expect("read token endpoint address");
        let redirect_listener = TcpListener::bind("127.0.0.1:0").expect("bind redirect target");
        redirect_listener
            .set_nonblocking(true)
            .expect("make redirect target nonblocking");
        let redirect_address = redirect_listener
            .local_addr()
            .expect("read redirect target address");
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept token request");
            crate::execution_test_support::read_http_request(&mut stream);
            write!(
                stream,
                "HTTP/1.1 302 Found\r\nLocation: http://{redirect_address}/stolen\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
            .expect("write redirect response");
        });
        let client = DeviceClient::new(
            "http://127.0.0.1:3000/device",
            &format!("http://{address}/idp"),
            CLIENT_ID,
            CLIENT_SECRET,
            ISSUER,
            AUDIENCE,
        )
        .expect("create test Management client");

        client.service_access_token().await.unwrap_err();
        server.join().expect("join test HTTP server");
        assert!(matches!(
            redirect_listener.accept(),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock
        ));
    }

    #[tokio::test]
    async fn rejects_oversized_token_response_without_caching() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test HTTP server");
        let address = listener.local_addr().expect("read test HTTP address");
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept token request");
            crate::execution_test_support::read_http_request(&mut stream);
            let mut body = r#"{"access_token":"service-token","token_type":"Bearer","expires_in":3600,"scope":"management.device.list management.device.lookup","iss":"https://idp.example"}"#.to_owned();
            body.push_str(&" ".repeat(65_537 - body.len()));
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
                .expect("write oversized token response");
        });
        let client = DeviceClient::new(
            "http://127.0.0.1:3000/device",
            &format!("http://{address}/idp"),
            CLIENT_ID,
            CLIENT_SECRET,
            ISSUER,
            AUDIENCE,
        )
        .expect("create test Management client");

        client.service_access_token().await.unwrap_err();
        assert!(
            client
                .cached_token
                .lock()
                .expect("lock token cache")
                .is_none()
        );
        server.join().expect("join test HTTP server");
    }

    #[tokio::test]
    async fn rejects_service_token_acquisition_without_caching() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test HTTP server");
        let address = listener.local_addr().expect("read test HTTP address");
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept token request");
            crate::execution_test_support::read_http_request(&mut stream);
            let body = r#"{"error":"invalid_client"}"#;
            write!(stream, "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).expect("write token rejection");
        });
        let client = DeviceClient::new(
            "http://127.0.0.1:3000/device",
            &format!("http://{address}/idp"),
            CLIENT_ID,
            CLIENT_SECRET,
            ISSUER,
            AUDIENCE,
        )
        .expect("create test Management client");

        client.service_access_token().await.unwrap_err();
        assert!(
            client
                .cached_token
                .lock()
                .expect("lock token cache")
                .is_none()
        );
        server.join().expect("join test HTTP server");
    }

    #[test]
    fn retains_service_prefixes() {
        let client = DeviceClient::new(
            "http://127.0.0.1:3000/device",
            "http://127.0.0.1:3000/idp",
            CLIENT_ID,
            CLIENT_SECRET,
            ISSUER,
            AUDIENCE,
        )
        .expect("valid client configuration");
        assert_eq!(
            client
                .device_base_url
                .join("devices/endpoints")
                .expect("join approved Device endpoints")
                .path(),
            "/device/devices/endpoints"
        );
        assert_eq!(
            client
                .idp_base_url
                .join("oauth2/token")
                .expect("join token route")
                .path(),
            "/idp/oauth2/token"
        );
    }
}
