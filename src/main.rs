mod arch;
mod auth;
mod db;
mod docker;
mod error;
mod server;
mod servers;
mod templates;
mod ws;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use tracing::{error, info};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

use crate::arch::HostArch;
use crate::auth::ensure_admin_user;
use crate::auth::secret::{jwt_secret_from_env, load_or_create_jwt_keys, DEFAULT_SECRET_FILE};
use crate::auth::ticket::ConsoleTickets;
use crate::db::init_db;
use crate::docker::DockerManager;
use crate::error::AppError;
use crate::server::{create_router, AppState};
use crate::templates::TemplateManager;

#[tokio::main]
async fn main() -> Result<(), AppError> {
    // Check CLI commands (daemon, stop, status, reset-password)
    if handle_cli_args().await? {
        return Ok(());
    }

    // Initialize structured logging / tracing
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "hornero=info,tower_http=info".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    info!("Starting Hornero...");

    // Record PID if running as worker daemon
    let _ = std::fs::create_dir_all("data");
    let _ = std::fs::write("data/hornero.pid", std::process::id().to_string());

    // 1. Detect Host Architecture (Zero shell subprocess invocations)
    let host_arch = HostArch::current();
    info!(
        arch = host_arch.as_str(),
        requires_x86_emulation = host_arch.requires_x86_emulation(),
        "Detected CPU architecture"
    );

    // 2. Load JWT signing keys (mandatory secret, never a known default — rules.md §3.1)
    let jwt_keys = tokio::task::spawn_blocking(|| {
        jwt_secret_from_env().and_then(|env_secret| {
            load_or_create_jwt_keys(env_secret, Path::new(DEFAULT_SECRET_FILE))
        })
    })
    .await
    .map_err(|e| AppError::Internal(format!("Spawn blocking error: {e}")))?
    .inspect_err(|err| error!(error = %err, "Cannot start: invalid JWT secret configuration"))?;

    // 3. Initialize Embedded SQLite Database
    let db_path =
        std::env::var("DATABASE_URL").unwrap_or_else(|_| "sqlite:data/hornero.db".to_string());
    let db_pool = init_db(&db_path).await?;

    // 4. Ensure Default Administrator Account exists
    ensure_admin_user(&db_pool).await?;

    // 5. Initialize Game Templates Engine
    let templates_dir = std::env::var("TEMPLATES_DIR").unwrap_or_else(|_| "templates".to_string());
    let template_manager = TemplateManager::init(&templates_dir).await?;

    // 6. Connect to Docker API directly (Zero Docker CLI invocations)
    let docker_manager = match DockerManager::connect() {
        Ok(manager) => {
            match manager.check_health().await {
                Ok(version) => {
                    info!(
                        version = version.version.as_deref().unwrap_or("unknown"),
                        "Docker daemon connected successfully"
                    );
                }
                Err(err) => {
                    error!(
                        error = %err,
                        "Warning: Docker daemon is currently unreachable. Container operations will fail until started."
                    );
                }
            }
            manager
        }
        Err(err) => {
            error!(error = %err, "Failed to initialize Docker client");
            return Err(err);
        }
    };

    // 7. Build Shared Application State
    let app_state = Arc::new(AppState {
        docker: docker_manager,
        arch: host_arch,
        db: db_pool,
        templates: template_manager,
        jwt_keys,
        console_tickets: ConsoleTickets::default(),
    });

    // 8. Configure Axum Router
    let app = create_router(app_state);

    // 9. Bind TCP listener with Graceful Shutdown
    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(8080);

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    info!("Hornero web & API server listening on http://{}", addr);

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    let _ = std::fs::remove_file("data/hornero.pid");
    info!("Hornero shut down cleanly.");
    Ok(())
}

/// Handles CLI arguments such as --daemon, stop, status, reset-password.
/// Returns Ok(true) if the command was handled and the calling process should exit.
async fn handle_cli_args() -> Result<bool, AppError> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() > 1 {
        match args[1].as_str() {
            "--daemon" | "-d" | "start" => {
                spawn_daemon_process()?;
                return Ok(true);
            }
            "stop" => {
                stop_daemon_process()?;
                return Ok(true);
            }
            "status" => {
                check_daemon_status();
                return Ok(true);
            }
            "reset-password" => {
                let new_pass = if args.len() > 2 {
                    args[2].clone()
                } else {
                    let rand_suffix = &uuid::Uuid::new_v4().simple().to_string()[..12];
                    format!("gs-{rand_suffix}")
                };
                reset_admin_password(&new_pass).await?;
                return Ok(true);
            }
            "--worker" => {
                // Running as spawned background worker
            }
            "--help" | "-h" => {
                print_help();
                return Ok(true);
            }
            _ => {}
        }
    }
    Ok(false)
}

/// Spawns the daemon in a background process detached from the current console.
fn spawn_daemon_process() -> Result<(), AppError> {
    let current_exe = std::env::current_exe()?;
    let _ = std::fs::create_dir_all("data");

    #[cfg(windows)]
    let child = {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        const DETACHED_PROCESS: u32 = 0x00000008;

        std::process::Command::new(current_exe)
            .arg("--worker")
            .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
            .spawn()?
    };

    #[cfg(not(windows))]
    let child = std::process::Command::new(current_exe)
        .arg("--worker")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;

    let pid = child.id();
    let _ = std::fs::write("data/hornero.pid", pid.to_string());

    println!("\n{}", "=".repeat(72));
    println!(" [+] Hornero iniciado en segundo plano exitosamente.");
    println!(" [+] PID del proceso: {}", pid);
    println!(" [+] Panel Web: http://localhost:8080");
    println!(" [+] La terminal ha sido liberada para su uso normal.");
    println!(" [+] Para detener el demonio ejecute: hornero stop");
    println!("{}\n", "=".repeat(72));

    Ok(())
}

/// Stops the background daemon process using the stored PID.
fn stop_daemon_process() -> Result<(), AppError> {
    let pid_file = "data/hornero.pid";
    if !std::path::Path::new(pid_file).exists() {
        println!("[-] No se encontró un demonio activo en ejecución (no existe data/hornero.pid).");
        return Ok(());
    }

    let pid_str = std::fs::read_to_string(pid_file).unwrap_or_default();
    let pid: u32 = pid_str.trim().parse().unwrap_or(0);

    if pid > 0 {
        #[cfg(windows)]
        {
            let _ = std::process::Command::new("taskkill")
                .args(["/F", "/PID", &pid.to_string(), "/T"])
                .output();
        }
        #[cfg(not(windows))]
        {
            let _ = std::process::Command::new("kill")
                .args(["-9", &pid.to_string()])
                .output();
        }
        println!("[+] Hornero (PID: {}) detenido correctamente.", pid);
    }

    let _ = std::fs::remove_file(pid_file);
    Ok(())
}

/// Checks if a process with the specified PID is currently running.
fn is_process_running(pid: u32) -> bool {
    #[cfg(windows)]
    {
        if let Ok(out) = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {}", pid), "/NH"])
            .output()
        {
            let stdout = String::from_utf8_lossy(&out.stdout);
            stdout.contains(&pid.to_string())
        } else {
            false
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(status) = std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
        {
            status.success()
        } else {
            false
        }
    }
}

/// Checks the status of the background daemon process.
fn check_daemon_status() {
    let pid_file = "data/hornero.pid";
    if let Ok(pid_str) = std::fs::read_to_string(pid_file) {
        let pid: u32 = pid_str.trim().parse().unwrap_or(0);
        if pid > 0 && is_process_running(pid) {
            println!("[+] Hornero en ejecución con PID: {}", pid);
            return;
        } else {
            // Process terminated unexpectedly; clean up stale PID file
            let _ = std::fs::remove_file(pid_file);
        }
    }
    println!("[-] Hornero no está ejecutándose en segundo plano.");
}

/// Resets or creates the admin user with a specified or generated password directly in SQLite.
async fn reset_admin_password(new_pass: &str) -> Result<(), AppError> {
    let db_path =
        std::env::var("DATABASE_URL").unwrap_or_else(|_| "sqlite:data/hornero.db".to_string());
    let db_pool = init_db(&db_path).await?;
    let password_hash = auth::hash_password(new_pass.to_string()).await?;
    let now = chrono::Utc::now().to_rfc3339();

    let rows =
        sqlx::query("UPDATE users SET password_hash = ?, updated_at = ? WHERE username = 'admin'")
            .bind(&password_hash)
            .bind(&now)
            .execute(&db_pool)
            .await?;

    if rows.rows_affected() == 0 {
        sqlx::query("INSERT INTO users (username, password_hash, role, created_at, updated_at) VALUES ('admin', ?, 'admin', ?, ?)")
            .bind(&password_hash)
            .bind(&now)
            .bind(&now)
            .execute(&db_pool)
            .await?;
    }

    let _ = tokio::fs::create_dir_all("data").await;
    let creds_file = format!(
        "Hornero Initial Administrator Credentials\nUsername: admin\nPassword: {}\nUpdated: {}\n",
        new_pass, now
    );
    let _ = tokio::fs::write("data/initial_credentials.txt", creds_file).await;

    println!("\n{}", "=".repeat(72));
    println!(" [+] Contraseña de administrador actualizada con éxito.");
    println!(" [+] Usuario:     admin");
    println!(" [+] Contraseña:  {}", new_pass);
    println!(" [+] Puedes iniciar sesión inmediatamente en http://localhost:8080");
    println!("{}\n", "=".repeat(72));

    Ok(())
}

/// Displays CLI usage help.
fn print_help() {
    println!("Hornero CLI");
    println!("Uso:");
    println!("  hornero                         Ejecuta en primer plano (foreground)");
    println!("  hornero --daemon                Ejecuta como demonio en segundo plano (libera la consola)");
    println!("  hornero stop                    Detiene el proceso en segundo plano");
    println!("  hornero status                  Consulta el estado del demonio");
    println!("  hornero reset-password          Regenera la contraseña del usuario admin");
    println!("  hornero reset-password <pw>     Establece una contraseña específica para admin");
}

/// Asynchronously listens for termination signals to enable clean shutdown.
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
