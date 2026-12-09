//! Daemon start-up and shutdown.
//!
//! Order matters: configuration is validated and the port is bound before anything is written to disk, so a bad
//! start leaves no files behind; from the moment the runtime files (control file, PID file, socket) exist, any
//! failure removes them again.

use std::future::IntoFuture;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;
use tokio::sync::watch;
use tracing::{error, info, warn};

use crate::arch::HostArch;
use crate::auth::bootstrap::{
    ensure_admin_user, validate_admin_password_setting, warn_if_initial_credentials_left,
    INITIAL_CREDENTIALS_FILE,
};
use crate::auth::password::dummy_password_hash;
use crate::auth::rate_limit::LoginLimiter;
use crate::auth::secret::{
    jwt_secret_from_env, load_or_create_jwt_keys, DEFAULT_SECRET_FILE, MIN_SECRET_BYTES,
    TOO_SHORT_MSG,
};
use crate::auth::ticket::ConsoleTickets;
use crate::control::{self, ControlCredentials, ControlRequest, ControlServer};
use crate::db::init_db;
use crate::docker::DockerManager;
use crate::error::AppError;
use crate::server::{create_router, AppState, HealthCache};
use crate::servers;
use crate::templates::TemplateManager;

const DEFAULT_PORT: u16 = 8080;
/// Loopback by default: the panel speaks plain HTTP and controls Docker (root-equivalent), so reaching it from
/// other machines must be an explicit choice, ideally through a TLS reverse proxy.
const DEFAULT_BIND_ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const DEFAULT_DATABASE_URL: &str = "sqlite:data/furnarius.db";
const DEFAULT_TEMPLATES_DIR: &str = "templates";

/// After a stop request, how long open connections (such as live consoles) get to finish before the daemon
/// exits anyway.
pub const SHUTDOWN_GRACE: Duration = Duration::from_secs(10);

/// Everything the environment configures, validated before the daemon touches the disk.
/// Not `Debug`-derived: it holds secrets that must never reach a log.
pub struct StartupConfig {
    pub bind_address: IpAddr,
    pub port: u16,
    pub database_url: String,
    pub templates_dir: String,
    pub jwt_env_secret: Option<String>,
    pub admin_password: Option<String>,
}

impl std::fmt::Debug for StartupConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StartupConfig")
            .field("bind_address", &self.bind_address)
            .field("port", &self.port)
            .field("database_url", &self.database_url)
            .field("templates_dir", &self.templates_dir)
            .field(
                "jwt_env_secret",
                &self.jwt_env_secret.as_ref().map(|_| "<redacted>"),
            )
            .field(
                "admin_password",
                &self.admin_password.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

/// `DATABASE_URL`, or the default embedded database under `data/`.
pub fn database_url_from_env() -> String {
    std::env::var("DATABASE_URL").unwrap_or_else(|_| DEFAULT_DATABASE_URL.to_owned())
}

/// `PORT` as the daemon reads it, or the default when unset.
pub fn port_from_env() -> Result<u16, AppError> {
    parse_port(std::env::var("PORT").ok())
}

fn parse_port(value: Option<String>) -> Result<u16, AppError> {
    let Some(value) = value else {
        return Ok(DEFAULT_PORT);
    };
    value
        .parse::<u16>()
        .ok()
        .filter(|port| *port != 0)
        .ok_or_else(|| AppError::Config("PORT must be a number between 1 and 65535".into()))
}

fn parse_bind_address(value: Option<String>) -> Result<IpAddr, AppError> {
    let Some(value) = value else {
        return Ok(DEFAULT_BIND_ADDRESS);
    };
    value.trim().parse::<IpAddr>().map_err(|_| {
        AppError::Config(
            "BIND_ADDRESS must be an IP address, such as 127.0.0.1, ::1 or 0.0.0.0".into(),
        )
    })
}

/// Warning logged when the panel is reachable from other machines: it serves plain HTTP, so passwords and
/// session tokens would cross the network in clear text unless a TLS reverse proxy sits in front of it.
pub fn exposure_warning(bind_address: IpAddr) -> Option<String> {
    if bind_address.is_loopback() {
        return None;
    }
    Some(format!(
        "The panel listens on {bind_address}, outside loopback, over plain HTTP without TLS: passwords and \
         session tokens travel unencrypted and anyone who can reach the port can try to log in. Put a TLS \
         reverse proxy in front of it (see docs/configuration.md) and keep this port closed in the firewall, or set \
         BIND_ADDRESS=127.0.0.1 and use an SSH tunnel."
    ))
}

impl StartupConfig {
    pub fn from_env() -> Result<Self, AppError> {
        // Read through the dedicated helper: `std::env::var(..).ok()` would turn a non-UTF-8 secret into
        // "unset" and silently switch to the secret file (fail closed instead).
        let jwt_env_secret = jwt_secret_from_env()?;
        Self::from_lookup(|name| match name {
            "JWT_SECRET" => jwt_env_secret.clone(),
            other => std::env::var(other).ok(),
        })
    }

    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, AppError> {
        let port = parse_port(lookup("PORT"))?;
        let bind_address = parse_bind_address(lookup("BIND_ADDRESS"))?;

        let jwt_env_secret = lookup("JWT_SECRET");
        if jwt_env_secret
            .as_ref()
            .is_some_and(|secret| secret.len() < MIN_SECRET_BYTES)
        {
            return Err(AppError::Config(TOO_SHORT_MSG.to_owned()));
        }

        let admin_password = lookup("ADMIN_PASSWORD");
        if let Some(password) = &admin_password {
            validate_admin_password_setting(password)?;
        }

        Ok(Self {
            bind_address,
            port,
            database_url: lookup("DATABASE_URL").unwrap_or_else(|| DEFAULT_DATABASE_URL.to_owned()),
            templates_dir: lookup("TEMPLATES_DIR")
                .unwrap_or_else(|| DEFAULT_TEMPLATES_DIR.to_owned()),
            jwt_env_secret,
            admin_password,
        })
    }
}

/// Runs the daemon until a signal or a control `stop` arrives, then shuts down in an orderly way.
pub async fn run_daemon(config: StartupConfig) -> Result<(), AppError> {
    info!("Starting Furnarius...");

    if let Some(pid) = control::send(ControlRequest::Status).await? {
        return Err(AppError::Config(format!(
            "Furnarius is already running in this directory (PID {pid})"
        )));
    }

    let addr = SocketAddr::new(config.bind_address, config.port);
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|err| AppError::Config(format!("Cannot listen on {addr}: {err}")))?;
    if let Some(message) = exposure_warning(config.bind_address) {
        warn!("{message}");
    }

    // Nobody answers, so leftovers of a crashed run (control file, socket) are stale.
    control::clear_runtime_files().await?;

    let (shutdown, _unused_receiver) = watch::channel(false);
    let shutdown = Arc::new(shutdown);
    let outcome = serve(config, listener, shutdown).await;

    // Also on failure: the files describe a daemon that no longer exists.
    if let Err(err) = control::clear_runtime_files().await {
        warn!(error = %err, "Could not remove the daemon's runtime files");
    }
    outcome?;
    info!("Furnarius shut down cleanly.");
    Ok(())
}

async fn serve(
    config: StartupConfig,
    listener: TcpListener,
    shutdown: Arc<watch::Sender<bool>>,
) -> Result<(), AppError> {
    let control_task = start_control_channel(shutdown.clone()).await?;
    let outcome = run_services(config, listener, shutdown).await;
    // Stops answering `status`, which is how `furnarius stop` notices that the shutdown is finishing.
    control_task.abort();
    outcome
}

/// Creates the endpoint, then publishes the control and PID files, and serves requests in the background.
async fn start_control_channel(
    shutdown: Arc<watch::Sender<bool>>,
) -> Result<tokio::task::JoinHandle<()>, AppError> {
    let credentials = ControlCredentials::generate()?;
    let server = ControlServer::bind(&credentials.endpoint)
        .await
        .map_err(|err| AppError::Config(format!("Cannot open the control channel: {err}")))?;
    let pid = std::process::id();

    let files = credentials.clone();
    tokio::task::spawn_blocking(move || control::write_runtime_files(&files, pid))
        .await
        .map_err(|e| AppError::Internal(format!("Spawn blocking error: {e}")))?
        .map_err(|err| {
            AppError::Config(format!("Cannot write the daemon's runtime files: {err}"))
        })?;

    Ok(tokio::spawn(server.run(credentials.token, pid, shutdown)))
}

async fn run_services(
    config: StartupConfig,
    listener: TcpListener,
    shutdown: Arc<watch::Sender<bool>>,
) -> Result<(), AppError> {
    // Zero shell subprocess invocations to learn the architecture.
    let host_arch = HostArch::current();
    info!(
        arch = host_arch.as_str(),
        requires_x86_emulation = host_arch.requires_x86_emulation(),
        "Detected CPU architecture"
    );

    // Paths first: a bad TEMPLATES_DIR or DATABASE_URL must fail before anything is created (secret file, admin
    // account and credentials file).
    let template_manager = TemplateManager::init(&config.templates_dir).await?;
    let db_pool = init_db(&config.database_url).await?;

    // Mandatory secret, never a known default (rules.md §3.1).
    let jwt_env_secret = config.jwt_env_secret;
    let jwt_keys = tokio::task::spawn_blocking(move || {
        load_or_create_jwt_keys(jwt_env_secret, Path::new(DEFAULT_SECRET_FILE))
    })
    .await
    .map_err(|e| AppError::Internal(format!("Spawn blocking error: {e}")))??;

    ensure_admin_user(
        &db_pool,
        config.admin_password,
        Path::new(INITIAL_CREDENTIALS_FILE),
        config.port,
    )
    .await?;
    tokio::task::spawn_blocking(|| {
        warn_if_initial_credentials_left(Path::new(INITIAL_CREDENTIALS_FILE))
    })
    .await
    .map_err(|e| AppError::Internal(format!("Spawn blocking error: {e}")))?;

    // Computed now so the first failed login of an unknown user is not slower than the rest.
    dummy_password_hash().await?;

    let docker_manager = DockerManager::connect();
    match docker_manager.check_health().await {
        Ok(version) => info!(
            version = version.version.as_deref().unwrap_or("unknown"),
            "Docker daemon connected successfully"
        ),
        Err(err) => warn!(
            error = %err,
            "Docker is not reachable; container operations will fail until it is available"
        ),
    }

    let app_state = Arc::new(AppState {
        docker: docker_manager,
        arch: host_arch,
        db: db_pool,
        templates: template_manager,
        jwt_keys,
        console_tickets: ConsoleTickets::default(),
        login_limiter: LoginLimiter::default(),
        health: HealthCache::default(),
    });

    // Runs for the daemon's lifetime and is dropped with the runtime on shutdown. If Docker is unreachable now,
    // it keeps retrying with backoff (the daemon starts without Docker too).
    tokio::spawn(servers::status_sync::run(app_state.clone()));

    let app = create_router(app_state);
    info!(
        "Furnarius web & API server listening on http://{}",
        listener.local_addr()?
    );

    let signal_shutdown = shutdown.clone();
    tokio::spawn(async move {
        shutdown_signal().await;
        signal_shutdown.send_replace(true);
    });

    serve_until_stopped(listener, app, &shutdown).await
}

/// Serves until the shutdown flag is set, then lets open connections finish for at most `SHUTDOWN_GRACE`.
async fn serve_until_stopped(
    listener: TcpListener,
    app: axum::Router,
    shutdown: &watch::Sender<bool>,
) -> Result<(), AppError> {
    let mut graceful = shutdown.subscribe();
    let mut grace_clock = shutdown.subscribe();
    // Connection info gives the login limiter the client address.
    let server = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        let _ = graceful.wait_for(|stopped| *stopped).await;
    });
    let mut server = std::pin::pin!(server.into_future());

    tokio::select! {
        result = &mut server => result.map_err(AppError::from),
        () = async {
            let _ = grace_clock.wait_for(|stopped| *stopped).await;
            tokio::time::sleep(SHUTDOWN_GRACE).await;
        } => {
            warn!(
                grace_secs = SHUTDOWN_GRACE.as_secs(),
                "Open connections did not finish in time; shutting down anyway"
            );
            Ok(())
        }
    }
}

/// Completes when the process receives Ctrl+C or SIGTERM.
async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(err) = tokio::signal::ctrl_c().await {
            error!(error = %err, "Failed to install Ctrl+C signal handler");
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(err) => {
                error!(error = %err, "Failed to install SIGTERM signal handler");
            }
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {
            info!("Received termination signal (Ctrl+C), starting graceful shutdown...");
        },
        _ = terminate => {
            info!("Received SIGTERM signal, starting graceful shutdown...");
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn config_from(pairs: &[(&str, &str)]) -> Result<StartupConfig, AppError> {
        let vars: HashMap<String, String> = pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        StartupConfig::from_lookup(|name| vars.get(name).cloned())
    }

    fn config_error(pairs: &[(&str, &str)]) -> String {
        match config_from(pairs) {
            Err(AppError::Config(message)) => message,
            other => panic!("expected a Config error, got {other:?}"),
        }
    }

    #[test]
    fn a_weak_admin_password_is_a_configuration_error() {
        let message = config_error(&[("ADMIN_PASSWORD", "elevenchars")]);
        assert!(
            message.starts_with("ADMIN_PASSWORD must be between 12 and 128 characters long"),
            "{message}"
        );
        assert!(
            !message.contains("elevenchars"),
            "message echoes the password"
        );

        assert!(config_from(&[("ADMIN_PASSWORD", "twelve-chars")]).is_ok());
    }

    #[test]
    fn a_short_jwt_secret_is_rejected_and_unset_variables_use_defaults() {
        let message = config_error(&[("JWT_SECRET", "too-short")]);
        assert!(message.contains("JWT_SECRET"), "{message}");

        let defaults = config_from(&[]).unwrap();
        assert_eq!(defaults.port, 8080);
        assert_eq!(defaults.bind_address, IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_eq!(defaults.database_url, "sqlite:data/furnarius.db");
        assert_eq!(defaults.templates_dir, "templates");
        assert!(defaults.jwt_env_secret.is_none() && defaults.admin_password.is_none());
    }

    #[test]
    fn the_port_must_be_a_valid_number() {
        assert_eq!(config_from(&[("PORT", "9000")]).unwrap().port, 9000);
        for invalid in ["0", "65536", "abc", ""] {
            let message = config_error(&[("PORT", invalid)]);
            assert!(message.contains("PORT"), "{message}");
        }
    }

    #[test]
    fn the_bind_address_must_be_an_ip_address() {
        let any: IpAddr = "0.0.0.0".parse().unwrap();
        assert_eq!(
            config_from(&[("BIND_ADDRESS", "0.0.0.0")])
                .unwrap()
                .bind_address,
            any
        );
        let ipv6_loopback: IpAddr = "::1".parse().unwrap();
        assert_eq!(
            parse_bind_address(Some(" ::1 ".into())).unwrap(),
            ipv6_loopback
        );
        for invalid in ["localhost", "", "127.0.0.1:8080", "300.0.0.1"] {
            let message = config_error(&[("BIND_ADDRESS", invalid)]);
            assert!(message.contains("BIND_ADDRESS"), "{message}");
        }
    }

    #[test]
    fn only_non_loopback_addresses_trigger_the_plain_http_warning() {
        for loopback in ["127.0.0.1", "127.1.2.3", "::1"] {
            assert!(
                exposure_warning(loopback.parse().unwrap()).is_none(),
                "{loopback}"
            );
        }
        for exposed in ["0.0.0.0", "::", "192.0.2.1"] {
            let message = exposure_warning(exposed.parse().unwrap())
                .unwrap_or_else(|| panic!("no warning for {exposed}"));
            assert!(
                message.contains("without TLS") && message.contains("reverse proxy"),
                "{message}"
            );
        }
    }

    #[test]
    fn debug_output_hides_the_secrets() {
        let config = config_from(&[
            ("JWT_SECRET", &"s".repeat(40)),
            ("ADMIN_PASSWORD", "twelve-chars"),
        ])
        .unwrap();
        let shown = format!("{config:?}");
        assert!(
            !shown.contains("twelve-chars") && !shown.contains(&"s".repeat(40)),
            "{shown}"
        );
    }

    #[test]
    fn parse_port_defaults_when_unset_and_rejects_invalid_values() {
        assert_eq!(parse_port(None).unwrap(), 8080);
        assert_eq!(parse_port(Some("9000".into())).unwrap(), 9000);
        for invalid in ["0", "abc"] {
            let message = parse_port(Some(invalid.into())).unwrap_err().to_string();
            assert!(message.contains("PORT"), "{message}");
        }
    }
}
