//! Router-level tests for `DELETE /api/servers/{uuid}`: the row is only removed once Docker no longer holds the
//! container.

use axum::http::{Method, StatusCode};
use std::sync::Arc;

use super::test_support::{insert_user, send, test_state};
use crate::auth::generate_jwt;
use crate::server::AppState;

async fn admin_bearer(state: &Arc<AppState>) -> String {
    let id = insert_user(&state.db, "admin", "admin").await;
    let token = generate_jwt(id, &state.jwt_keys).unwrap();
    format!("Bearer {token}")
}

/// Inserts a server with one published port directly with SQL, so the tests do not rely on the persistence code.
async fn insert_server(state: &Arc<AppState>, uuid: &str, container_id: Option<&str>) {
    let now = chrono::Utc::now().to_rfc3339();
    let id = sqlx::query(
        "INSERT INTO servers (uuid, name, template_id, container_id, status, port, memory_mb, cpu_shares, \
         environment, created_at, updated_at) VALUES (?, 'existing', 'valheim', ?, 'created', 2456, 4096, 1024, '{}', ?, ?)",
    )
    .bind(uuid)
    .bind(container_id)
    .bind(&now)
    .bind(&now)
    .execute(&state.db)
    .await
    .unwrap()
    .last_insert_rowid();
    sqlx::query(
        "INSERT INTO server_ports (server_id, host_port, container_port, protocol) VALUES (?, 2456, 2456, 'udp')",
    )
    .bind(id)
    .execute(&state.db)
    .await
    .unwrap();
}

async fn count(state: &Arc<AppState>, table: &str) -> i64 {
    sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {table}"))
        .fetch_one(&state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn deleting_a_server_without_container_removes_the_row() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;
    insert_server(&state, "no-container", None).await;

    let (status, _) = send(
        &state,
        Method::DELETE,
        "/api/servers/no-container",
        Some(&bearer),
        None,
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(count(&state, "servers").await, 0);
    assert_eq!(count(&state, "server_ports").await, 0);
}

// Regression: a failed container removal used to be ignored and the row (with its port reservation) deleted,
// leaving a container that still held the host ports.
#[tokio::test]
async fn deleting_keeps_the_row_when_docker_cannot_remove_the_container() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;
    insert_server(&state, "with-container", Some("c-1")).await;

    let (status, _) = send(
        &state,
        Method::DELETE,
        "/api/servers/with-container",
        Some(&bearer),
        None,
    )
    .await;

    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(count(&state, "servers").await, 1);
    assert_eq!(count(&state, "server_ports").await, 1);
}
