#![allow(clippy::redundant_pub_crate, reason = "public API for config module")]
#![allow(
    clippy::inconsistent_struct_constructor,
    reason = "default constructor field order differs from struct definition"
)]
use std::path::{Path, PathBuf};

use db::NodeConnection;
use device_service::ReplicaStorage;
use of_model::config::environment::Environment;

use of_model::config::server::ServerConfig;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub server: ServerConfig,
    pub log_level: String,
    pub api_public_uri: String,
    pub data_dir: String,
    /// The Node that holds the Resources. Without it, Storage keeps them in `data_dir`.
    pub node: Option<NodeConnection>,
    #[serde(skip)]
    pub replica_storage: ReplicaStorage,
    pub idp_api_base_uri: String,
    pub idp_issuer_uri: String,
    pub idp_oauth_client_id: Option<String>,
    pub idp_oauth_client_secret: Option<String>,
    pub idp_service_audience: Option<String>,
    pub device_api_base_uri: String,
    pub device_oauth_client_id: Option<String>,
    pub device_oauth_client_secret: Option<String>,
    pub device_service_audience: Option<String>,
    pub device_endpoint_id: Option<String>,
    pub env: Environment,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            server: ServerConfig::default(),
            api_public_uri: "https://storage-api.localhost:1355".to_string(),
            data_dir: "storage-data".to_string(),
            node: None,
            replica_storage: ReplicaStorage::default(),
            idp_api_base_uri: String::new(),
            idp_issuer_uri: String::new(),
            idp_oauth_client_id: None,
            idp_oauth_client_secret: None,
            idp_service_audience: None,
            device_api_base_uri: String::new(),
            device_oauth_client_id: None,
            device_oauth_client_secret: None,
            device_service_audience: None,
            device_endpoint_id: None,
            log_level: "info".to_string(),
            env: Environment::default(),
        }
    }
}

impl<'a> TryFrom<&'a Path> for AppConfig {
    type Error = config::ConfigError;

    fn try_from(config_path: &'a Path) -> Result<Self, Self::Error> {
        let replica_storage = replica_storage_from_file(config_path)?;
        let mut app_config: Self = config::Config::builder()
            .add_source(config::File::with_name(
                config_path.to_string_lossy().as_ref(),
            ))
            .add_source(config::Environment::with_prefix("STORAGE"))
            .build()?
            .try_deserialize()?;
        app_config.replica_storage = replica_storage;
        Ok(app_config)
    }
}

pub(crate) fn replica_storage_from_file(
    path: &Path,
) -> Result<ReplicaStorage, config::ConfigError> {
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct ReplicaRootConfig {
        replica_root: Option<PathBuf>,
    }

    let config = config::Config::builder()
        .add_source(config::File::with_name(path.to_string_lossy().as_ref()).required(false))
        .build()?;
    let root = config.try_deserialize::<ReplicaRootConfig>()?.replica_root;
    Ok(root.map_or_else(ReplicaStorage::default, ReplicaStorage::Explicit))
}

#[cfg(test)]
mod tests {
    use std::{env, fs, path::PathBuf};

    use device_service::ReplicaStorage;
    use of_model::id::Id;

    use super::AppConfig;

    #[test]
    fn replica_root_comes_from_the_device_config_file() {
        let path = env::temp_dir().join(format!("storage-config-{}.yaml", Id::now_v7()));
        let root = PathBuf::from("/configured/replicas");
        fs::write(
            &path,
            "data_dir: /configured/storage\nreplica_root: /configured/replicas\n",
        )
        .expect("write config");

        let config = AppConfig::try_from(path.as_path()).expect("load config");
        assert!(matches!(
            config.replica_storage,
            ReplicaStorage::Explicit(configured) if configured == root
        ));

        fs::remove_file(path).expect("remove config");
    }
}
