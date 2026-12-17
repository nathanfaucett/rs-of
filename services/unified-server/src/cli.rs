#[cfg(any(
    feature = "test-fixtures",
    all(unix, feature = "independent-contracts")
))]
use std::env;
#[cfg(feature = "test-fixtures")]
use std::{
    fs,
    net::{Ipv4Addr, SocketAddr},
};
use std::{
    io,
    net::{IpAddr, Ipv4Addr},
    path::{Path, PathBuf},
};

use clap::{Parser, Subcommand};
use cli::args::CliArgs;
#[cfg(any(
    feature = "test-fixtures",
    all(unix, feature = "independent-contracts")
))]
use cli::shutdown_signal::shutdown_signal;
#[cfg(any(
    feature = "test-fixtures",
    all(unix, feature = "independent-contracts")
))]
use tokio::spawn;
#[cfg(any(
    feature = "test-fixtures",
    all(unix, feature = "independent-contracts")
))]
use tokio_util::sync::CancellationToken;

#[cfg(feature = "test-fixtures")]
use crate::{SeedConfig, UnifiedConfig, serve_seeded};
#[cfg(all(unix, feature = "independent-contracts"))]
use crate::{
    first_run::{ProxyMode, serve as serve_first_run},
    serve_config::ServeConfig,
};

#[derive(Subcommand)]
#[cfg_attr(
    feature = "test-fixtures",
    command(
        long_about = "Unified Node server. Do not expose seeded credentials to untrusted networks."
    )
)]
enum Command {
    #[cfg(all(unix, feature = "independent-contracts"))]
    /// Serve the unified Node over HTTP using a config file and environment overrides.
    Serve {
        /// Override the configured listen host.
        #[arg(long, short = 'H')]
        host: Option<IpAddr>,
        /// Override the configured port and PORT.
        #[arg(long, short = 'p')]
        port: Option<u16>,
    },
    /// Start the explicit seeded development fixture.
    #[cfg(feature = "test-fixtures")]
    Seeded {
        #[arg(long, default_value = ".tmp/unified-seeded")]
        data_dir: PathBuf,
        #[arg(long, default_value_t = 1355)]
        port: u16,
        #[arg(long)]
        origin: Option<String>,
        /// Allow this exact browser app origin (repeatable); defaults to the Portless browser applications.
        #[arg(long = "app-origin", value_name = "ORIGIN")]
        app_origins: Vec<String>,
        /// Also allow this exact browser origin to run the seeded Join flow.
        #[arg(long)]
        join_origin: Option<String>,
        #[arg(
            long,
            help = "JSON file with additional users: {\"users\":[{\"username\":\"test\",\"password\":\"secret\"}]}"
        )]
        seed: Option<PathBuf>,
    },
    #[cfg(all(unix, feature = "independent-contracts"))]
    /// Set up this Node through local Portless HTTPS, without seed data.
    Setup {
        #[arg(long, default_value = ".data")]
        data_dir: PathBuf,
        #[arg(long)]
        origin: Option<String>,
        /// Record this exact browser app origin in the retained Node choice (repeatable); defaults to the Portless browser applications.
        #[arg(long = "app-origin", value_name = "ORIGIN")]
        app_origins: Vec<String>,
    },
    #[cfg(feature = "completions")]
    Completions { shell: clap_complete::Shell },
    #[cfg(not(any(
        feature = "test-fixtures",
        feature = "completions",
        all(unix, feature = "independent-contracts")
    )))]
    #[command(hide = true)]
    Unavailable,
}

type Args = CliArgs<Command>;

/// Runs the local unified server command.
///
/// # Errors
/// Returns an error for seed input, configuration, startup, or serving failure.
pub async fn run() -> io::Result<()> {
    let args = Args::parse();
    match args.command.unwrap_or_else(default_command) {
        #[cfg(all(unix, feature = "independent-contracts"))]
        Command::Serve { host, port } => {
            let config = ServeConfig::load(Path::new(&args.config))?;
            let host = host.unwrap_or(config.server.host);
            let port = port.unwrap_or(config.server.port);
            let public_base_url = config.public_base_url;
            let ui_public_uri = config.ui_public_uri;
            let app_origins = config.app_origins;
            let data_dir = config.data_dir;
            let log_level = config.log_level.clone();
            with_shutdown(&log_level, |shutdown| {
                serve_first_run(
                    data_dir,
                    ui_public_uri,
                    public_base_url,
                    app_origins,
                    host,
                    port,
                    ProxyMode::Direct,
                    shutdown,
                )
            })
            .await
        }
        #[cfg(feature = "test-fixtures")]
        Command::Seeded {
            data_dir,
            port,
            origin,
            app_origins,
            join_origin,
            seed,
        } => run_seeded(data_dir, port, origin, app_origins, join_origin, seed).await,
        #[cfg(all(unix, feature = "independent-contracts"))]
        Command::Setup {
            data_dir,
            origin,
            app_origins,
        } => {
            let public_origin = env::var("PORTLESS_URL")
                .map_err(|_error| io::Error::other("setup requires the Portless HTTPS URL"))?;
            let port = env::var("PORT")
                .ok()
                .and_then(|port| port.parse::<u16>().ok())
                .filter(|port| *port != 0)
                .ok_or_else(|| io::Error::other("setup requires a nonzero Portless PORT"))?;
            if env::var("PUBLIC_BASE_URL").is_ok_and(|url| url != public_origin) {
                return Err(io::Error::other("setup public URL must match PORTLESS_URL"));
            }
            let origin = origin.map_or_else(|| portless_app(&public_origin, "management"), Ok)?;
            let app_origins = browser_app_origins(&public_origin, app_origins)?;
            with_shutdown("warn", |shutdown| {
                serve_first_run(
                    data_dir,
                    origin,
                    public_origin,
                    app_origins,
                    Ipv4Addr::LOCALHOST.into(),
                    port,
                    ProxyMode::Portless,
                    shutdown,
                )
            })
            .await
        }
        #[cfg(feature = "completions")]
        Command::Completions { shell } => {
            use clap::CommandFactory;
            clap_complete::generate(
                shell,
                &mut Args::command(),
                "unified-server",
                &mut io::stdout(),
            );
            Ok(())
        }
        #[cfg(not(any(
            feature = "test-fixtures",
            feature = "completions",
            all(unix, feature = "independent-contracts")
        )))]
        Command::Unavailable => Err(io::Error::other("no server commands enabled")),
    }
}

#[cfg(feature = "test-fixtures")]
async fn run_seeded(
    data_dir: PathBuf,
    port: u16,
    origin: Option<String>,
    app_origins: Vec<String>,
    join_origin: Option<String>,
    seed: Option<PathBuf>,
) -> io::Result<()> {
    let seed = seed
        .map(|path| -> io::Result<SeedConfig> {
            serde_json::from_slice(&fs::read(path)?).map_err(io::Error::other)
        })
        .transpose()?;
    let public_base_url = server_common::public_base_url();
    let fixture_origin = |app: &str| {
        public_base_url
            .as_deref()
            .and_then(|base| portless_app(base, app).ok())
            .unwrap_or_else(|| format!("https://{app}.localhost:1355"))
    };
    let origin = origin.unwrap_or_else(|| fixture_origin("management"));
    let app_origins = if app_origins.is_empty() {
        BROWSER_APPS.map(fixture_origin).to_vec()
    } else {
        app_origins
    };
    let port = env::var("PORT")
        .ok()
        .and_then(|port| port.parse::<u16>().ok())
        .unwrap_or(port);
    let config = UnifiedConfig {
        listen_addr: SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
        public_base_url,
        data_dir,
        origin,
        app_origins,
        join_origin,
        seed,
    };
    with_shutdown("warn", |shutdown| serve_seeded(config, shutdown)).await
}

#[cfg(all(unix, feature = "independent-contracts"))]
const fn default_command() -> Command {
    Command::Serve {
        host: None,
        port: None,
    }
}

#[cfg(not(all(unix, feature = "independent-contracts")))]
fn default_command() -> Command {
    #[cfg(not(any(
        feature = "test-fixtures",
        feature = "completions",
        all(unix, feature = "independent-contracts")
    )))]
    return Command::Unavailable;
    #[cfg(any(feature = "test-fixtures", feature = "completions"))]
    unreachable!("non-unix unified server has no default command")
}

#[cfg(any(
    feature = "test-fixtures",
    all(unix, feature = "independent-contracts")
))]
async fn with_shutdown<F: Future<Output = io::Result<()>>>(
    default_log: &str,
    run: impl FnOnce(CancellationToken) -> F,
) -> io::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(default_log)).init();
    let cancellation = CancellationToken::new();
    let signal = spawn(shutdown_signal(cancellation.clone()));
    let result = run(cancellation).await;
    signal.abort();
    result
}

#[cfg(any(
    feature = "test-fixtures",
    all(unix, feature = "independent-contracts")
))]
/** Browser application names whose Portless origins the Node allows by default. */
#[cfg(any(
    feature = "test-fixtures",
    all(unix, feature = "independent-contracts")
))]
const BROWSER_APPS: [&str; 2] = ["password-manager", "logger"];

/// The browser origins this Node allows, or the caller's exact origins.
#[cfg(any(
    feature = "test-fixtures",
    all(unix, feature = "independent-contracts")
))]
fn browser_app_origins(base: &str, given: Vec<String>) -> io::Result<Vec<String>> {
    if !given.is_empty() {
        return Ok(given);
    }
    BROWSER_APPS
        .iter()
        .map(|app| portless_app(base, app))
        .collect()
}

fn portless_app(base: &str, app: &str) -> io::Result<String> {
    let mut url = reqwest::Url::parse(base).map_err(io::Error::other)?;
    let prefix = match url.host_str() {
        Some("unified.localhost") => "",
        Some(host) => host
            .strip_suffix("unified.localhost")
            .filter(|prefix| prefix.ends_with('.'))
            .ok_or_else(|| {
                io::Error::other("use the unified Portless name or pass the exact app origins")
            })?,
        None => return Err(io::Error::other("Portless URL has no hostname")),
    };
    let host = format!("{prefix}{app}.localhost");
    url.set_host(Some(&host)).map_err(io::Error::other)?;
    Ok(url.origin().ascii_serialization())
}

#[cfg(any(
    feature = "test-fixtures",
    all(unix, feature = "independent-contracts")
))]
#[cfg(test)]
mod tests {
    use super::browser_app_origins;

    #[test]
    fn default_browser_app_origins_cover_every_local_app() {
        let origins = browser_app_origins("https://unified.localhost:1357", Vec::new())
            .expect("default browser origins");
        assert_eq!(
            origins,
            vec![
                "https://password-manager.localhost:1357".to_string(),
                "https://logger.localhost:1357".to_string(),
            ]
        );
    }

    #[test]
    fn default_browser_app_origins_keep_a_worktree_prefix() {
        let origins = browser_app_origins("https://quiet.unified.localhost:1357", Vec::new())
            .expect("prefixed browser origins");
        assert_eq!(
            origins,
            vec![
                "https://quiet.password-manager.localhost:1357".to_string(),
                "https://quiet.logger.localhost:1357".to_string(),
            ]
        );
    }

    #[test]
    fn given_browser_app_origins_win() {
        let given = vec!["https://logger.example.test".to_string()];
        let origins = browser_app_origins("https://unified.localhost:1357", given.clone())
            .expect("given origins");
        assert_eq!(origins, given);
    }
}
