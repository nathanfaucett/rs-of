use std::{
    collections::BTreeMap,
    fs, io,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use axum::{
    Router,
    extract::{Request, State},
    middleware::{self, Next},
    response::Response,
};
use db::{Service, Store};
use rustls_pki_types::{CertificateDer, pem::PemObject};
use serde::Deserialize;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tonic::{
    Status,
    service::Routes,
    transport::{
        Certificate, Identity, Server, ServerTlsConfig,
        server::{TcpConnectInfo, TcpIncoming, TlsConnectInfo},
    },
};

use super::{NodeStores, group, resources::service, stores::check};

const CONFIG: &str = "services.json";
const KEEPALIVE: Duration = Duration::from_secs(20);

/// Relative paths start at the Node root.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    bind: SocketAddr,
    certificate: PathBuf,
    private_key: PathBuf,
    client_ca: PathBuf,
    /// The exact client certificate of each accepted service.
    services: BTreeMap<Service, PathBuf>,
}

type Pins = Arc<Vec<(CertificateDer<'static>, Service)>>;

fn pins(root: &Path, services: &BTreeMap<Service, PathBuf>) -> io::Result<Pins> {
    let mut pins: Vec<(CertificateDer<'static>, Service)> = Vec::new();
    for (&service, path) in services {
        let certificate =
            CertificateDer::from_pem_file(root.join(path)).map_err(io::Error::other)?;
        if pins.iter().any(|(pinned, _)| *pinned == certificate) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "each service requires its own client certificate",
            ));
        }
        pins.push((certificate, service));
    }
    Ok(Arc::new(pins))
}

/// Refuses a request before its store can open.
async fn authorize(State(pins): State<Pins>, request: Request, next: Next) -> Response {
    let service = request
        .extensions()
        .get::<TlsConnectInfo<TcpConnectInfo>>()
        .and_then(TlsConnectInfo::peer_certs)
        .and_then(|chain| {
            let leaf = chain.first()?;
            pins.iter()
                .find(|(pinned, _)| pinned == leaf)
                .map(|(_, service)| *service)
        });
    let name = request.uri().path().split('/').nth(1);
    let store = Store::ALL
        .into_iter()
        .find(|store| Some(store.name()) == name);
    let allowed = match (service, store) {
        (Some(service), Some(store)) => check(service, store).map_err(|error| error.to_string()),
        (None, _) => Err("this certificate belongs to no configured service".into()),
        (_, None) => Err("unknown store".into()),
    };
    match allowed {
        Ok(()) => next.run(request).await,
        Err(message) => {
            log::warn!("Refused a service request: {message}");
            Status::permission_denied(message).into_http()
        }
    }
}

/// # Errors
/// Returns an error if the Node directory cannot be read.
pub fn configured(root: &Path) -> io::Result<bool> {
    root.join(CONFIG).try_exists()
}

/// Accepts the services in `services.json` until shutdown. Without that file, the Node accepts
/// no service. A change to the file takes effect at the next start.
///
/// # Errors
/// Returns an error if the configuration, a certificate or the address cannot be used.
pub async fn serve(
    root: &Path,
    stores: impl FnOnce() -> io::Result<NodeStores>,
    shutdown: CancellationToken,
) -> io::Result<()> {
    if !configured(root)? {
        return Ok(());
    }
    let config: Config = serde_json::from_slice(&fs::read(root.join(CONFIG))?)?;
    let pins = pins(root, &config.services)?;
    let read = |path: &PathBuf| fs::read(root.join(path));
    let tls = ServerTlsConfig::new()
        .identity(Identity::from_pem(
            read(&config.certificate)?,
            read(&config.private_key)?,
        ))
        .client_ca_root(Certificate::from_pem(read(&config.client_ca)?));
    let stores = stores()?;
    let mut router = Router::new();
    for (store, routes) in [
        (Store::Identity, stores.identity.service_routes().await?),
        (Store::Policy, stores.policy.service_routes().await?),
        (Store::Devices, Routes::new(group::service(stores.group))),
        (
            Store::SigningKeys,
            stores.signing_keys.service_routes().await?,
        ),
        (Store::Resources, Routes::new(service(stores.resources))),
    ] {
        router = router.nest(&format!("/{}", store.name()), routes.into_axum_router());
    }
    let router = router.layer(middleware::from_fn_with_state(pins, authorize));
    let listener = TcpListener::bind(config.bind).await?;
    let serving = Server::builder()
        .http2_keepalive_interval(Some(KEEPALIVE))
        .tls_config(tls)
        .map_err(io::Error::other)?
        .add_routes(Routes::from(router));
    tokio::spawn(async move {
        let stop = shutdown.clone();
        let result = serving
            .serve_with_incoming_shutdown(TcpIncoming::from(listener), async move {
                stop.cancelled().await;
            })
            .await;
        if let Err(error) = result {
            log::error!("The service listener stopped: {error}");
            shutdown.cancel();
        }
    });
    Ok(())
}
