//! Command line of the `furnarius` binary: running the daemon (foreground or background), `stop`, `status` and
//! `reset-password`.

use std::io::BufRead;
use std::time::Duration;

use std::path::Path;

use crate::auth::bootstrap::{reset_admin_password, reset_banner, INITIAL_CREDENTIALS_FILE};
use crate::control::{self, ControlRequest};
use crate::db::init_db;
use crate::error::AppError;
use crate::startup::{
    database_url_from_env, exposure_warning, port_from_env, run_daemon, StartupConfig,
};

/// Longest password line `reset-password --stdin` reads. The policy maximum is far lower; this only bounds memory.
const MAX_STDIN_PASSWORD_BYTES: usize = 4096;
/// How long `furnarius --daemon` waits for the background process to answer before giving up.
const DAEMON_START_TIMEOUT: Duration = Duration::from_secs(10);
/// How long `furnarius stop` waits for the daemon to finish shutting down.
const STOP_TIMEOUT: Duration = Duration::from_secs(30);
const POLL_INTERVAL: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Foreground,
    /// The background process started by `--daemon`; behaves like `Foreground`.
    Worker,
    Start,
    Stop,
    Status,
    ResetPassword(PasswordInput),
    Help,
    Version,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordInput {
    Generate,
    Stdin,
}

/// Parses the arguments after the program name. A password on the command line is rejected on purpose: it would
/// end up in the shell history and in the process list.
pub fn parse_command(args: &[String]) -> Result<Command, AppError> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        [] => Ok(Command::Foreground),
        ["--worker"] => Ok(Command::Worker),
        ["--daemon" | "-d" | "start"] => Ok(Command::Start),
        ["stop"] => Ok(Command::Stop),
        ["status"] => Ok(Command::Status),
        ["--help" | "-h"] => Ok(Command::Help),
        ["--version" | "-V"] => Ok(Command::Version),
        ["reset-password"] => Ok(Command::ResetPassword(PasswordInput::Generate)),
        ["reset-password", "--stdin"] => Ok(Command::ResetPassword(PasswordInput::Stdin)),
        ["reset-password", _] => Err(AppError::Usage(
            "A password on the command line is not accepted (it would stay in the shell history); pipe it to `furnarius reset-password --stdin` instead".into(),
        )),
        // The arguments are not echoed: they could be a password typed in the wrong place.
        _ => Err(AppError::Usage("unknown command or arguments".into())),
    }
}

pub async fn run(args: Vec<String>) -> Result<(), AppError> {
    match parse_command(&args)? {
        Command::Foreground | Command::Worker => run_daemon(StartupConfig::from_env()?).await,
        Command::Start => start_in_background().await,
        Command::Stop => stop_daemon().await,
        Command::Status => print_status().await,
        Command::ResetPassword(input) => reset_password(input).await,
        Command::Help => {
            print_help();
            Ok(())
        }
        Command::Version => {
            println!("furnarius {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
    }
}

/// First line of `reader` without its line terminator, for `reset-password --stdin`.
pub fn password_from_reader(reader: impl BufRead) -> Result<String, AppError> {
    // Room for `\r\n` so a password of exactly the maximum length still fits.
    let mut limited = reader.take(MAX_STDIN_PASSWORD_BYTES as u64 + 2);
    let mut line = Vec::new();
    limited
        .read_until(b'\n', &mut line)
        .map_err(|err| AppError::BadRequest(format!("Cannot read the password: {err}")))?;

    let content = line
        .strip_suffix(b"\n")
        .map(|rest| rest.strip_suffix(b"\r").unwrap_or(rest))
        .unwrap_or(&line);
    if content.len() > MAX_STDIN_PASSWORD_BYTES {
        return Err(AppError::BadRequest(
            "The password read from stdin is too long".into(),
        ));
    }
    let password = std::str::from_utf8(content).map_err(|_| {
        AppError::BadRequest("The password read from stdin is not valid UTF-8".into())
    })?;
    if password.is_empty() {
        return Err(AppError::BadRequest(
            "The password read from stdin is empty".into(),
        ));
    }
    Ok(password.to_owned())
}

async fn reset_password(input: PasswordInput) -> Result<(), AppError> {
    // Validated first so a bad PORT fails before stdin is read or the database is touched.
    let panel_port = port_from_env()?;
    let new_password = match input {
        PasswordInput::Generate => None,
        PasswordInput::Stdin => Some(
            tokio::task::spawn_blocking(|| password_from_reader(std::io::stdin().lock()))
                .await
                .map_err(|e| AppError::Internal(format!("Spawn blocking error: {e}")))??,
        ),
    };
    let db_pool = init_db(&database_url_from_env()).await?;
    let credentials_path = Path::new(INITIAL_CREDENTIALS_FILE);
    let source = reset_admin_password(&db_pool, new_password, credentials_path).await?;
    println!("{}", reset_banner(source, credentials_path, panel_port));
    Ok(())
}

/// Starts the daemon as a detached background process and waits until it answers on the control channel.
async fn start_in_background() -> Result<(), AppError> {
    // Same validation as the daemon: a bad configuration fails here, in front of the user, not in a hidden process.
    let config = StartupConfig::from_env()?;
    if let Some(pid) = control::send(ControlRequest::Status).await? {
        return Err(AppError::Config(format!(
            "Furnarius is already running in this directory (PID {pid})"
        )));
    }

    let mut child = spawn_worker()?;
    let deadline = tokio::time::Instant::now() + DAEMON_START_TIMEOUT;
    let pid = loop {
        if let Some(pid) = control::send(ControlRequest::Status).await? {
            break pid;
        }
        if child.try_wait()?.is_some() {
            return Err(AppError::Config(
                "The background process stopped while starting; run `furnarius` in the foreground to see why"
                    .into(),
            ));
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(AppError::Config(format!(
                "Furnarius did not answer within {} seconds; run `furnarius` in the foreground to see why",
                DAEMON_START_TIMEOUT.as_secs()
            )));
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    };

    println!("\n{}", "=".repeat(72));
    println!(" [+] Furnarius started in the background.");
    println!(" [+] Process PID: {pid}");
    println!(" [+] Web panel: http://localhost:{}", config.port);
    println!(" [+] The terminal is free to use again.");
    println!(" [+] To stop the daemon run: furnarius stop");
    println!("{}\n", "=".repeat(72));
    // The worker logs it too, but its output is detached from this terminal.
    if let Some(message) = exposure_warning(config.bind_address) {
        eprintln!("WARNING: {message}");
    }
    Ok(())
}

/// Respawns this executable as `--worker`, detached from the current console.
fn spawn_worker() -> Result<std::process::Child, AppError> {
    let current_exe = std::env::current_exe()?;
    let mut command = std::process::Command::new(current_exe);
    command.arg("--worker");

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        const DETACHED_PROCESS: u32 = 0x00000008;
        command.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    }
    #[cfg(not(windows))]
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());

    Ok(command.spawn()?)
}

/// Asks the daemon to shut down and waits until it no longer answers.
async fn stop_daemon() -> Result<(), AppError> {
    let Some(pid) = control::send(ControlRequest::Stop).await? else {
        control::clear_runtime_files().await?;
        println!("[-] Furnarius is not running in the background.");
        return Ok(());
    };

    println!("[*] Stopping Furnarius (PID: {pid})...");
    let deadline = tokio::time::Instant::now() + STOP_TIMEOUT;
    while control::send(ControlRequest::Status).await?.is_some() {
        if tokio::time::Instant::now() >= deadline {
            return Err(AppError::Config(format!(
                "Furnarius (PID {pid}) did not stop within {} seconds",
                STOP_TIMEOUT.as_secs()
            )));
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
    println!("[+] Furnarius (PID: {pid}) stopped.");
    Ok(())
}

async fn print_status() -> Result<(), AppError> {
    match control::send(ControlRequest::Status).await? {
        Some(pid) => println!("[+] Furnarius is running with PID: {pid}"),
        None => println!("[-] Furnarius is not running in the background."),
    }
    Ok(())
}

fn print_help() {
    println!(
        "Furnarius {} - game server manager daemon",
        env!("CARGO_PKG_VERSION")
    );
    println!();
    println!("Usage:");
    println!("  furnarius                         Run in the foreground");
    println!("  furnarius --daemon                Run as a background daemon (frees the terminal)");
    println!("  furnarius stop                    Stop the daemon gracefully");
    println!("  furnarius status                  Show the daemon status");
    println!("  furnarius reset-password          Generate a new admin password (stored in data/initial_credentials.txt)");
    println!("  furnarius reset-password --stdin  Read the admin password from standard input (12 to 128 characters)");
    println!("  furnarius --version               Print the version");
    println!("  furnarius --help                  Print this help");
    println!();
    println!("Configuration is read from environment variables (BIND_ADDRESS, PORT, DATABASE_URL, TEMPLATES_DIR,");
    println!("JWT_SECRET, ADMIN_PASSWORD, RUST_LOG); see docs/configuration.md.");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Command, AppError> {
        let owned: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        parse_command(&owned)
    }

    fn bad_request_message(result: Result<Command, AppError>) -> String {
        match result {
            Err(AppError::Usage(message)) => message,
            other => panic!("expected a usage error, got {other:?}"),
        }
    }

    #[test]
    fn commands_map_to_their_variants() {
        assert_eq!(parse(&[]).unwrap(), Command::Foreground);
        assert_eq!(parse(&["--worker"]).unwrap(), Command::Worker);
        for start in ["start", "-d", "--daemon"] {
            assert_eq!(parse(&[start]).unwrap(), Command::Start, "{start}");
        }
        assert_eq!(parse(&["stop"]).unwrap(), Command::Stop);
        assert_eq!(parse(&["status"]).unwrap(), Command::Status);
        assert_eq!(parse(&["-h"]).unwrap(), Command::Help);
        assert_eq!(parse(&["--help"]).unwrap(), Command::Help);
        assert_eq!(parse(&["--version"]).unwrap(), Command::Version);
        assert_eq!(parse(&["-V"]).unwrap(), Command::Version);
    }

    #[test]
    fn reset_password_generates_unless_stdin_is_requested() {
        assert_eq!(
            parse(&["reset-password"]).unwrap(),
            Command::ResetPassword(PasswordInput::Generate)
        );
        assert_eq!(
            parse(&["reset-password", "--stdin"]).unwrap(),
            Command::ResetPassword(PasswordInput::Stdin)
        );
    }

    #[test]
    fn a_password_on_the_command_line_is_rejected_without_echoing_it() {
        let message = bad_request_message(parse(&["reset-password", "secret123456"]));
        assert!(message.contains("--stdin"), "{message}");
        assert!(!message.contains("secret123456"), "{message}");
    }

    #[test]
    fn unknown_commands_and_extra_arguments_are_usage_errors() {
        for args in [
            &["frobnicate"][..],
            &["stop", "now"],
            &["status", "-v"],
            &["reset-password", "--stdin", "extra"],
            &["--worker", "x"],
            &["--stdin"],
        ] {
            assert!(matches!(parse(args), Err(AppError::Usage(_))), "{args:?}");
        }
    }

    fn password_error(result: Result<String, AppError>) -> bool {
        matches!(result, Err(AppError::BadRequest(_)))
    }

    #[test]
    fn stdin_password_is_the_first_line_without_its_terminator() {
        assert_eq!(
            password_from_reader("pw-long-enough\r\n".as_bytes()).unwrap(),
            "pw-long-enough"
        );
        assert_eq!(
            password_from_reader("pw-long-enough\nsecond line\n".as_bytes()).unwrap(),
            "pw-long-enough"
        );
        assert_eq!(
            password_from_reader("no-newline-at-end".as_bytes()).unwrap(),
            "no-newline-at-end"
        );
        assert!(password_error(password_from_reader("".as_bytes())));
        assert!(password_error(password_from_reader("\r\n".as_bytes())));

        let at_limit = format!("{}\n", "a".repeat(MAX_STDIN_PASSWORD_BYTES));
        assert_eq!(
            password_from_reader(at_limit.as_bytes()).unwrap().len(),
            MAX_STDIN_PASSWORD_BYTES
        );
        let too_long = format!("{}\n", "a".repeat(MAX_STDIN_PASSWORD_BYTES + 1));
        assert!(password_error(password_from_reader(too_long.as_bytes())));
        let endless = "a".repeat(MAX_STDIN_PASSWORD_BYTES * 4);
        assert!(password_error(password_from_reader(endless.as_bytes())));
    }
}
