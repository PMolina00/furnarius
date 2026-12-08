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
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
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

async fn delete(
    state: &Arc<AppState>,
    uri: &str,
    bearer: Option<&str>,
) -> (StatusCode, Option<serde_json::Value>) {
    send(state, Method::DELETE, uri, bearer, None).await
}

#[tokio::test]
async fn an_invalid_delete_data_value_is_a_json_400_and_keeps_the_row() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;
    insert_server(&state, "s-1", None).await;

    let (status, body) = delete(&state, "/api/servers/s-1?delete_data=maybe", Some(&bearer)).await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    let message = body.unwrap()["error"].as_str().unwrap().to_string();
    assert_eq!(message, "delete_data must be true or false");
    assert_eq!(count(&state, "servers").await, 1);
}

#[tokio::test]
async fn an_unknown_query_field_is_a_400_and_keeps_the_row() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;
    insert_server(&state, "s-1", None).await;

    let (status, _) = delete(
        &state,
        "/api/servers/s-1?delete_data=true&purge=1",
        Some(&bearer),
    )
    .await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(count(&state, "servers").await, 1);
}

#[tokio::test]
async fn an_editor_deleting_with_data_is_forbidden_before_the_query_is_parsed() {
    let (state, _dir) = test_state().await;
    let editor_id = insert_user(&state.db, "editor", "editor").await;
    let editor = format!(
        "Bearer {}",
        generate_jwt(editor_id, &state.jwt_keys).unwrap()
    );
    insert_server(&state, "s-1", None).await;

    let (status, _) = delete(&state, "/api/servers/s-1?delete_data=true", Some(&editor)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = delete(&state, "/api/servers/s-1?delete_data=maybe", Some(&editor)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(count(&state, "servers").await, 1);
}

#[tokio::test]
async fn deleting_with_data_requires_authentication() {
    let (state, _dir) = test_state().await;
    insert_server(&state, "s-1", None).await;

    let (status, _) = delete(&state, "/api/servers/s-1?delete_data=true", None).await;

    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(count(&state, "servers").await, 1);
}

#[tokio::test]
async fn deleting_an_unknown_server_with_data_is_a_404() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;

    let (status, _) = delete(
        &state,
        "/api/servers/missing?delete_data=true",
        Some(&bearer),
    )
    .await;

    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn deleting_with_data_a_server_without_container_reports_no_data_deleted() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;
    insert_server(&state, "no-container", None).await;

    let (status, body) = delete(
        &state,
        "/api/servers/no-container?delete_data=true",
        Some(&bearer),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    let body = body.unwrap();
    assert_eq!(body["data_deleted"], false);
    assert_eq!(body["deleted"], "no-container");
    assert_eq!(count(&state, "servers").await, 0);
}

#[tokio::test]
async fn deleting_without_the_query_reports_no_data_deleted() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;
    insert_server(&state, "no-container", None).await;

    let (status, body) = delete(&state, "/api/servers/no-container", Some(&bearer)).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.unwrap()["data_deleted"], false);
}

#[tokio::test]
async fn deleting_with_data_keeps_the_row_when_docker_is_unreachable() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;
    insert_server(&state, "with-container", Some("c-1")).await;

    let (status, _) = delete(
        &state,
        "/api/servers/with-container?delete_data=true",
        Some(&bearer),
    )
    .await;

    assert!(!status.is_success(), "{status}");
    assert_eq!(count(&state, "servers").await, 1);
}
