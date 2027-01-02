pub mod app;
#[cfg(unix)]
pub mod desktop_config;
#[cfg(unix)]
pub mod desktop_owners;
pub mod lifecycle;
pub mod localhost_trust;
pub mod native_host;
pub mod onboarding;
pub mod runtime;
#[cfg(unix)]
pub mod setup_reset;
#[cfg(not(unix))]
#[path = "unsupported_reset.rs"]
pub mod setup_reset;

pub use runtime::run;
