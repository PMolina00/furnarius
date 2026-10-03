//! Router-level tests for port planning on `POST /api/servers`: invalid ports are rejected with a 400 before the
//! daemon talks to Docker, and nothing is stored.

use axum::http::{Method, StatusCode};
use serde_json::{json, Value};
use std::sync::Arc;

use super::test_support::{insert_user, send, test_state};
use crate::auth::generate_jwt;
use crate::server::AppState;

async fn admin_bearer(state: &Arc<AppState>) -> String {
    let id = insert_user(&state.db, "admin", "admin").await;
    let token = generate_jwt(id, &state.jwt_keys).unwrap();
    format!("Bearer {token}")
}

async fn server_count(state: &Arc<AppState>) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM servers")
        .fetch_one(&state.db)
        .await
        .unwrap()
}

/// Posts a create request as admin and asserts a 400 whose error contains `expected`. The test Docker client
/// fails every call with a 502, so a 400 proves the request was rejected before reaching Docker.
async fn assert_create_rejected(state: &Arc<AppState>, bearer: &str, body: Value, expected: &str) {
    let (status, response) = send(
        state,
        Method::POST,
        "/api/servers",
        Some(bearer),
        Some(body.clone()),
    )
    .await;

    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "body {body} -> {response:?}"
    );
    let error = response
        .as_ref()
        .and_then(|json| json["error"].as_str())
        .unwrap_or_default();
    assert!(
        error.contains(expected),
        "error {error:?} does not contain {expected:?}"
    );
}

#[tokio::test]
async fn invalid_ports_are_rejected_before_docker_and_nothing_is_stored() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;

    assert_create_rejected(
        &state,
        &bearer,
        json!({"name": "x", "template_id": "minecraft-paper", "port": 0}),
        "Port must be between 1 and 65535",
    )
    .await;
    assert_create_rejected(
        &state,
        &bearer,
        json!({"name": "x", "template_id": "valheim", "port": 65535}),
        "choose a port between 1 and 65534",
    )
    .await;

    assert_eq!(server_count(&state).await, 0);
}

// Control: a valid port passes planning and reaches the (unreachable) Docker client, so the 400s above are
// caused by the port and not by something else in the request.
#[tokio::test]
async fn valid_port_passes_planning_and_reaches_docker() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;

    let (status, _) = send(
        &state,
        Method::POST,
        "/api/servers",
        Some(&bearer),
        Some(json!({"name": "x", "template_id": "valheim", "port": 65534})),
    )
    .await;

    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(server_count(&state).await, 0);
}
