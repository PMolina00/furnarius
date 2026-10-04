//! Router-level tests for PATCH /api/servers/{uuid} (live resource changes) when Docker cannot be reached.

use axum::http::{Method, StatusCode};
use serde_json::json;
use std::sync::Arc;

use super::test_support::{insert_server_row, insert_user, send, test_state};
use crate::auth::generate_jwt;
use crate::server::AppState;

async fn bearer_for(state: &Arc<AppState>, username: &str, role: &str) -> String {
    let id = insert_user(&state.db, username, role).await;
    format!("Bearer {}", generate_jwt(id, &state.jwt_keys).unwrap())
}

async fn stored(state: &Arc<AppState>, uuid: &str) -> (i64, i64, String) {
    sqlx::query_as("SELECT memory_mb, cpu_shares, updated_at FROM servers WHERE uuid = ?")
        .bind(uuid)
        .fetch_one(&state.db)
        .await
        .unwrap()
}

async fn patch(
    state: &Arc<AppState>,
    uuid: &str,
    bearer: Option<&str>,
    body: serde_json::Value,
) -> StatusCode {
    let uri = format!("/api/servers/{uuid}");
    send(state, Method::PATCH, &uri, bearer, Some(body)).await.0
}

#[tokio::test]
async fn patching_without_a_token_is_unauthorized() {
    let (state, _dir) = test_state().await;
    insert_server_row(&state.db, "game", Some("c-1"), "stopped").await;

    let status = patch(&state, "game", None, json!({"cpu_shares": 512})).await;

    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn patching_an_unknown_server_is_not_found() {
    let (state, _dir) = test_state().await;
    let bearer = bearer_for(&state, "editor", "editor").await;

    let status = patch(&state, "nope", Some(&bearer), json!({"cpu_shares": 512})).await;

    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn patching_without_fields_is_rejected_and_changes_nothing() {
    let (state, _dir) = test_state().await;
    let bearer = bearer_for(&state, "admin", "admin").await;
    insert_server_row(&state.db, "game", Some("c-1"), "stopped").await;
    let before = stored(&state, "game").await;

    let status = patch(&state, "game", Some(&bearer), json!({})).await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(stored(&state, "game").await, before);
}

#[tokio::test]
async fn patching_cpu_shares_out_of_range_is_rejected_and_changes_nothing() {
    let (state, _dir) = test_state().await;
    let bearer = bearer_for(&state, "admin", "admin").await;
    insert_server_row(&state.db, "game", Some("c-1"), "stopped").await;
    let before = stored(&state, "game").await;

    let status = patch(&state, "game", Some(&bearer), json!({"cpu_shares": 1})).await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(stored(&state, "game").await, before);
}

#[tokio::test]
async fn patching_with_an_unknown_field_is_unprocessable() {
    let (state, _dir) = test_state().await;
    let bearer = bearer_for(&state, "admin", "admin").await;
    insert_server_row(&state.db, "game", Some("c-1"), "stopped").await;

    let body = json!({"cpu_shares": 512, "port": 1});
    let status = patch(&state, "game", Some(&bearer), body).await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn patching_a_server_without_a_container_is_rejected() {
    let (state, _dir) = test_state().await;
    let bearer = bearer_for(&state, "admin", "admin").await;
    insert_server_row(&state.db, "bare", None, "stopped").await;

    let status = patch(&state, "bare", Some(&bearer), json!({"cpu_shares": 512})).await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn patching_a_server_whose_template_is_not_loaded_is_a_conflict() {
    let (state, _dir) = test_state().await;
    let bearer = bearer_for(&state, "admin", "admin").await;
    insert_server_row(&state.db, "game", Some("c-1"), "stopped").await;
    sqlx::query("UPDATE servers SET template_id = 'not-a-template' WHERE uuid = 'game'")
        .execute(&state.db)
        .await
        .unwrap();
    let before = stored(&state, "game").await;

    let status = patch(&state, "game", Some(&bearer), json!({"cpu_shares": 512})).await;

    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(stored(&state, "game").await, before);
}

#[tokio::test]
async fn docker_failure_gives_bad_gateway_and_keeps_the_stored_resources() {
    let (state, _dir) = test_state().await;
    let bearer = bearer_for(&state, "admin", "admin").await;
    insert_server_row(&state.db, "game", Some("c-1"), "stopped").await;
    let before = stored(&state, "game").await;

    let status = patch(&state, "game", Some(&bearer), json!({"cpu_shares": 512})).await;

    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(stored(&state, "game").await, before);
}
