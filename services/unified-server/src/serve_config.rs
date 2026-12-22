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
}

impl Default for ServeConfig {
    fn default() -> Self {
        Self {
            server: ServerConfig::default(),
            data_dir: PathBuf::from("./data/unified"),
            log_level: "info".to_string(),
            public_base_url: String::new(),
            ui_public_uri: "https://nathanfaucett.github.io/rs-of/management".into(),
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

        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> io::Result<()> {
        parse_public_url("public_base_url", &self.public_base_url)?;
        parse_public_url("ui_public_uri", &self.ui_public_uri)?;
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

pub fn parse_public_url(name: &str, value: &str) -> io::Result<Url> {
    if value.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{name} is required"),
        ));
    }
    let url = Url::parse(value).map_err(|_error| {
        io::Error::new(io::ErrorKind::InvalidInput, format!("{name} is invalid"))
    })?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || (url.as_str() != value && url.origin().ascii_serialization() != value)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{name} must be a canonical HTTPS URL without credentials, query, or fragment"),
        ));
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::{ServeConfig, parse_public_url};

    #[test]
    fn public_urls_allow_paths_but_not_credentials_queries_or_fragments() {
        let config = ServeConfig {
            public_base_url: "https://node.example/services/".into(),
            ..ServeConfig::default()
        };
        config.validate().expect("public URLs with paths");
        assert_eq!(
            config.ui_public_uri,
            "https://nathanfaucett.github.io/rs-of/management"
        );
        for invalid in [
            "http://node.example/path",
            "https://user@node.example/path",
            "https://node.example/path?",
            "https://node.example/path#",
            "https://node.example/a/../path",
        ] {
            assert!(
                parse_public_url("public URL", invalid).is_err(),
                "{invalid}"
            );
        }
    }
}
