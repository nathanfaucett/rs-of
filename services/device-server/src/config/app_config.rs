use std::path::{Path, PathBuf};

use device_service::{ManagementPermissionConfig, ReplicaStorage};
use of_model::config::server::ServerConfig;

use serde::Deserialize;

/// Two underscores name a nested setting: `SERVER_MANAGEMENT_PERMISSIONS__CLIENT_SECRET`.
pub fn environment() -> config::Environment {
    config::Environment::with_prefix("SERVER")
        .prefix_separator("_")
        .separator("__")
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub server: ServerConfig,
    pub data_dir: String,
    #[serde(skip)]
    pub replica_storage: ReplicaStorage,
    pub identity_database_path: Option<String>,
    /// The Node that holds the group of a deployment with separate services.
    pub node: Option<db::NodeConnection>,
    /// How to ask Management for permission decisions. Required with `node`.
    pub management_permissions: Option<ManagementPermissionConfig>,

    pub log_level: String,
    pub api_public_uri: String,
    pub idp_api_base: String,
    pub storage_api_base: String,
    pub expected_issuer: String,
    pub storage_audience: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            server: ServerConfig::default(),
            data_dir: "data/device".to_string(),
            replica_storage: ReplicaStorage::default(),
            identity_database_path: None,
            node: None,
            management_permissions: None,

            log_level: "info".to_string(),
            api_public_uri: "https://device-api.localhost:1355".to_string(),
            idp_api_base: String::new(),
            storage_api_base: String::new(),
            expected_issuer: String::new(),
            storage_audience: String::new(),
        }
    }
}

impl<'a> TryFrom<&'a Path> for AppConfig {
    type Error = config::ConfigError;

    fn try_from(config_path: &'a Path) -> Result<Self, Self::Error> {
        let replica_storage = replica_storage_from_file(config_path)?;
        let mut app_config: Self = config::Config::builder()
            .add_source(
                config::File::with_name(config_path.to_string_lossy().as_ref()).required(false),
            )
            .add_source(environment())
            .build()?
            .try_deserialize()?;
        app_config.replica_storage = replica_storage;
        Ok(app_config)
    }
}

fn replica_storage_from_file(path: &Path) -> Result<ReplicaStorage, config::ConfigError> {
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
    fn replica_root_is_loaded_from_the_device_config_file() {
        let path = env::temp_dir().join(format!("device-config-{}.yaml", Id::now_v7()));
        let root = PathBuf::from("/configured/replicas");
        fs::write(&path, "replica_root: /configured/replicas\n").expect("write config");

        let config = AppConfig::try_from(path.as_path()).expect("load config");
        assert!(matches!(
            config.replica_storage,
            ReplicaStorage::Explicit(configured) if configured == root
        ));

        fs::remove_file(path).expect("remove config");
    }
}
