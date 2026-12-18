#![forbid(unsafe_code)]

#[cfg(feature = "cli")]
pub mod cli;
#[cfg(all(unix, feature = "cli", feature = "independent-contracts"))]
mod first_run;
#[cfg(all(unix, feature = "cli", feature = "independent-contracts"))]
mod node_create;
#[cfg(all(unix, feature = "cli", feature = "independent-contracts"))]
mod node_idp;
#[cfg(all(unix, feature = "cli", feature = "independent-contracts"))]
mod node_runtime;
#[cfg(all(unix, feature = "cli", feature = "independent-contracts"))]
mod node_setup;
mod runtime;

/// Installation security history coordination over the DATA transport.
pub mod installation_security;

#[cfg(test)]
mod security_protocol_contract_tests;
#[cfg(feature = "test-fixtures")]
#[path = "../tests/support/seeded_fixture.rs"]
mod seeded_fixture;
#[cfg(all(unix, feature = "cli", feature = "independent-contracts"))]
mod serve_config;
#[cfg(all(unix, feature = "cli", feature = "independent-contracts"))]
mod setup_store;

#[cfg(feature = "cli")]
pub use cli::run;
#[cfg(all(unix, feature = "cli", feature = "independent-contracts"))]
pub use node_setup::node_setup_openapi;
pub use runtime::{compose_router, node_cors};
#[cfg(feature = "test-fixtures")]
pub use seeded_fixture::{
    SeedConfig, SeedUser, UnifiedConfig, compose_seeded_router, serve_seeded,
};
