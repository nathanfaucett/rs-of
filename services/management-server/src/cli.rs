#![allow(
    clippy::absolute_paths,
    reason = "fully qualified paths in CLI command handling"
)]
use std::{io, net::IpAddr, path::Path, sync::Arc};

use clap::Parser;
use cli::{args::CliArgs, shutdown_signal::shutdown_signal};
use device_service::hosted_control_plane::HostedControlPlane;
use server_common::portless::{bind_addr, public_base_url};
use tokio_util::sync::CancellationToken;

use crate::{config::app_config::AppConfig, provisioning::identity_client, runtime::build_router};

#[derive(Debug, Parser)]
enum ManagementCommand {
    Serve {
        #[arg(long, short = 'p')]
        port: Option<u16>,
        #[arg(long, short = 'H')]
        host: Option<IpAddr>,
    },
    #[cfg(unix)]
    ResetIndependent {
        #[arg(long, required = true)]
        remove_os_trust: bool,
    },
}

/// # Errors
/// Returns an error if the CLI configuration cannot be parsed, required environment
/// variables are missing, or the hosted control plane cannot be started.
pub async fn run() -> io::Result<()> {
    let _ = dotenvy::dotenv();
    let args = CliArgs::<ManagementCommand>::parse();
    let mut config = AppConfig::try_from(Path::new(&args.config)).map_err(io::Error::other)?;
    #[cfg(unix)]
    if let Some(ManagementCommand::ResetIndependent { remove_os_trust }) = &args.command {
        return crate::independent_reset::reset_independent(&config, *remove_os_trust).await;
    }
    let required = |name: &str| {
        std::env::var(name).map_err(|_err| {
            io::Error::new(io::ErrorKind::InvalidInput, format!("{name} is required"))
        })
    };
    let control = HostedControlPlane::new_with_services(
        &config.idp_api_base,
        &config.storage_api_base,
        &config.expected_issuer,
    )
    .and_then(|control| {
        control.with_idp_service_client(
            required("SERVER_IDP_OAUTH_CLIENT_ID").map_err(|error| error.to_string())?,
            required("SERVER_IDP_OAUTH_CLIENT_SECRET").map_err(|error| error.to_string())?,
            required("SERVER_IDP_SERVICE_AUDIENCE").map_err(|error| error.to_string())?,
        )
    })
    .map_err(io::Error::other)?;
    let control = match config.idp_permission_evaluator_client_id.as_deref() {
        Some(client) => control
            .with_permission_evaluator(client)
            .map_err(io::Error::other)?,
        None => control,
    };

    // Check for public base URL (set by portless via PORTLESS_URL or manually via PUBLIC_BASE_URL)
    let has_public_base = public_base_url().is_some();
    let portless_port = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse::<u16>().ok());
    if let Some(base_url) = public_base_url() {
        config.api_public_uri = base_url.trim_end_matches('/').to_string();
        config.server.host = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
        if let Some(port) = portless_port {
            config.server.port = port;
        }
    } else if let Some(port) = portless_port {
        config.server.port = port;
    }

    let router = build_router(
        identity_client(&config).await?,
        &config.api_public_uri,
        config.server.prefix(),
        Arc::new(control),
    )
    .await
    .map_err(io::Error::other)?;

    let (host, port) = match args.command {
        Some(ManagementCommand::Serve { host, port }) => (host, port),
        _ => (None, None),
    };

    let shutdown = CancellationToken::new();
    let signal = tokio::spawn(shutdown_signal(shutdown.clone()));
    let addr = if has_public_base {
        bind_addr()
    } else {
        (
            host.unwrap_or(config.server.host),
            port.unwrap_or(config.server.port),
        )
            .into()
    };
    let result = server_common::serve::serve(router, addr, shutdown).await;
    signal.abort();
    result
}

#[cfg(test)]
mod tests {
    use clap::Parser;
    use cli::args::CliArgs;

    use super::ManagementCommand;

    #[test]
    fn policy_consumer_cli_has_no_device_create_or_join() {
        CliArgs::<ManagementCommand>::try_parse_from([
            "management-server",
            "serve",
            "--port",
            "3001",
        ])
        .expect("standalone policy serving");
        for command in ["create", "join"] {
            CliArgs::<ManagementCommand>::try_parse_from(["management-server", command])
                .unwrap_err();
        }
    }
}
