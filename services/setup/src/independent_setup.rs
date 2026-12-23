use std::{
    fs::{self, File, TryLockError},
    io::{self, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
};

use axum::Router;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::canonical_openapi::canonical_openapi_router;
use crate::{
    LocalTls, LocalTlsConfig, SetupAdmission, SetupScope, serve_setup,
    setup_files::{
        absolute, create_private_directory, present, private_options, read_private, require_absent,
        require_private, sync_ancestry,
    },
    setup_lock::SetupLock,
    setup_origin, setup_router,
};

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug)]
#[serde(deny_unknown_fields)]
pub struct HostSettings {
    version: u8,
    pub owner: String,
    pub domain: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    address: Option<SocketAddr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) proxy_origin: Option<String>,
    pub origin: String,
    pub prefix: String,
    #[serde(default)]
    pub shared_tls: bool,
}

impl HostSettings {
    pub(crate) const fn is_native(&self) -> bool {
        self.address.is_some() && self.proxy_origin.is_none()
    }
}

impl LocalTlsConfig for HostSettings {
    fn tls_directory(&self) -> PathBuf {
        self.domain.with_extension("setup-host").join("tls")
    }
    fn tls_address(&self) -> SocketAddr {
        self.address
            .expect("native TLS requires a listener address")
    }
}

enum Transport {
    Native(SocketAddr, Option<LocalTls>),
    Proxy(String, reqwest::Client),
}

enum Serving {
    Native(LocalTls),
    Proxy(reqwest::Client),
}

/// An owner-local awaiting-choice host, not a provisioned context or completed Node.
#[allow(missing_debug_implementations, reason = "contains non-Debug fields")]
pub struct IndependentSetupHost {
    pub(crate) settings: HostSettings,
    pub(crate) admission: Arc<SetupAdmission>,
    serving: Serving,
    _operation: SetupLock,
}

impl IndependentSetupHost {
    /// Existing domain state keeps its ordinary authenticated startup. A retained
    /// setup root must reopen exactly; absence of its admission is never fresh permission.
    ///
    /// # Errors
    /// Returns an error if the setup cannot be prepared.
    pub fn prepare(
        owner: &str,
        domain: &Path,
        address: SocketAddr,
        origin: &str,
        prefix: &str,
        configured_identity: bool,
    ) -> io::Result<Option<Self>> {
        Self::prepare_inner(
            owner,
            domain,
            origin,
            prefix,
            configured_identity,
            Transport::Native(address, None),
        )
    }

    /// Compose an owner behind the caller's one retained local TLS authority.
    ///
    /// # Errors
    /// Returns an error if the setup cannot be prepared.
    pub fn prepare_with_tls(
        owner: &str,
        domain: &Path,
        address: SocketAddr,
        origin: &str,
        prefix: &str,
        tls: LocalTls,
    ) -> io::Result<Self> {
        Self::prepare_inner(owner, domain, origin, prefix, false, Transport::Native(address, Some(tls)))?
            .ok_or_else(|| io::Error::other("retained domain has no owner-local setup evidence; preserve it and explicitly reset or recover"))
    }

    /// Compose an owner behind a verified HTTPS proxy. The caller must bind the
    /// upstream to loopback and verify the public route before serving setup.
    ///
    /// # Errors
    /// Returns an error for invalid origins, conflicting retained state, or unavailable admission.
    pub fn prepare_for_proxy(
        owner: &str,
        domain: &Path,
        origin: &str,
        public_origin: &str,
        client: reqwest::Client,
    ) -> io::Result<Self> {
        if !public_origin.starts_with("https://") {
            return Err(io::Error::other("setup proxy requires HTTPS"));
        }
        setup_origin(public_origin)?;
        Self::prepare_inner(
            owner,
            domain,
            origin,
            &format!("/{owner}"),
            false,
            Transport::Proxy(public_origin.into(), client),
        )?
        .ok_or_else(|| io::Error::other("retained domain has no owner-local setup evidence"))
    }

    fn prepare_inner(
        owner: &str,
        domain: &Path,
        origin: &str,
        prefix: &str,
        configured_identity: bool,
        transport: Transport,
    ) -> io::Result<Option<Self>> {
        SetupScope::from_owners(&[owner])?;
        let domain = absolute(domain)?;
        let directory = domain.with_extension("setup-host");
        if present(&domain.with_extension("setup-reset"))?
            || present(&domain.with_extension("setup-reset.json"))?
        {
            return Err(io::Error::other(
                "interrupted reset requires explicit exact reset continuation",
            ));
        }
        if directory == domain || directory.starts_with(&domain) || domain.starts_with(&directory) {
            return Err(io::Error::other(
                "owner setup and domain roots must be separate",
            ));
        }
        let retained = present(&directory)?;
        let domain_exists = present(&domain)?;
        if domain_exists && !retained {
            return Ok(None);
        }
        if configured_identity {
            return Err(io::Error::other(
                "configured owner identity with missing domain state requires exact recovery",
            ));
        }
        let (address, proxy_origin, shared_tls) = match &transport {
            Transport::Native(address, tls) => {
                LocalTls::api_base(*address)?;
                (Some(*address), None, tls.is_some())
            }
            Transport::Proxy(origin, _) => (None, Some(origin.clone()), false),
        };
        setup_origin(origin)?;
        let prefix = prefix.trim_end_matches('/');
        if !prefix.is_empty() && prefix != format!("/{owner}") {
            return Err(io::Error::other(
                "independent setup prefix must be empty or the owner composition prefix",
            ));
        }

        let settings = HostSettings {
            version: if proxy_origin.is_some() { 2 } else { 1 },
            owner: owner.into(),
            domain,
            address,
            proxy_origin,
            origin: origin.into(),
            prefix: prefix.into(),
            shared_tls,
        };
        let operation = if retained {
            reopen_settings(&settings, &directory)?
        } else {
            let (staging, operation) = stage_settings(&settings, &directory)?;
            require_absent(&settings.domain)?;
            require_absent(&directory)?;
            #[cfg(any(target_os = "linux", target_vendor = "apple", target_os = "redox"))]
            #[allow(clippy::absolute_paths, reason = "external crate reference")]
            rustix::fs::renameat_with(
                rustix::fs::CWD,
                staging.path(),
                rustix::fs::CWD,
                &directory,
                rustix::fs::RenameFlags::NOREPLACE,
            )?;
            #[cfg(not(any(target_os = "linux", target_vendor = "apple", target_os = "redox")))]
            fs::rename(staging.path(), &directory)?;
            sync_ancestry(&directory)?;
            operation
        };
        let admission = Arc::new(SetupAdmission::open(&directory.join("setup-admission"))?);
        if domain_exists && admission.host_intent().map_err(io::Error::other)?.is_none() {
            return Err(io::Error::other(
                "domain state has no admitted exact setup operation",
            ));
        }
        let serving = match transport {
            Transport::Proxy(_, client) => Serving::Proxy(client),
            Transport::Native(_, tls) => Serving::Native(match tls {
                Some(tls) => tls,
                None => LocalTls::open(&settings)?,
            }),
        };
        Ok(Some(Self {
            settings,
            admission,
            serving,
            _operation: operation,
        }))
    }

    /// Require an owner.
    ///
    /// # Errors
    /// Returns an error if the owner is not valid.
    pub fn require_owner(&self, owner: &str, domain: &Path) -> io::Result<()> {
        if self.settings.owner != owner || self.settings.domain != absolute(domain)? {
            return Err(io::Error::other(
                "setup worker does not own the retained domain root",
            ));
        }
        Ok(())
    }

    #[must_use]
    pub fn admission_path(&self) -> PathBuf {
        self.settings
            .domain
            .with_extension("setup-host")
            .join("setup-admission/state")
    }

    /// # Panics
    /// Panics for a host prepared for a proxy.
    #[must_use]
    pub const fn tls(&self) -> &LocalTls {
        match &self.serving {
            Serving::Native(tls) => tls,
            Serving::Proxy(_) => panic!("proxy setup has no native TLS listener"),
        }
    }

    /// # Panics
    /// Panics for a host prepared for a proxy.
    #[must_use]
    pub const fn local_addr(&self) -> SocketAddr {
        self.settings
            .address
            .expect("native setup has a listener address")
    }

    pub(crate) fn native_listener(&self) -> io::Result<(LocalTls, SocketAddr)> {
        match &self.serving {
            Serving::Native(tls) => Ok((tls.clone(), self.local_addr())),
            Serving::Proxy(_) => Err(io::Error::other(
                "proxy setup requires caller-owned serving",
            )),
        }
    }

    pub(crate) fn base(&self) -> io::Result<String> {
        let origin = match &self.settings.proxy_origin {
            Some(origin) => origin.clone(),
            None => LocalTls::api_base(self.local_addr())?,
        };
        Ok(format!("{origin}{}", self.settings.prefix))
    }

    pub(crate) fn http_client(&self) -> io::Result<reqwest::Client> {
        match &self.serving {
            Serving::Native(tls) => tls.client(),
            Serving::Proxy(client) => Ok(client.clone()),
        }
    }

    /// Get the router.
    ///
    /// # Panics
    /// Panics if the origin is invalid.
    pub fn router(&self) -> Router {
        let router = setup_router(
            Arc::clone(&self.admission),
            setup_origin(&self.settings.origin).expect("validated retained setup origin"),
            vec![self.settings.domain.clone()],
            SetupScope::from_owners(&[self.settings.owner.as_str()])
                .expect("validated retained owner scope"),
        )
        .merge(canonical_openapi_router(
            &self.settings.owner,
            &self.base().expect("validated owner base"),
        ));
        if self.settings.prefix.is_empty() {
            router
        } else {
            Router::new().nest(&self.settings.prefix, router)
        }
    }

    /// Serve the independent setup host.
    ///
    /// # Errors
    /// Returns an error if the server fails.
    pub async fn serve(self, cancellation: CancellationToken) -> io::Result<()> {
        let router = self.router();
        let (tls, address) = self.native_listener()?;
        let path = format!("{}/setup/owner/status", self.settings.prefix);
        let admission_path = self.admission_path();
        serve_setup(
            self,
            tls,
            address,
            router,
            path,
            admission_path,
            cancellation,
        )
        .await
    }
}

fn lock_operation(operation: File) -> io::Result<SetupLock> {
    SetupLock::acquire(operation).map_err(|error| match error {
        TryLockError::WouldBlock => io::Error::new(
            io::ErrorKind::WouldBlock,
            "owner setup is already running; stop it before retrying",
        ),
        TryLockError::Error(error) => error,
    })
}

fn reopen_settings(settings: &HostSettings, directory: &Path) -> io::Result<SetupLock> {
    require_private(directory, true)?;
    let path = directory.join("operation.lock");
    require_private(&path, false)?;
    let operation = private_options(false).open(path)?;
    let operation = lock_operation(operation)?;
    let retained: HostSettings =
        serde_json::from_slice(&read_private(&directory.join("host.json"))?)?;
    if &retained != settings {
        return Err(io::Error::other(
            "retained owner setup settings disagree; exact continuation required",
        ));
    }
    require_private(&directory.join("setup-admission"), true)?;
    Ok(operation)
}

struct StagedTls<'a>(&'a Path, SocketAddr);

impl LocalTlsConfig for StagedTls<'_> {
    fn tls_directory(&self) -> PathBuf {
        self.0.join("tls")
    }

    fn tls_address(&self) -> SocketAddr {
        self.1
    }
}

fn stage_settings(
    settings: &HostSettings,
    directory: &Path,
) -> io::Result<(tempfile::TempDir, SetupLock)> {
    use std::os::unix::fs::PermissionsExt;

    let parent = directory
        .parent()
        .expect("absolute owner setup directory has a parent");
    if !present(parent)? {
        create_private_directory(parent, true)?;
    }
    let staging = tempfile::Builder::new()
        .prefix(".owner-setup-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(parent)?;
    let path = staging.path();
    let operation = private_options(true).open(path.join("operation.lock"))?;
    let operation = lock_operation(operation)?;
    operation.file().sync_all()?;
    let mut file = private_options(true).open(path.join("host.json"))?;
    file.write_all(&serde_json::to_vec(settings)?)?;
    file.sync_all()?;
    SetupAdmission::open(&path.join("setup-admission"))?;
    if settings.is_native() && !settings.shared_tls {
        LocalTls::create(&StagedTls(path, settings.tls_address()))?;
    }
    sync_ancestry(path)?;
    Ok((staging, operation))
}

#[cfg(test)]
#[test]
fn restart_ignores_unpublished_host_but_never_replaces_retained_admission() {
    let root = tempfile::tempdir().expect("test root");
    let domain = root.path().join("idp");
    let address = "127.0.0.1:3000".parse().expect("loopback address");
    let origin = "https://localhost:5173";
    let directory = domain.with_extension("setup-host");
    let settings = HostSettings {
        version: 1,
        owner: "idp".into(),
        domain: domain.clone(),
        address: Some(address),
        proxy_origin: None,
        origin: origin.into(),
        prefix: String::new(),
        shared_tls: false,
    };
    let (staging, operation) = stage_settings(&settings, &directory).expect("stage host");
    let abandoned = staging.keep();
    drop(operation);
    assert!(!directory.exists());
    let prepare = || IndependentSetupHost::prepare("idp", &domain, address, origin, "", false);
    let host = prepare().expect("restart").expect("published host");
    let admission = host.admission_path();
    let code = read_private(&admission).expect("published admission");
    assert_ne!(
        code,
        read_private(&abandoned.join("setup-admission/state")).expect("abandoned admission")
    );
    drop(host);
    drop(prepare().expect("reopen"));
    assert_eq!(read_private(&admission).expect("retained admission"), code);
    fs::remove_file(&admission).expect("simulate loss of retained evidence");
    assert!(prepare().is_err());
    assert!(!admission.exists());
}
