//! First-boot administrator account and the `reset-password` command.
//!
//! Passwords never go to stdout or the logs: a generated password is only written to a credentials file that
//! only the owner can read, and a provided one is not stored anywhere but as a hash.

use chrono::Utc;
use std::path::Path;
use tracing::{info, warn};

use crate::auth::password::{
    generate_password, validate_new_password, MAX_PASSWORD_CHARS, MIN_PASSWORD_CHARS,
};
use crate::auth::private_file::write_private_file;
use crate::auth::{hash_password, Role};
use crate::db::DbPool;
use crate::error::AppError;

/// Where generated administrator passwords are stored for headless installs (relative to the working directory,
/// like the rest of `data/`).
pub const INITIAL_CREDENTIALS_FILE: &str = "data/initial_credentials.txt";

const ADMIN_USERNAME: &str = "admin";

/// Where the administrator password came from; decides whether it is stored and what the banner says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordSource {
    Generated,
    Provided,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AdminEvent {
    FirstBoot,
    Reset,
}

/// Checks `ADMIN_PASSWORD` against the password policy. A weak value is a configuration error, so the daemon
/// refuses to start; the hint matters because the variable is ignored once the account exists but is still checked.
pub fn validate_admin_password_setting(password: &str) -> Result<(), AppError> {
    validate_new_password(password).map_err(|_| {
        AppError::Config(format!(
            "ADMIN_PASSWORD must be between {MIN_PASSWORD_CHARS} and {MAX_PASSWORD_CHARS} characters long (unset it once the admin account exists)"
        ))
    })
}

/// Creates the `admin` account on first boot. `admin_password` is `ADMIN_PASSWORD` (validated against the
/// policy; a weak value stops the start-up instead of creating a weak administrator). A generated password is
/// written only to `credentials_path` (0600), never to stdout or logs. `panel_port` only feeds the banner.
pub async fn ensure_admin_user(
    pool: &DbPool,
    admin_password: Option<String>,
    credentials_path: &Path,
    panel_port: u16,
) -> Result<(), AppError> {
    let user_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(pool)
        .await?;
    if user_count > 0 {
        return Ok(());
    }

    let (password, source) = match admin_password {
        Some(provided) => {
            // Start-up validates it too; checked again so this function never creates a weak administrator.
            validate_admin_password_setting(&provided)?;
            (provided, PasswordSource::Provided)
        }
        None => (generate_password()?, PasswordSource::Generated),
    };

    let now = Utc::now().to_rfc3339();
    // Stored before the account exists: if the file cannot be written, start-up fails instead of leaving an
    // administrator whose password nobody knows.
    if source == PasswordSource::Generated {
        store_credentials(
            credentials_path,
            credentials_file_contents(ADMIN_USERNAME, &password, &now),
        )
        .await?;
    }

    let password_hash = hash_password(password).await?;
    sqlx::query(
        "INSERT INTO users (username, password_hash, role, created_at, updated_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(ADMIN_USERNAME)
    .bind(&password_hash)
    .bind(Role::Admin.as_str())
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;

    println!(
        "{}",
        admin_banner(AdminEvent::FirstBoot, source, credentials_path, panel_port)
    );
    info!(
        username = ADMIN_USERNAME,
        "Initial administrator account created"
    );
    Ok(())
}

/// Sets a new administrator password and makes sure the `admin` account has the admin role again
/// (creating it if missing). `new_password: None` generates one and stores it in `credentials_path`.
pub async fn reset_admin_password(
    pool: &DbPool,
    new_password: Option<String>,
    credentials_path: &Path,
) -> Result<PasswordSource, AppError> {
    let now = Utc::now().to_rfc3339();
    let (password, source) = match new_password {
        Some(provided) => {
            validate_new_password(&provided)?;
            (provided, PasswordSource::Provided)
        }
        None => {
            let generated = generate_password()?;
            store_credentials(
                credentials_path,
                credentials_file_contents(ADMIN_USERNAME, &generated, &now),
            )
            .await?;
            (generated, PasswordSource::Generated)
        }
    };

    let password_hash = hash_password(password).await?;
    // The role is rewritten too: resetting must restore administrator access even if the row was demoted.
    let updated = sqlx::query(
        "UPDATE users SET password_hash = ?, role = ?, updated_at = ? WHERE username = ?",
    )
    .bind(&password_hash)
    .bind(Role::Admin.as_str())
    .bind(&now)
    .bind(ADMIN_USERNAME)
    .execute(pool)
    .await?;

    if updated.rows_affected() == 0 {
        sqlx::query(
            "INSERT INTO users (username, password_hash, role, created_at, updated_at) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(ADMIN_USERNAME)
        .bind(&password_hash)
        .bind(Role::Admin.as_str())
        .bind(&now)
        .bind(&now)
        .execute(pool)
        .await?;
    }

    Ok(source)
}

/// Console banner shown after `reset-password`. Never contains the password.
pub fn reset_banner(source: PasswordSource, credentials_path: &Path, panel_port: u16) -> String {
    admin_banner(AdminEvent::Reset, source, credentials_path, panel_port)
}

/// Logs a reminder at every start while the credentials file still exists.
///
/// Blocking (a file-system check): async callers run it inside `tokio::task::spawn_blocking`.
pub fn warn_if_initial_credentials_left(credentials_path: &Path) {
    if credentials_path.exists() {
        warn!(
            path = %credentials_path.display(),
            "The initial credentials file contains the administrator password; delete it once you have logged in and changed the password"
        );
    }
}

/// Console banner for first boot / reset. Never contains the password.
fn admin_banner(
    event: AdminEvent,
    source: PasswordSource,
    credentials_path: &Path,
    panel_port: u16,
) -> String {
    let path = credentials_path.display();
    let panel_url = format!("http://localhost:{panel_port}");
    let (marker, lines) = match (event, source) {
        (AdminEvent::FirstBoot, PasswordSource::Generated) => (
            "!",
            vec![
                "PRIMER INICIO DETECTADO - CONFIGURACIÓN INICIAL DE ADMINISTRADOR".to_string(),
                format!("Se creó la cuenta `admin`. La contraseña generada está en {path}"),
                format!(
                    "{}. Inicia sesión, cámbiala y borra ese archivo.",
                    credentials_access_note()
                ),
                format!("Ingrese a {panel_url} e inicie sesión."),
            ],
        ),
        (AdminEvent::FirstBoot, PasswordSource::Provided) => (
            "!",
            vec![
                "PRIMER INICIO DETECTADO - CONFIGURACIÓN INICIAL DE ADMINISTRADOR".to_string(),
                "Se creó la cuenta `admin` con la contraseña de ADMIN_PASSWORD.".to_string(),
                format!("Ingrese a {panel_url} e inicie sesión."),
            ],
        ),
        (AdminEvent::Reset, PasswordSource::Generated) => (
            "+",
            vec![
                format!("Contraseña de `admin` restablecida. La nueva contraseña está en {path};"),
                "bórralo después de iniciar sesión.".to_string(),
                format!("Puedes iniciar sesión inmediatamente en {panel_url}"),
            ],
        ),
        (AdminEvent::Reset, PasswordSource::Provided) => (
            "+",
            vec![
                "Contraseña de `admin` restablecida con la contraseña indicada.".to_string(),
                format!("Puedes iniciar sesión inmediatamente en {panel_url}"),
            ],
        ),
    };

    let rule = "=".repeat(76);
    let body: String = lines
        .iter()
        .map(|line| format!(" [{marker}] {line}\n"))
        .collect();
    format!("\n{rule}\n{body}{rule}\n")
}

/// Who can read the credentials file: Unix files are created 0600, while Windows only inherits the permissions
/// of the folder, so promising "owner only" there would be false.
fn credentials_access_note() -> &'static str {
    if cfg!(unix) {
        "(solo legible por tu usuario)"
    } else {
        "(en Windows hereda los permisos de la carpeta data/)"
    }
}

/// Contents of the credentials file, including the instruction to delete it.
fn credentials_file_contents(username: &str, password: &str, generated_at: &str) -> String {
    format!(
        "Furnarius administrator credentials\n\
         Username: {username}\n\
         Password: {password}\n\
         Generated: {generated_at}\n\
         \n\
         Log in, change this password from the account menu and then DELETE this file.\n"
    )
}

async fn store_credentials(path: &Path, contents: String) -> Result<(), AppError> {
    let target = path.to_path_buf();
    tokio::task::spawn_blocking(move || write_private_file(&target, contents.as_bytes()))
        .await
        .map_err(|e| AppError::Internal(format!("Spawn blocking error: {e}")))?
        .map_err(|err| {
            AppError::Config(format!(
                "Cannot write administrator credentials to '{}': {err}",
                path.display()
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::verify_password;
    use crate::db::init_db;
    use crate::server::test_support::{insert_user_with_password_hash, run_test_in_child, TestDir};

    /// Set only in the child process started by `first_boot_never_prints_the_password_to_stdout`.
    const STDOUT_PROBE_ENV: &str = "FURNARIUS_TEST_STDOUT_PROBE_DIR";
    const PROVIDED_PASSWORD: &str = "provided-password-1";
    const PANEL_PORT: u16 = 9123;

    struct Fixture {
        db: DbPool,
        dir: TestDir,
    }

    impl Fixture {
        async fn new() -> Self {
            Self {
                db: init_db("sqlite::memory:").await.unwrap(),
                dir: TestDir::new(),
            }
        }

        fn credentials_path(&self) -> std::path::PathBuf {
            self.dir.path().join("data").join("initial_credentials.txt")
        }

        async fn users(&self) -> Vec<(String, String, String)> {
            sqlx::query_as("SELECT username, role, password_hash FROM users ORDER BY id")
                .fetch_all(&self.db)
                .await
                .unwrap()
        }
    }

    fn password_in_file(path: &Path) -> String {
        let contents = std::fs::read_to_string(path).unwrap();
        contents
            .lines()
            .find_map(|line| line.strip_prefix("Password: "))
            .unwrap_or_else(|| panic!("no password line in {contents:?}"))
            .to_string()
    }

    fn assert_hex_password(password: &str) {
        assert_eq!(password.len(), 32, "{password}");
        assert!(
            password
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)),
            "{password}"
        );
    }

    #[cfg(unix)]
    fn assert_owner_only(path: &Path) {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "{}", path.display());
    }

    #[tokio::test]
    async fn first_boot_stores_generated_password_only_in_private_file() {
        let f = Fixture::new().await;
        let path = f.credentials_path();

        ensure_admin_user(&f.db, None, &path, PANEL_PORT)
            .await
            .unwrap();

        let users = f.users().await;
        assert_eq!(users.len(), 1);
        let (username, role, hash) = &users[0];
        assert_eq!(username, "admin");
        assert_eq!(role, Role::Admin.as_str());

        let contents = std::fs::read_to_string(&path).unwrap();
        assert!(contents.contains("Username: admin"), "{contents}");
        assert!(contents.contains("DELETE"), "{contents}");
        let password = password_in_file(&path);
        assert_hex_password(&password);
        #[cfg(unix)]
        assert_owner_only(&path);

        assert!(verify_password(password.clone(), hash.clone())
            .await
            .unwrap());

        let banner = admin_banner(
            AdminEvent::FirstBoot,
            PasswordSource::Generated,
            &path,
            PANEL_PORT,
        );
        assert!(banner.contains(&path.display().to_string()), "{banner}");
        assert!(!banner.contains(&password), "banner leaks the password");
    }

    #[tokio::test]
    async fn first_boot_with_provided_password_writes_no_file() {
        let f = Fixture::new().await;
        let path = f.credentials_path();

        ensure_admin_user(&f.db, Some(PROVIDED_PASSWORD.into()), &path, PANEL_PORT)
            .await
            .unwrap();

        let users = f.users().await;
        assert_eq!(users.len(), 1);
        let (username, role, hash) = &users[0];
        assert_eq!((username.as_str(), role.as_str()), ("admin", "admin"));
        assert!(verify_password(PROVIDED_PASSWORD.into(), hash.clone())
            .await
            .unwrap());
        assert!(
            !path.exists(),
            "a provided password must not be written to disk"
        );

        let banner = admin_banner(
            AdminEvent::FirstBoot,
            PasswordSource::Provided,
            &path,
            PANEL_PORT,
        );
        assert!(banner.contains("ADMIN_PASSWORD"), "{banner}");
        assert!(
            !banner.contains(PROVIDED_PASSWORD),
            "banner leaks the password"
        );
    }

    #[tokio::test]
    async fn first_boot_is_a_no_op_when_users_exist() {
        let f = Fixture::new().await;
        let path = f.credentials_path();
        insert_user_with_password_hash(&f.db, "someone", "editor", "hash").await;

        ensure_admin_user(&f.db, None, &path, PANEL_PORT)
            .await
            .unwrap();
        ensure_admin_user(&f.db, Some(PROVIDED_PASSWORD.into()), &path, PANEL_PORT)
            .await
            .unwrap();

        assert_eq!(f.users().await.len(), 1);
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn weak_admin_password_stops_start_up_without_creating_anything() {
        let f = Fixture::new().await;
        let path = f.credentials_path();

        for weak in ["short".to_string(), "x".repeat(129)] {
            match ensure_admin_user(&f.db, Some(weak.clone()), &path, PANEL_PORT).await {
                Err(AppError::Config(message)) => {
                    assert!(message.contains("ADMIN_PASSWORD"), "{message}");
                    assert!(!message.contains(&weak), "message echoes the password");
                }
                other => panic!("expected Config error, got {other:?}"),
            }
        }

        assert!(f.users().await.is_empty());
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn reset_restores_the_admin_role_of_a_demoted_account() {
        let f = Fixture::new().await;
        let path = f.credentials_path();
        let old_hash = hash_password("old-admin-password".into()).await.unwrap();
        insert_user_with_password_hash(&f.db, "admin", "admin", &old_hash).await;
        sqlx::query("UPDATE users SET role = 'editor' WHERE username = 'admin'")
            .execute(&f.db)
            .await
            .unwrap();

        let source = reset_admin_password(&f.db, Some("new-admin-password".into()), &path)
            .await
            .unwrap();

        assert_eq!(source, PasswordSource::Provided);
        let users = f.users().await;
        assert_eq!(users.len(), 1);
        let (username, role, hash) = &users[0];
        assert_eq!(username, "admin");
        assert_eq!(role, Role::Admin.as_str());
        assert!(verify_password("new-admin-password".into(), hash.clone())
            .await
            .unwrap());
        assert!(!verify_password("old-admin-password".into(), hash.clone())
            .await
            .unwrap());
        assert!(
            !path.exists(),
            "a provided password must not be written to disk"
        );

        let banner = reset_banner(PasswordSource::Provided, &path, PANEL_PORT);
        assert!(
            !banner.contains("new-admin-password"),
            "banner leaks the password"
        );
    }

    #[tokio::test]
    async fn reset_creates_a_missing_admin_with_a_generated_password() {
        let f = Fixture::new().await;
        let path = f.credentials_path();
        insert_user_with_password_hash(&f.db, "editor", "editor", "hash").await;

        let source = reset_admin_password(&f.db, None, &path).await.unwrap();

        assert_eq!(source, PasswordSource::Generated);
        let users = f.users().await;
        let admin = users
            .iter()
            .find(|(username, _, _)| username == "admin")
            .unwrap_or_else(|| panic!("admin missing: {users:?}"));
        assert_eq!(admin.1, Role::Admin.as_str());
        let password = password_in_file(&path);
        assert_hex_password(&password);
        #[cfg(unix)]
        assert_owner_only(&path);
        assert!(verify_password(password.clone(), admin.2.clone())
            .await
            .unwrap());
        // The other account is untouched.
        assert!(users
            .iter()
            .any(|(username, role, _)| username == "editor" && role == "editor"));

        let banner = reset_banner(PasswordSource::Generated, &path, PANEL_PORT);
        assert!(banner.contains(&path.display().to_string()), "{banner}");
        assert!(!banner.contains(&password), "banner leaks the password");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn reset_tightens_a_pre_existing_world_readable_credentials_file() {
        use std::os::unix::fs::PermissionsExt;
        let f = Fixture::new().await;
        let path = f.credentials_path();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "stale").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();

        reset_admin_password(&f.db, None, &path).await.unwrap();

        assert_owner_only(&path);
        assert_hex_password(&password_in_file(&path));
    }

    #[tokio::test]
    async fn reset_rejects_a_weak_password_and_keeps_the_old_one() {
        let f = Fixture::new().await;
        let path = f.credentials_path();
        let old_hash = hash_password("old-admin-password".into()).await.unwrap();
        insert_user_with_password_hash(&f.db, "admin", "admin", &old_hash).await;

        let result = reset_admin_password(&f.db, Some("short".into()), &path).await;

        assert!(matches!(result, Err(AppError::BadRequest(_))), "{result:?}");
        let users = f.users().await;
        assert_eq!(users[0].2, old_hash);
        assert!(!path.exists());
    }

    /// Does work only inside the child process started by `first_boot_never_prints_the_password_to_stdout`;
    /// in a normal test run the variable is unset and it returns immediately.
    #[tokio::test]
    async fn stdout_probe_child_runs_first_boot() {
        let Some(dir) = std::env::var_os(STDOUT_PROBE_ENV) else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        let generated_db = init_db("sqlite::memory:").await.unwrap();
        ensure_admin_user(&generated_db, None, &dir.join("generated.txt"), PANEL_PORT)
            .await
            .unwrap();
        let provided_db = init_db("sqlite::memory:").await.unwrap();
        ensure_admin_user(
            &provided_db,
            Some(PROVIDED_PASSWORD.into()),
            &dir.join("provided.txt"),
            PANEL_PORT,
        )
        .await
        .unwrap();
    }

    /// The real first-boot path (not only the banner builder) must not write a password to stdout, where
    /// journald, terminal scrollback or CI logs would keep it. Libtest captures `println!` in-process, so this
    /// re-runs the test binary with capture disabled and inspects what the child printed.
    #[test]
    fn first_boot_never_prints_the_password_to_stdout() {
        let dir = TestDir::new();
        let output = run_test_in_child(
            "auth::bootstrap::tests::stdout_probe_child_runs_first_boot",
            STDOUT_PROBE_ENV,
            dir.path().as_os_str(),
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);

        let generated_path = dir.path().join("generated.txt");
        let generated = password_in_file(&generated_path);
        // Proves the banners were captured, so the absence checks below are meaningful.
        assert!(
            stdout.contains(&generated_path.display().to_string()),
            "banner not captured: {stdout}"
        );
        assert!(
            stdout.contains("ADMIN_PASSWORD"),
            "banner not captured: {stdout}"
        );
        for printed in [&stdout, &stderr] {
            assert!(!printed.contains(&generated), "generated password printed");
            assert!(
                !printed.contains(PROVIDED_PASSWORD),
                "provided password printed"
            );
        }
    }

    #[test]
    fn every_banner_points_at_the_configured_panel_port() {
        let path = Path::new("data/initial_credentials.txt");
        let banners = [
            admin_banner(AdminEvent::FirstBoot, PasswordSource::Generated, path, 9123),
            admin_banner(AdminEvent::FirstBoot, PasswordSource::Provided, path, 9123),
            reset_banner(PasswordSource::Generated, path, 9123),
            reset_banner(PasswordSource::Provided, path, 9123),
        ];
        for banner in banners {
            assert!(banner.contains("http://localhost:9123"), "{banner}");
            assert!(!banner.contains("8080"), "{banner}");
        }
    }

    #[test]
    fn owner_only_wording_follows_the_platform() {
        let banner = admin_banner(
            AdminEvent::FirstBoot,
            PasswordSource::Generated,
            Path::new("data/initial_credentials.txt"),
            PANEL_PORT,
        );
        let owner_only = "(solo legible por tu usuario)";
        let inherited = "(en Windows hereda los permisos de la carpeta data/)";
        assert_eq!(banner.contains(owner_only), cfg!(unix), "{banner}");
        assert_eq!(banner.contains(inherited), !cfg!(unix), "{banner}");
    }
}
