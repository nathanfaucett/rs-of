mod app_config;

pub use app_config::AppConfig;
#[cfg(all(unix, feature = "independent"))]
pub use app_config::environment;
