//! Shared harness for router-level tests: an `AppState` backed by an isolated in-memory SQLite database and a
//! throwaway templates directory, plus a helper that drives the real `create_router` as a tower `Service`.
//! Docker is replaced by a client that fails every request immediately without any socket, pipe or TCP I/O,
//! so the results are identical whether or not a local engine is running.
use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use std::path::PathBuf;
use std::sync::Arc;
use tower::ServiceExt;

use crate::arch::HostArch;
use crate::auth::rate_limit::LoginLimiter;
use crate::auth::ticket::ConsoleTickets;
use crate::auth::JwtKeys;
use crate::db::{init_db, DbPool};
use crate::docker::DockerManager;
use crate::server::health::HealthCache;
use crate::server::{create_router, AppState};
use crate::templates::TemplateManager;

/// Test-only signing secret (>= 32 bytes). Never used outside `#[cfg(test)]` code.
pub(crate) const TEST_JWT_SECRET: &[u8] = b"furnarius-router-tests-secret-0123456789abcdef";

/// Upper bound for collected response bodies; generous because the SPA fallback returns `index.html`.
const MAX_TEST_BODY_BYTES: usize = 16 * 1024 * 1024;

/// Temporary directory removed when the test that owns it finishes.
pub(crate) struct TestDir(PathBuf);

impl TestDir {
    pub(crate) fn new() -> Self {
        let dir =
            std::env::temp_dir().join(format!("furnarius-router-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub(crate) fn path(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Builds an isolated application state. Each `sqlite::memory:` URL gets its own shared-cache database, so tests
/// never see each other's rows. Keep the returned `TestDir` alive for as long as the state is used.
pub(crate) async fn test_state() -> (Arc<AppState>, TestDir) {
    let dir = TestDir::new();
    let templates_dir = dir.path().join("templates");

    let db = init_db("sqlite::memory:").await.unwrap();
    let templates = TemplateManager::init(templates_dir.to_str().unwrap())
        .await
        .unwrap();
    let docker = DockerManager::unreachable_for_tests().unwrap();

    let state = Arc::new(AppState {
        docker,
        arch: HostArch::current(),
        db,
        templates,
        jwt_keys: JwtKeys::from_secret(TEST_JWT_SECRET).unwrap(),
        console_tickets: ConsoleTickets::default(),
        login_limiter: LoginLimiter::default(),
        health: HealthCache::default(),
    });
    (state, dir)
}

/// Inserts a user with a placeholder password hash (it can never be used to log in) and returns its id.
pub(crate) async fn insert_user(db: &DbPool, username: &str, role: &str) -> i64 {
    insert_user_with_password_hash(db, username, role, "not-a-real-hash").await
}

/// Inserts a user with the given password hash and returns its id.
pub(crate) async fn insert_user_with_password_hash(
    db: &DbPool,
    username: &str,
    role: &str,
    password_hash: &str,
) -> i64 {
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO users (username, password_hash, role, created_at, updated_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(username)
    .bind(password_hash)
    .bind(role)
    .bind(&now)
    .bind(&now)
    .execute(db)
    .await
    .unwrap()
    .last_insert_rowid()
}

/// Runs one test of this test binary in a child process with output capture disabled and `env_key` set, for
/// checks that need a fresh process (process-wide state such as a `OnceCell`) or the real stdout. Asserts that
/// exactly that test ran and passed, and returns the child's output.
pub(crate) fn run_test_in_child(
    test_path: &str,
    env_key: &str,
    env_value: &std::ffi::OsStr,
) -> std::process::Output {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([test_path, "--exact", "--nocapture", "--test-threads=1"])
        .env(env_key, env_value)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("test result: ok. 1 passed"),
        "child test {test_path} did not pass alone:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

/// Inserts a server row with the given container id and status; the primary port is made unique per row.
pub(crate) async fn insert_server_row(
    db: &DbPool,
    uuid: &str,
    container_id: Option<&str>,
    status: &str,
) {
    sqlx::query(
        "INSERT INTO servers (uuid, name, template_id, container_id, status, port, memory_mb, cpu_shares,          created_at, updated_at) VALUES (?, 'Test', 'valheim', ?, ?, 20000 + (SELECT COUNT(*) FROM servers),          2048, 1024, 'created', 'created')",
    )
    .bind(uuid)
    .bind(container_id)
    .bind(status)
    .execute(db)
    .await
    .unwrap();
}

/// Sends one request through a fresh `create_router` and returns the whole response, headers included.
pub(crate) async fn send_raw(state: &Arc<AppState>, method: Method, uri: &str) -> Response<Body> {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .body(Body::empty())
        .unwrap();
    create_router(state.clone()).oneshot(request).await.unwrap()
}

/// Sends one request through a fresh `create_router` and returns the status and the body parsed as JSON
/// (`None` when the body is not JSON, e.g. the SPA's HTML). `authorization` is the full header value.
pub(crate) async fn send(
    state: &Arc<AppState>,
    method: Method,
    uri: &str,
    authorization: Option<&str>,
    body: Option<serde_json::Value>,
) -> (StatusCode, Option<serde_json::Value>) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(value) = authorization {
        builder = builder.header(header::AUTHORIZATION, value);
    }
    let request_body = match body {
        Some(json) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(json.to_string())
        }
        None => Body::empty(),
    };
    let request = builder.body(request_body).unwrap();

    let response = create_router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), MAX_TEST_BODY_BYTES)
        .await
        .unwrap();
    (status, serde_json::from_slice(&bytes).ok())
}
