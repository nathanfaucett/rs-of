#![allow(
    clippy::struct_excessive_bools,
    reason = "References tracks multiple independent boolean states"
)]
#![allow(
    clippy::missing_errors_doc,
    reason = "errors are propagated via Result"
)]
#![allow(
    clippy::absolute_paths,
    reason = "fully qualified paths in independent reset"
)]
#[cfg(feature = "independent")]
use std::{io, path::Path};

use idp_service::setup_credentials::delete_setup_secrets;
use of_model::id::Id;
use serde::Deserialize;
use setup::IndependentReset;

use crate::AppConfig;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct References {
    version: u8,
    client: Id,
    device: Id,

    user: Option<Id>,
    evaluator: Option<Id>,
    secret_attempted: bool,
    endpoint_attempted: bool,
    endpoint: Option<String>,
    domain_attempted: bool,
    complete: bool,
}

pub async fn reset_independent(
    config: &AppConfig,
    remove_os_trust: bool,
    acknowledge: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    if let Some(remote) = &config.device_database {
        remote.validate()?;
        let domain = Path::new(&config.data_dir);
        let mut retained = false;
        for path in [
            domain.to_path_buf(),
            domain.with_extension("setup-host"),
            domain.with_extension("setup-reset"),
            domain.with_extension("setup-reset.json"),
        ] {
            retained |= path.is_symlink() || path.try_exists()?;
        }
        if !retained {
            return acknowledge();
        }
        if domain.is_symlink()
            || (domain.try_exists()? && std::fs::read_dir(domain)?.next().is_some())
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "remote Device consumer root must be empty; preserve unexpected owner data",
            ));
        }
    }
    let mut reset = IndependentReset::open("device", Path::new(&config.data_dir), remove_os_trust)?;
    if reset.secrets_pending() {
        if let Some(worker) = reset.worker() {
            let references: References = serde_json::from_value(worker.clone())?;
            let mut ids = vec![references.client];
            if references.complete || !references.device.is_nil() {
                ids.push(references.device);
            }
            if references.version != 2 {
                return Err(io::Error::other("unsupported Device reset record"));
            }
            if ids.iter().any(Id::is_nil)
                || ids.iter().enumerate().any(|(i, id)| ids[..i].contains(id))
                || references.user.is_some_and(|id| id.is_nil())
                || references.evaluator.is_some_and(|id| id.is_nil())
                || references
                    .endpoint
                    .as_ref()
                    .is_some_and(|endpoint| endpoint.parse::<iroh::EndpointId>().is_err())
                || (references.complete
                    && (!references.domain_attempted
                        || !references.secret_attempted
                        || !references.endpoint_attempted
                        || references.endpoint.is_none()
                        || references.user.is_none()
                        || references.evaluator.is_none()))
                || (!references.domain_attempted && Path::new(&config.data_dir).try_exists()?)
            {
                return Err(io::Error::other(
                    "invalid retained Management reset inventory",
                ));
            }
            delete_setup_secrets(
                &format!("independent-setup:{}", reset.directory().display()),
                &[
                    (references.client.to_string(), references.secret_attempted),
                    ("endpoint".into(), references.endpoint_attempted),
                ],
            )?;
        }
        reset.secrets_removed()?;
    }
    reset.finish(acknowledge)
}

#[cfg(test)]
mod tests {
    use of_model::id::Id;
    use setup::IndependentSetupHost;

    #[tokio::test]
    async fn reset_cannot_remove_a_running_setup_only_management_host() {
        let domain = std::env::temp_dir().join(format!("device-reset-{}", Id::now_v7()));
        let config = crate::AppConfig {
            data_dir: domain.to_string_lossy().into_owned(),
            ..Default::default()
        };
        let host = IndependentSetupHost::prepare(
            "device",
            &domain,
            "127.0.0.1:31993".parse().expect("address"),
            "https://localhost:5173",
            "/device",
            false,
        )
        .expect("prepare")
        .expect("host");
        assert!(
            crate::independent_reset::reset_independent(&config, true, || Ok(()))
                .await
                .is_err()
        );
        drop(host);
        std::fs::remove_dir_all(domain.with_extension("setup-host")).expect("isolated cleanup");
    }
}
