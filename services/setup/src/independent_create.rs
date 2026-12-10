use crate::canonical_openapi_router;
use crate::independent_exchange::{OutstandingChallenge, random_capability};
use crate::setup_files::{present, private_options, read_private, sync_ancestry};
use crate::setup_server::serve_setup;
use crate::independent_exchange;
use crate::independent_openapi::OwnerSetupStatus;
use crate::{
    IndependentCreateIntent, IndependentCreateRequest, IndependentOwnerPublic,
    IndependentSetupHost, SetupAdmission,
    setup_origin, setup_origin_guard,
};
use axum::{
    Json, Router,
    extract::{Request, State},
    http::{
        HeaderMap, HeaderValue, Method, StatusCode,
        header::{AUTHORIZATION, CONTENT_TYPE},
    },
    middleware,
    response::{IntoResponse, Response},
    routing::get,
};
use of_idp_client::apis::configuration::Configuration;
use of_idp_client::apis::owner_setup_api::owner_setup_owner_public;
use serde::{Serialize, de::DeserializeOwned};
use std::{
    env,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    pin::Pin,
    process,
    sync::{Arc, RwLock, Weak},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use std::future;
use tokio::sync::{Mutex, mpsc};
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;
use tower_http::cors::CorsLayer;

pub type IndependentRegistrar = Arc<
    dyn Fn(serde_json::Value) -> Pin<Box<dyn Future<Output = io::Result<()>> + Send>> + Send + Sync,
>;
pub type IndependentSecretLoader = Arc<dyn Fn(&str) -> io::Result<String> + Send + Sync>;
type IndependentReadiness = Arc<
    dyn Fn(IndependentCreateControl) -> Pin<Box<dyn Future<Output = io::Result<()>> + Send>>
        + Send
        + Sync,
>;

#[allow(missing_debug_implementations, reason = "contains non-Debug fields")]
pub struct IndependentCreateCommand {
    pub intent: IndependentCreateIntent,
    pub password: Option<String>,
    pub cancellation: CancellationToken,
    headers: HeaderMap,
}

pub(crate) struct CreateLifecycle {
    pub(crate) intent: Option<IndependentCreateIntent>,
    pub(crate) active: Option<CancellationToken>,
    pub(crate) view: &'static str,
    pub(crate) public: Option<IndependentOwnerPublic>,
    pub(crate) registrar: Option<IndependentRegistrar>,
    pub(crate) loader: Option<IndependentSecretLoader>,
    pub(crate) challenges: Vec<OutstandingChallenge>,
}

impl CreateLifecycle {
    fn cancel_active(&mut self) -> bool {
        let Some(active) = self.active.as_ref() else {
            return false;
        };
        active.cancel();
        self.challenges.clear();
        self.view = "unfinished";
        true
    }
}

pub(crate) struct CreateShared {
    pub(crate) owner: String,
    pub(crate) base: String,
    proxy_origin: Option<String>,
    pub(crate) directory: PathBuf,
    pub(crate) admission: Arc<SetupAdmission>,
    pub(crate) lifecycle: Mutex<CreateLifecycle>,
    local_peers: RwLock<Option<[Weak<Self>; 3]>>,
    normal: RwLock<Option<Router>>,
    readiness: RwLock<Option<IndependentReadiness>>,
    commands: mpsc::Sender<IndependentCreateCommand>,
    pub(crate) shutdown: CancellationToken,
    pub(crate) client: reqwest::Client,
}

#[derive(Clone)]
#[allow(missing_debug_implementations, reason = "contains non-Debug fields")]
pub struct IndependentCreateControl(pub(crate) Arc<CreateShared>);

#[allow(missing_debug_implementations, reason = "contains non-Debug fields")]
pub struct IndependentCreateHost {
    host: IndependentSetupHost,
    control: IndependentCreateControl,
}

impl IndependentSetupHost {
    /// Convert this setup host into an independent create host with a command channel.
    ///
    /// # Errors
    /// Returns an error if the admission state is inconsistent, the base path
    /// disagrees, or required worker evidence is missing.
    pub fn into_create(
        self,
        shutdown: CancellationToken,
    ) -> io::Result<(
        IndependentCreateHost,
        mpsc::Receiver<IndependentCreateCommand>,
    )> {
        let intent = self
            .admission
            .host_intent()
            .map_err(io::Error::other)?
            .map(|value| serde_json::from_str::<IndependentCreateIntent>(&value))
            .transpose()?;
        let base = self.base()?;
        let proxy_origin = self.settings.proxy_origin.clone();
        if let Some(intent) = intent.as_ref() {
            intent.canonical()?;
            if intent.base(&self.settings.owner)? != base
                || !matches_proxy_intent(proxy_origin.as_deref(), intent)
            {
                return Err(io::Error::other("retained owner base disagrees"));
            }
        }
        let directory = self.settings.domain.with_extension("setup-host");
        let record = directory.join("worker.json");
        if present(&record)? && intent.is_none() {
            return Err(io::Error::other(
                "worker evidence has no exact admitted operation",
            ));
        }
        if (present(&self.settings.domain)? || present(&directory.join("initialized.json"))?)
            && !present(&record)?
        {
            return Err(io::Error::other(
                "initialized owner has no exact worker evidence",
            ));
        }
        if self.admission.is_retired().map_err(io::Error::other)?
            && (!present(&record)? || intent.is_none())
        {
            return Err(io::Error::other("retired setup has missing owner evidence"));
        }
        let view = if intent.is_some() {
            "unfinished"
        } else {
            "awaiting_choice"
        };
        let (commands, receiver) = mpsc::channel(1);
        let shared = Arc::new(CreateShared {
            owner: self.settings.owner.clone(),
            base,
            proxy_origin,
            directory,
            admission: Arc::clone(&self.admission),
            lifecycle: Mutex::new(CreateLifecycle {
                intent,
                active: None,
                view,
                public: None,
                registrar: None,
                loader: None,
                challenges: Vec::new(),
            }),
            local_peers: RwLock::new(None),
            normal: RwLock::new(None),
            readiness: RwLock::new(None),
            commands,
            shutdown,
            client: self.http_client()?,
        });
        Ok((
            IndependentCreateHost {
                host: self,
                control: IndependentCreateControl(shared),
            },
            receiver,
        ))
    }
}

impl IndependentCreateHost {
    #[must_use]
    pub fn control(&self) -> IndependentCreateControl {
        self.control.clone()
    }
    /// Build the router with the default setup origin.
    ///
    /// # Panics
    /// Panics if the host origin is invalid (should be validated at setup).
    pub fn router(&self) -> Router {
        let origin = setup_origin(&self.host.settings.origin).expect("validated host origin");
        self.router_with_api_origins([origin])
    }

    /// Select browser origins for normal APIs without changing owner setup admission.
    ///
    /// # Panics
    /// Panics if the host origin is invalid (should be validated at setup).
    pub fn router_with_api_origins(
        &self,
        origins: impl IntoIterator<Item = HeaderValue>,
    ) -> Router {
        let origin = setup_origin(&self.host.settings.origin).expect("validated host origin");
        let setup_cors = CorsLayer::new()
            .allow_origin(origin.clone())
            .allow_methods([
                Method::GET,
                Method::POST,
                Method::PUT,
                Method::PATCH,
                Method::DELETE,
            ])
            .allow_headers([AUTHORIZATION, CONTENT_TYPE])
            .allow_private_network(true);
        let setup = setup_routes()
            .with_state(self.control.clone())
            .split_for_parts()
            .0
            .merge(canonical_openapi_router(
                self.control.owner(),
                &self.control.0.base,
            ))
            .layer(setup_cors)
            .layer(middleware::from_fn_with_state(
                origin,
                setup_origin_guard,
            ));
        let setup = if self.host.settings.prefix.is_empty() {
            setup
        } else {
            Router::new().nest(&self.host.settings.prefix, setup)
        };
        setup.fallback_service(self.normal_router().layer(api_cors(origins)))
    }

    /// Mount only the normal APIs when the composing host owns setup.
    ///
    /// # Panics
    /// Panics if the checked-in owner contract has no path table.
    pub fn api_router(&self, origins: impl IntoIterator<Item = HeaderValue>) -> Router {
        let mut document = crate::canonical_openapi(self.control.owner(), &self.control.0.base, "");
        document["paths"]
            .as_object_mut()
            .expect("canonical paths")
            .retain(|path, _| !path.starts_with("/setup/owner/"));
        if let Some(schemes) = document["components"]["securitySchemes"].as_object_mut() {
            schemes.remove("setup_code");
        }
        self.normal_router()
            .route(
                &format!("{}/openapi.json", self.host.settings.prefix),
                get(move || async move { Json(document) }),
            )
            .layer(api_cors(origins))
    }

    fn normal_router(&self) -> Router {
        Router::new()
            .fallback(normal)
            .with_state(self.control.clone())
    }
    /// Serve the independent create host.
    ///
    /// # Errors
    /// Returns an error if the native listener fails or the setup server fails.
    pub async fn serve(self) -> io::Result<()> {
        let router = self.router();
        let (tls, address) = self.host.native_listener()?;
        let path = format!("{}/setup/owner/status", self.host.settings.prefix);
        let admission = self.host.admission_path();
        let shutdown = self.control.0.shutdown.clone();
        serve_setup(self, tls, address, router, path, admission, shutdown)
            .await
    }
}

fn api_cors(origins: impl IntoIterator<Item = HeaderValue>) -> CorsLayer {
    CorsLayer::very_permissive()
        .allow_origin(origins.into_iter().collect::<Vec<_>>())
        .allow_private_network(true)
}

impl IndependentCreateControl {
    #[must_use]
    pub fn http_client(&self) -> reqwest::Client {
        self.0.client.clone()
    }
    #[must_use]
    pub fn shutdown_token(&self) -> CancellationToken {
        self.0.shutdown.child_token()
    }
    #[must_use]
    pub fn owner(&self) -> &str {
        &self.0.owner
    }
    #[must_use]
    pub fn directory(&self) -> &Path {
        &self.0.directory
    }
    pub async fn intent(&self) -> Option<IndependentCreateIntent> {
        self.0.lifecycle.lock().await.intent.clone()
    }
    /// Inspect durable setup without exposing an owner's private code.
    ///
    /// # Errors
    /// Fails if the retained admission is unavailable or disagrees with the worker.
    pub async fn local_setup_state(&self) -> io::Result<(Option<IndependentCreateIntent>, bool)> {
        let state = self.0.lifecycle.lock().await;
        let retained = self.0.admission.host_intent().map_err(io::Error::other)?;
        let expected = state
            .intent
            .as_ref()
            .map(IndependentCreateIntent::canonical)
            .transpose()?;
        if retained != expected {
            return Err(io::Error::other("retained owner operation changed"));
        }
        Ok((
            state.intent.clone(),
            self.0.admission.is_retired().map_err(io::Error::other)?,
        ))
    }

    /// Submit from an already authorized host-local coordinator, not from an HTTP route.
    pub async fn submit_local(&self, request: IndependentCreateRequest) -> StatusCode {
        let headers = match self.local_headers() {
            Ok(Some(headers)) => headers,
            Ok(None) => return StatusCode::CONFLICT,
            Err(error) => return error.into_response().status(),
        };
        accept(self.clone(), headers, request).await.status()
    }

    /// Cancel active work for the exact operation, if any. This does not roll back state.
    pub async fn cancel_local(&self, intent: &IndependentCreateIntent) {
        let mut state = self.0.lifecycle.lock().await;
        if state.intent.as_ref() == Some(intent) {
            state.cancel_active();
        }
    }

    fn local_headers(&self) -> Result<Option<HeaderMap>, crate::SetupAdmissionError> {
        Ok(self.0.admission.current_code()?.map(|code| {
            let mut value =
                HeaderValue::from_str(&format!("Setup {code}")).expect("validated code");
            value.set_sensitive(true);
            let mut headers = HeaderMap::new();
            headers.insert(AUTHORIZATION, value);
            headers
        }))
    }

    /// Read the worker record.
    ///
    /// # Errors
    /// Returns an error if the worker record is missing or malformed.
    pub fn read_record<T: DeserializeOwned>(&self) -> io::Result<Option<T>> {
        let path = self.directory().join("worker.json");
        if !present(&path)? {
            if present(&self.directory().join("initialized.json"))? {
                return Err(io::Error::other("initialized owner lost worker evidence"));
            }
            return Ok(None);
        }
        Ok(Some(serde_json::from_slice(&read_private(&path)?)?))
    }
    /// Write the worker record and mark as initialized.
    ///
    /// # Errors
    /// Returns an error if the record cannot be written or initialized state is inconsistent.
    pub fn write_record<T: Serialize>(&self, value: &T) -> io::Result<()> {
        let initialized = self.directory().join("initialized.json");
        if present(&initialized)? {
            if !present(&self.directory().join("worker.json"))? {
                return Err(io::Error::other("initialized owner lost worker evidence"));
            }
        } else {
            self.write_document("initialized.json", &true)?;
        }
        self.write_document("worker.json", value)
    }
    /// Write a document atomically.
    ///
    /// # Errors
    /// Returns an error if the document cannot be written or renamed.
    pub(crate) fn write_document<T: Serialize>(&self, name: &str, value: &T) -> io::Result<()> {
        let path = self.directory().join(format!(
            ".worker-{}",
            random_capability()?
        ));
        let mut file = private_options(true).open(&path)?;
        file.write_all(&serde_json::to_vec(value)?)?;
        file.sync_all()?;
        fs::rename(path, self.directory().join(name))?;
        sync_ancestry(self.directory())
    }
    /// Set the public owner evidence and secret loader.
    ///
    /// # Errors
    /// Returns an error if the public evidence disagrees with the current operation,
    /// the owner differs, or a client registration cannot be confirmed.
    pub async fn set_public(
        &self,
        mut public: IndependentOwnerPublic,
        loader: IndependentSecretLoader,
    ) -> io::Result<()> {
        let mut state = self.0.lifecycle.lock().await;
        if state.intent.as_ref() != Some(&public.operation)
            || public.owner != self.owner()
            || public.clients.iter().any(|r| !r["client_secret"].is_null())
        {
            return Err(io::Error::other(
                "public owner evidence disagrees with exact operation",
            ));
        }
        public.registered.clear();
        for registration in &public.clients {
            if self.registration_confirmed(&public.operation, registration)? {
                public.registered.push(
                    registration["client_id"]
                        .as_str()
                        .ok_or_else(|| io::Error::other("missing Client ID"))?
                        .into(),
                );
            }
        }
        state.public = Some(public);
        state.loader = Some(loader);
        drop(state);
        Ok(())
    }
    pub async fn set_registrar(&self, registrar: IndependentRegistrar) {
        self.0.lifecycle.lock().await.registrar = Some(registrar);
    }
    pub async fn registered(&self, client_id: &str) -> bool {
        self.0
            .lifecycle
            .lock()
            .await
            .public
            .as_ref()
            .is_some_and(|p| p.registered.iter().any(|id| id == client_id))
    }
    /// The supplied control avoids retaining the host in its own observation callback.
    ///
    /// # Errors
    /// Returns an error if the readiness lock is poisoned.
    pub fn set_readiness<F, Check>(&self, check: F) -> io::Result<()>
    where
        F: Fn(Self) -> Check + Send + Sync + 'static,
        Check: Future<Output = io::Result<()>> + Send + 'static,
    {
        *self
            .0
            .readiness
            .write()
            .map_err(|_foo| io::Error::other("owner readiness lock unavailable"))? =
            Some(Arc::new(move |control| Box::pin(check(control))));
        Ok(())
    }
    /// The exact operation only when this owner is serving and passes its current checks.
    pub async fn verified_intent(&self) -> Option<IndependentCreateIntent> {
        self.0.admission.health().ok()?;
        let operation = {
            let state = self.0.lifecycle.lock().await;
            if state.view != "ready" {
                return None;
            }
            state.public.as_ref()?.operation.clone()
        };
        self.check_readiness().await.ok()?;
        Some(operation)
    }

    async fn check_readiness(&self) -> io::Result<()> {
        let check = self
            .0
            .readiness
            .read()
            .map_err(|_foo| io::Error::other("owner readiness lock unavailable"))?
            .clone()
            .ok_or_else(|| io::Error::other("current owner readiness missing"))?;
        if self.0.shutdown.is_cancelled() {
            return Err(io::Error::other("owner is shutting down"));
        }
        check(self.clone()).await
    }
    /// Publish the serving router.
    ///
    /// # Errors
    /// Returns an error if the router lock is poisoned.
    pub fn publish_serving(&self, router: Router) -> io::Result<()> {
        *self
            .0
            .normal
            .write()
            .map_err(|_foo| io::Error::other("owner router lock unavailable"))? = Some(router);
        Ok(())
    }
    /// Restore the serving router and update view.
    ///
    /// # Errors
    /// Returns an error if publishing the router fails or admission check fails.
    pub async fn restore(&self, router: Router) -> io::Result<()> {
        let mut state = self.0.lifecycle.lock().await;
        self.publish_serving(router)?;
        state.view = if self.0.admission.is_retired().map_err(io::Error::other)? {
            "ready"
        } else {
            "unfinished"
        };
        Ok(())
    }
    /// Finish the setup process.
    ///
    /// # Errors
    /// Returns an error if cancelled, write fails, or admission retire fails.
    #[allow(clippy::future_not_send, reason = "record reference is only used before first await")]
    #[allow(clippy::significant_drop_tightening, reason = "lock held for entire operation")]
    pub async fn finish<T: Serialize>(
        &self,
        command: &IndependentCreateCommand,
        router: Router,
        record: &T,
    ) -> io::Result<()> {
        let mut state = self.0.lifecycle.lock().await;
        if command.cancellation.is_cancelled()
            || self.0.shutdown.is_cancelled()
            || state.intent.as_ref() != Some(&command.intent)
        {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "owner setup cancelled before finalization",
            ));
        }
        self.write_record(record)?;
        self.0
            .admission
            .retire(&command.headers, &command.intent.canonical()?)
            .map_err(io::Error::other)?;
        self.publish_serving(router)?;
        state.view = "ready";
        state.active = None;
        state.challenges.clear();
        state.loader = None;
        state.registrar = None;
        Ok(())
    }
    pub async fn unfinished(&self) {
        let mut state = self.0.lifecycle.lock().await;
        if let Some(active) = state.active.take() {
            active.cancel();
        }
        state.view = "unfinished";
        state.challenges.clear();
        state.loader = None;
        state.registrar = None;
    }
    /// Wait for a peer to become available.
    ///
    /// # Errors
    /// Returns an error if cancelled or peer discovery fails.
    pub async fn wait_peer(
        &self,
        intent: &IndependentCreateIntent,
        owner: &str,
        cancellation: &CancellationToken,
    ) -> io::Result<IndependentOwnerPublic> {
        loop {
            if cancellation.is_cancelled() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "owner setup cancelled",
                ));
            }
            match self.peer(intent, owner).await {
                Ok(peer) => return Ok(peer),
                Err(error) if error.kind() == io::ErrorKind::InvalidInput => return Err(error),
                Err(_) => {
                    tokio::select! { () = cancellation.cancelled() => return Err(io::Error::new(io::ErrorKind::Interrupted, "owner setup cancelled")), () = sleep(Duration::from_millis(100)) => () }
                }
            }
        }
    }
    /// Wait for a client to be registered.
    ///
    /// # Errors
    /// Returns an error if cancelled.
    pub async fn wait_registered(
        &self,
        client_id: &str,
        cancellation: &CancellationToken,
    ) -> io::Result<()> {
        loop {
            if cancellation.is_cancelled() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "owner setup cancelled",
                ));
            }
            if self.registered(client_id).await {
                return Ok(());
            }
            tokio::select! { () = cancellation.cancelled() => return Err(io::Error::new(io::ErrorKind::Interrupted, "owner setup cancelled")), () = sleep(Duration::from_millis(50)) => () }
        }
    }
    /// Connect the `IdP`, Device, and Storage controls in any order before starting their workers.
    ///
    /// # Errors
    /// Returns an error if a role is missing, bases repeat, or a control cannot be attached.
    pub fn connect_local(controls: &[Self; 3]) -> io::Result<()> {
        let find = |owner| {
            controls
                .iter()
                .find(|control| control.owner() == owner)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing local owner"))
        };
        let controls = [find("idp")?, find("device")?, find("storage")?];
        let [idp, device, storage] = controls.map(|control| control.0.base.as_str());
        if idp == device || idp == storage || device == storage {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "local owners require distinct bases",
            ));
        }
        let [idp, device, storage] = controls.map(|control| {
            control
                .0
                .local_peers
                .write()
                .map_err(|_foo| io::Error::other("local owner exchange lock unavailable"))
        });
        let mut connections = [idp?, device?, storage?];
        if connections.iter().any(|connection| connection.is_some()) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "local owners already connected",
            ));
        }
        let peers = controls.map(|control| Arc::downgrade(&control.0));
        for connection in &mut connections {
            **connection = Some(peers.clone());
        }
        Ok(())
    }

    /// Returns `None` for independent HTTPS mode, not for a missing local peer.
    ///
    /// # Errors
    /// Returns an error if the requested local peer is not available or its base differs.
    pub fn local_peer(
        &self,
        intent: &IndependentCreateIntent,
        owner: &str,
    ) -> io::Result<Option<Self>> {
        let peers = self
            .0
            .local_peers
            .read()
            .map_err(|_foo| io::Error::other("local owner exchange lock unavailable"))?;
        let Some([idp, device, storage]) = peers.as_ref() else {
            return Ok(None);
        };
        let peer = match owner {
            "idp" => idp,
            "device" => device,
            "storage" => storage,
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid local owner",
                ));
            }
        }
        .upgrade()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "local owner unavailable"))?;
        drop(peers);
        if intent.base(self.owner())? != self.0.base || intent.base(owner)? != peer.base {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "local owner base disagrees with exact operation",
            ));
        }
        Ok(Some(Self(peer)))
    }

    /// Discover a peer's public evidence.
    ///
    /// # Errors
    /// Returns an error if peer discovery fails or evidence disagrees.
    pub async fn peer(
        &self,
        intent: &IndependentCreateIntent,
        owner: &str,
    ) -> io::Result<IndependentOwnerPublic> {
        let public: IndependentOwnerPublic = if let Some(peer) = self.local_peer(intent, owner)? {
            independent_exchange::public(State(peer))
                .await
                .map_err(|status| {
                    io::Error::other(format!("local owner discovery failed: {status}"))
                })?
                .0
        } else {
            let configuration = Configuration {
                base_path: intent.base(owner)?.to_owned(),
                client: self.http_client(),
                response_limit: 65536,
                ..Default::default()
            };
            let response = owner_setup_owner_public(&configuration)
                    .await
                    .map_err(|_foo| {
                        io::Error::other(
                            "owner HTTPS discovery unavailable or operation not admitted",
                        )
                    })?;
            serde_json::from_value(serde_json::to_value(response)?)?
        };
        if public.operation != *intent
            || public.owner != owner
            || public.clients.iter().any(|r| !r["client_secret"].is_null())
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "owner discovery disagrees with exact operation",
            ));
        }
        Ok(public)
    }
}

#[utoipa::path(post, tag = "default", path = "/setup/owner/admission", responses((status = 204, description = "This owner code is currently admitted"), (status = 401, description = "Code invalid or retired"), (status = 503, description = "Admission unavailable")), security(("setup_code" = [])))]
pub(crate) async fn admission(
    State(control): State<IndependentCreateControl>,
    headers: HeaderMap,
) -> Response {
    match control.0.admission.check(&headers) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => error.into_response(),
    }
}
#[utoipa::path(post, tag = "default", path = "/setup/owner/create", request_body = IndependentCreateRequest, responses((status = 202, description = "Exact Create accepted; empty body, not completion"), (status = 400, description = "Invalid tuple or password"), (status = 401, description = "Code invalid or retired"), (status = 409, description = "Conflicting retained operation"), (status = 503, description = "Owner unavailable")), security(("setup_code" = [])))]
pub(crate) async fn create(
    State(control): State<IndependentCreateControl>,
    headers: HeaderMap,
    Json(request): Json<IndependentCreateRequest>,
) -> Response {
    if request.intent.purpose != "create" {
        return StatusCode::BAD_REQUEST.into_response();
    }
    accept(control, headers, request).await
}

fn matches_proxy_intent(origin: Option<&str>, intent: &IndependentCreateIntent) -> bool {
    origin.is_none_or(|origin| {
        ["idp", "device", "storage"]
            .into_iter()
            .all(|owner| intent.base(owner).ok() == Some(format!("{origin}/{owner}").as_str()))
    })
}

#[allow(clippy::significant_drop_tightening, reason = "locks held for critical sections")]
async fn accept(
    control: IndependentCreateControl,
    headers: HeaderMap,
    request: IndependentCreateRequest,
) -> Response {
    if let Err(error) = control.0.admission.check(&headers) {
        return error.into_response();
    }
    let intent = request.intent;
    let Ok(canonical) = intent.canonical() else { return StatusCode::BAD_REQUEST.into_response() };
    if intent.base(control.owner()).ok() != Some(control.0.base.as_str())
        || !matches_proxy_intent(control.0.proxy_origin.as_deref(), &intent)
        || (control.owner() == "idp"
            && request
                .password
                .as_ref()
                .is_none_or(|p| p.len() < 8 || p.len() > 4096))
        || (control.owner() != "idp" && request.password.is_some())
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    #[allow(clippy::significant_drop_tightening, reason = "lock held for entire critical section")]
    let (intent_clone, cancellation) = {
        let mut state = control.0.lifecycle.lock().await;
        if control.0.shutdown.is_cancelled() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        if state
            .intent
            .as_ref()
            .is_some_and(|retained| retained != &intent)
        {
            return StatusCode::CONFLICT.into_response();
        }
        if let Some(active) = state.active.as_ref() {
            return if active.is_cancelled() {
                StatusCode::CONFLICT
            } else {
                StatusCode::ACCEPTED
            }
            .into_response();
        }
        if let Err(error) = control.0.admission.bind(&headers, &canonical) {
            return error.into_response();
        }
        state.intent = Some(intent.clone());
        let cancellation = control.0.shutdown.child_token();
        state.active = Some(cancellation.clone());
        state.view = "creating";
        (intent.clone(), cancellation)
    };
    if control
        .0
        .commands
        .try_send(IndependentCreateCommand {
            intent: intent_clone,
            password: request.password,
            cancellation,
            headers,
        })
        .is_err()
    {
        #[allow(clippy::significant_drop_tightening, reason = "lock held for error recovery")]
        let mut state = control.0.lifecycle.lock().await;
        state.active = None;
        state.view = "unfinished";
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    StatusCode::ACCEPTED.into_response()
}
#[utoipa::path(post, tag = "default", path = "/setup/owner/intent", responses((status = 200, body = IndependentCreateIntent, description = "Exact retained nonsecret operation with authenticated issuer"), (status = 204, description = "No bound operation; empty body"), (status = 401, description = "Code invalid or retired"), (status = 503, description = "Admission unavailable")), security(("setup_code" = [])))]
pub(crate) async fn recover(
    State(control): State<IndependentCreateControl>,
    headers: HeaderMap,
) -> Response {
    match control.0.admission.bound_intent(&headers) {
        Ok(Some(intent)) => serde_json::from_str::<IndependentCreateIntent>(&intent)
            .map_or_else(
                |_| StatusCode::SERVICE_UNAVAILABLE.into_response(),
                |intent| Json(intent).into_response(),
            ),
        Ok(None) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => error.into_response(),
    }
}
#[utoipa::path(post, tag = "default", path = "/setup/owner/cancel", request_body = IndependentCreateIntent, responses((status = 204, description = "Cancellation signaled; not cleanup completion"), (status = 401, description = "Code invalid or retired"), (status = 409, description = "No matching active operation"), (status = 503, description = "Admission unavailable")), security(("setup_code" = [])))]
pub(crate) async fn cancel(
    State(control): State<IndependentCreateControl>,
    headers: HeaderMap,
    Json(intent): Json<IndependentCreateIntent>,
) -> Response {
    if let Err(error) = control.0.admission.check(&headers) {
        return error.into_response();
    }
    let mut state = control.0.lifecycle.lock().await;
    if state.intent.as_ref() != Some(&intent) {
        return StatusCode::CONFLICT.into_response();
    }
    let result = if state.cancel_active() {
        StatusCode::NO_CONTENT.into_response()
    } else {
        StatusCode::CONFLICT.into_response()
    };
    drop(state);
    result
}
#[allow(missing_debug_implementations, reason = "contains non-Debug fields")]
pub struct RequestObservation<'a> {
    phase: &'static str,
    owner: &'a str,
    started: Option<Instant>,
}

impl<'a> RequestObservation<'a> {
    #[must_use]
    /// Start a request observation.
    ///
    /// # Panics
    /// Panics if the system clock is before Unix epoch.
    pub fn start(owner: &'a str, phase: &'static str) -> Self {
        let started = env::var_os("OF_SETUP_TIMEOUT_TIMING").map(|_| {
            eprintln!("seam=owner_request phase={phase}_start owner={owner} pid={} thread={:?} wall_ms={}", process::id(), thread::current().id(), SystemTime::now().duration_since(UNIX_EPOCH).expect("system clock").as_millis());
            Instant::now()
        });
        Self {
            phase,
            owner,
            started,
        }
    }
}

impl Drop for RequestObservation<'_> {
    fn drop(&mut self) {
        if let Some(started) = self.started {
            eprintln!(
                "seam=owner_request phase={}_end owner={} pid={} thread={:?} wall_ms={} elapsed_ms={}",
                self.phase,
                self.owner,
                process::id(),
                thread::current().id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .expect("system clock")
                    .as_millis(),
                started.elapsed().as_millis()
            );
        }
    }
}

#[utoipa::path(get, tag = "default", path = "/setup/owner/status", responses((status = 200, body = OwnerSetupStatus, description = "Owner-local state; no login Client or secret"), (status = 503, description = "Admission unavailable (empty body), or current owner readiness failed (nonsecret status with ready:false)")))]
#[allow(clippy::absolute_paths, reason = "utoipa macro requires full path")]
pub(crate) async fn status(State(control): State<IndependentCreateControl>) -> Response {
    let _observation = RequestObservation::start(control.owner(), "readiness");
    if control.0.admission.health().is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let view = control.0.lifecycle.lock().await.view;
    if env::var_os("OF_SETUP_TIMEOUT_TIMING").is_some() {
        eprintln!(
            "seam=owner_readiness owner={} pid={} phase=lifecycle state={view}",
            control.owner(),
            process::id()
        );
    }
    if view == "ready" {
        let result = observe_request(control.check_readiness(), control.owner(), "readiness").await;
        if env::var_os("OF_SETUP_TIMEOUT_TIMING").is_some() {
            eprintln!(
                "seam=owner_readiness owner={} pid={} phase=current_check error_kind={:?}",
                control.owner(),
                process::id(),
                result.as_ref().err().map(io::Error::kind)
            );
        }
        if result.is_err() {
            return (StatusCode::SERVICE_UNAVAILABLE, Json(serde_json::json!({"stage":"installation", "state":"unavailable", "ready":false, "owners":[control.owner()]}))).into_response();
        }
    }
    Json(serde_json::json!({"stage":"installation", "state":view, "ready":view == "ready", "owners":[control.owner()]})).into_response()
}
async fn normal(State(control): State<IndependentCreateControl>, request: Request) -> Response {
    if request.uri().path().contains("/setup/") {
        return StatusCode::NOT_FOUND.into_response();
    }
    let phase = if request.uri().path().ends_with("/oauth2/token") {
        "token"
    } else if request.uri().path().ends_with("/oauth2/introspect") {
        "introspect"
    } else if request.uri().path().ends_with("/databases") {
        "databases"
    } else {
        "normal"
    };
    let _observation = RequestObservation::start(control.owner(), phase);
    let router = control
        .0
        .normal
        .read()
        .ok()
        .and_then(|normal| normal.clone());
    match router {
        Some(router) => observe_request(router.oneshot(request), control.owner(), phase)
            .await
            .expect("owner router is infallible"),
        None => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}

/// Observe a request future with timing.
///
/// # Panics
/// Panics if the system clock is before Unix epoch.
pub async fn observe_request<F: Future>(future: F, owner: &str, phase: &str) -> F::Output {
    if env::var_os("OF_SETUP_TIMEOUT_TIMING").is_none() {
        return future.await;
    }
    tokio::pin!(future);
    future::poll_fn(|cx| {
        let started = Instant::now();
        let result = future.as_mut().poll(cx);
        if started.elapsed().as_millis() >= 50 {
            eprintln!("seam=owner_poll owner={owner} phase={phase} pid={} thread={:?} wall_ms={} elapsed_ms={} pending={}", process::id(), thread::current().id(), SystemTime::now().duration_since(UNIX_EPOCH).expect("system clock").as_millis(), started.elapsed().as_millis(), result.is_pending());
        }
        result
    }).await
}

#[allow(clippy::absolute_paths, reason = "utoipa types require full paths")]
pub fn setup_routes() -> utoipa_axum::router::OpenApiRouter<IndependentCreateControl> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(status))
        .routes(utoipa_axum::routes!(admission))
        .routes(utoipa_axum::routes!(create))
        .routes(utoipa_axum::routes!(recover))
        .routes(utoipa_axum::routes!(cancel))
        .merge(crate::independent_exchange::routes())
}
