#![allow(
    clippy::too_many_lines,
    reason = "main CLI entry point with many configuration steps"
)]
#![allow(
    clippy::missing_panics_doc,
    reason = "panics are for unrecoverable setup errors"
)]
#![allow(
    clippy::missing_errors_doc,
    reason = "errors are propagated via Result"
)]
#![allow(clippy::uninlined_format_args, reason = "simple error formatting")]
#![allow(clippy::absolute_paths, reason = "fully qualified paths in CLI setup")]
#![allow(clippy::ip_constant, reason = "explicit localhost address")]
#![allow(clippy::clone_on_ref_ptr, reason = "test code clones for convenience")]
#![allow(
    clippy::ignored_unit_patterns,
    reason = "test code uses ignored patterns"
)]
use std::{
    io,
    net::{IpAddr, SocketAddr},
    path::Path,
    sync::Arc,
    time::Duration,
};

use clap::Parser;
use cli::{CliArgs, shutdown_signal};
use device_service::HostedControlPlane;
use server_common::{port_override, public_base_url, serve};

use env_logger::Env;

use tokio::{select, spawn, time::sleep};
use tokio_util::sync::CancellationToken;
use tower_http::{compression::CompressionLayer, cors::CorsLayer, trace::TraceLayer};

use crate::runtime::build_configured_router;

#[derive(clap::Parser, Debug)]
enum DeviceCommand {
    #[cfg(all(unix, feature = "independent"))]
    #[command(
        about = "LOCAL destructive reset of the selected independent Management config. Stop its host first. Deletes local data and exact protected secrets; requires explicit OS CA trust removal with native consent. Does not revoke remote membership or reset the app."
    )]
    ResetIndependent {
        #[arg(
            long,
            required = true,
            help = "Explicitly remove this host's OS CA trust; retain evidence on denial/failure"
        )]
        remove_os_trust: bool,
    },
    Serve {
        #[arg(long, short = 'p')]
        port: Option<u16>,
        #[arg(long, short = 'H')]
        host: Option<IpAddr>,
    },
    #[cfg(feature = "completions")]
    Completions { shell: cli::Shell },
}

pub async fn run() -> io::Result<()> {
    match dotenvy::dotenv() {
        Ok(_) => {}
        Err(e) => {
            eprintln!("failed to load .env file: {}", e);
        }
    }

    let args = CliArgs::<DeviceCommand>::parse();

    let cancellation_token = CancellationToken::new();

    #[cfg(all(unix, feature = "independent"))]
    if let Some(DeviceCommand::ResetIndependent { remove_os_trust }) = args.command.as_ref() {
        let _ = dotenvy::dotenv();
        let config = crate::startup::load_config(Path::new(&args.config))?;
        return crate::independent_reset::reset_independent(&config, *remove_os_trust, || Ok(()))
            .await;
    }

    #[cfg(all(unix, feature = "independent"))]
    let mut app_config = Arc::new(crate::startup::load_config(Path::new(&args.config))?);
    #[cfg(not(all(unix, feature = "independent")))]
    let mut app_config = Arc::new(match AppConfig::try_from(Path::new(&args.config)) {
        Ok(app_config) => app_config,
        Err(e) => {
            eprintln!("failed to load config {:?}: {}", args.config, e);
            AppConfig::default()
        }
    });

    // PUBLIC_BASE_URL advertises the origin; PORT overrides the configured port.
    // Neither moves the listener off the configured host.
    let has_public_base = public_base_url().is_some();
    let port_env = port_override()?;
    if has_public_base || port_env.is_some() {
        let mut config = Arc::try_unwrap(app_config).unwrap_or_else(|arc| (*arc).clone());
        if let Some(base_url) = public_base_url() {
            config.api_public_uri = base_url.trim_end_matches('/').to_string();
        }
        if let Some(port) = port_env {
            config.server.port = port;
        }
        app_config = Arc::new(config);
    }

    #[cfg(all(unix, feature = "independent"))]
    if !has_public_base && matches!(args.command, None | Some(DeviceCommand::Serve { .. })) {
        let (host, port) = match args.command.as_ref() {
            Some(DeviceCommand::Serve { host, port }) => (*host, *port),
            _ => (None, None),
        };
        let configured_host = app_config.server.host;
        let setup_host = host.unwrap_or_else(|| {
            if configured_host.is_unspecified() {
                std::net::Ipv4Addr::LOCALHOST.into()
            } else {
                configured_host
            }
        });
        let address = SocketAddr::new(setup_host, port.unwrap_or(app_config.server.port));
        if let Some(setup) = crate::startup::prepare_setup(&app_config, address)? {
            let shutdown = shutdown_signal(cancellation_token.clone());
            let serving = crate::independent_create::serve_independent_create(
                app_config.clone(),
                setup,
                cancellation_token.clone(),
            );
            tokio::pin!(shutdown, serving);
            return select! {
                result = &mut serving => result,
                () = &mut shutdown => serving.await,
            };
        }
    }

    env_logger::Builder::from_env(
        Env::default().default_filter_or(format!("{},automerge=warn", app_config.log_level)),
    )
    .init();

    let required = |name: &str| {
        std::env::var(name).map_err(|e| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("{name} is required: {e}"),
            )
        })
    };
    let control = HostedControlPlane::new_with_services(
        &app_config.idp_api_base,
        &app_config.storage_api_base,
        &app_config.expected_issuer,
    )
    .and_then(|control| {
        control.with_idp_service_client(
            required("SERVER_IDP_OAUTH_CLIENT_ID").map_err(|error| error.to_string())?,
            required("SERVER_IDP_OAUTH_CLIENT_SECRET").map_err(|error| error.to_string())?,
            required("SERVER_IDP_SERVICE_AUDIENCE").map_err(|error| error.to_string())?,
        )
    })
    .map_err(std::io::Error::other)?;
    let control = match app_config
        .idp_permission_evaluator_client_id
        .as_deref()
        .filter(|client| !client.trim().is_empty())
    {
        Some(client) => control
            .with_permission_evaluator(client)
            .map_err(std::io::Error::other)?,
        None => control,
    };
    let (router, node) = Box::pin(build_configured_router(&app_config, Arc::new(control))).await?;
    let router = router
        .layer(CorsLayer::very_permissive().allow_private_network(true))
        .layer(TraceLayer::new_for_http())
        .layer(CompressionLayer::new().gzip(app_config.server.gzip));

    let run_serve = |host: Option<IpAddr>, port: Option<u16>| {
        let addr = SocketAddr::from((
            host.unwrap_or(app_config.server.host),
            port.unwrap_or(app_config.server.port),
        ));

        Ok::<_, io::Error>(spawn(serve(router, addr, cancellation_token.clone())))
    };

    let command_handle = match args.command {
        #[cfg(all(unix, feature = "independent"))]
        Some(DeviceCommand::ResetIndependent { .. }) => {
            return Err(io::Error::other("reset must run before serving"));
        }
        #[cfg(feature = "completions")]
        Some(DeviceCommand::Completions { shell }) => {
            spawn(async move { cli::run_completions(shell).await })
        }
        Some(DeviceCommand::Serve { host, port }) => run_serve(host, port)?,
        None => run_serve(None, None)?,
    };

    shutdown_signal(cancellation_token).await;

    let shutdown_timeout = Duration::from_secs(10);
    let mut command_handle = command_handle;
    select! {
      res = &mut command_handle => {
        match res {
          Ok(Ok(_)) => log::info!("server shutdown complete"),
          Ok(Err(e)) => log::error!("command error: {}", e),
          Err(e) => log::error!("join error: {}", e),
        }
      }
      _ = sleep(shutdown_timeout) => {
        log::warn!("server shutdown timed out after {:?}, aborting serve task", shutdown_timeout);
        command_handle.abort();
        sleep(Duration::from_millis(100)).await;
      }
    }

    node.shutdown().await
}

#[cfg(test)]
mod tests {
    use clap::Parser;
    use cli::CliArgs;

    use super::DeviceCommand;

    #[cfg(unix)]
    #[test]
    fn local_reset_requires_explicit_os_trust_removal() {
        CliArgs::<DeviceCommand>::try_parse_from(["device-server", "reset-independent"])
            .unwrap_err();
        CliArgs::<DeviceCommand>::try_parse_from([
            "device-server",
            "reset-independent",
            "--remove-os-trust",
        ])
        .expect("explicit local trust removal");
    }

    #[test]
    fn independent_startup_accepts_no_config_and_explicit_serve() {
        CliArgs::<DeviceCommand>::try_parse_from(["device-server"]).expect("default launch");
        CliArgs::<DeviceCommand>::try_parse_from(["device-server", "serve", "--port", "3002"])
            .expect("explicit serving launch");
    }
}
