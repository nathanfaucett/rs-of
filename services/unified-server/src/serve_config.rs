use std::{
    env, io,
    path::{Path, PathBuf},
};

use reqwest::Url;
use serde::Deserialize;
use server_common::ServerConfig;

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct ServeConfig {
    pub server: ServerConfig,
    pub data_dir: PathBuf,
    pub log_level: String,
    pub public_base_url: String,
    pub ui_public_uri: String,
    pub app_origins: Vec<String>,
}

impl Default for ServeConfig {
    fn default() -> Self {
        Self {
            server: ServerConfig::default(),
            data_dir: PathBuf::from("./data/unified"),
            log_level: "info".to_string(),
            public_base_url: String::new(),
            ui_public_uri: String::new(),
            app_origins: Vec::new(),
        }
    }
}

impl ServeConfig {
    pub fn load(path: &Path) -> io::Result<Self> {
        let mut config: Self = config::Config::builder()
            .add_source(config::File::from(path))
            .build()
            .and_then(config::Config::try_deserialize)
            .map_err(io::Error::other)?;

        if let Ok(value) = env::var("PORT") {
            config.server.port = value.parse().map_err(|_error| {
                io::Error::new(io::ErrorKind::InvalidInput, "PORT must be a valid TCP port")
            })?;
        }
        if let Ok(value) = env::var("PUBLIC_BASE_URL") {
            config.public_base_url = value;
        }
        if let Ok(value) = env::var("UI_PUBLIC_URI") {
            config.ui_public_uri = value;
        }
        if let Ok(value) = env::var("APP_ORIGINS") {
            config.app_origins = value
                .split(',')
                .map(str::trim)
                .filter(|origin| !origin.is_empty())
                .map(ToOwned::to_owned)
                .collect();
        }

        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> io::Result<()> {
        validate_base_url("public_base_url", &self.public_base_url)?;
        validate_base_url("ui_public_uri", &self.ui_public_uri)?;
        for origin in &self.app_origins {
            validate_origin("app_origins", origin)?;
        }
        if self.data_dir.as_os_str().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "data_dir must not be empty",
            ));
        }
        if self.server.port == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "server.port must be between 1 and 65535",
            ));
        }
        Ok(())
    }
}

fn validate_origin(name: &str, value: &str) -> io::Result<()> {
    let url = Url::parse(value).map_err(|_error| {
        io::Error::new(io::ErrorKind::InvalidInput, format!("{name} is invalid"))
    })?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path() != "/"
        || url.origin().ascii_serialization() != value
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "{name} must be an exact HTTPS origin without credentials, path, query, or fragment"
            ),
        ));
    }
    Ok(())
}

fn validate_base_url(name: &str, value: &str) -> io::Result<()> {
    if value.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{name} is required"),
        ));
    }
    validate_origin(name, value)
}
