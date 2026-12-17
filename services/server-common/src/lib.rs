pub mod env_overrides;
pub use env_overrides::{port_override, public_base_url};
pub mod openapi;
pub use openapi::SecurityAddon;
pub mod serve;
pub use of_model::config::{Environment, ServerConfig};
pub use serve::{serve, serve_listener};

pub mod canonical_openapi;
pub use canonical_openapi::{canonical_openapi, canonical_openapi_router};
pub mod http_client;

// Re-export all setup types from setup crate
#[cfg(all(unix, feature = "independent", feature = "testing"))]
pub use setup::serve_setup_verified;
#[cfg(all(unix, feature = "independent"))]
pub use setup::{
    HostSettings, IndependentCreateCommand, IndependentCreateControl, IndependentCreateHost,
    IndependentCreateIntent, IndependentCreateRequest, IndependentOwnerPublic,
    IndependentRegistrar, IndependentReset, IndependentSecretLoader, IndependentSetupHost,
    LocalTls, LocalTlsConfig, SetupAdmission, SetupAdmissionError, SetupAdmissionHistory,
    SetupScope, TlsListener, absolute, create_private_directory, present, private_options,
    random_capability, read_private, require_absent, require_private, routes, serve_setup,
    setup_admission_middleware, setup_files, setup_origin, setup_origin_guard, setup_router,
    sync_ancestry, uninstall_local_ca,
};

#[cfg(all(unix, feature = "independent", feature = "testing"))]
pub mod setup_https_fixture;

#[cfg(all(unix, feature = "independent"))]
pub use setup::owner_setup_openapi;
