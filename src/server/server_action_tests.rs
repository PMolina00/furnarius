//! Router-level tests for the server list, detail and power-action endpoints when Docker cannot be reached or the
//! server has no container.

use axum::http::{Method, StatusCode};
use serde_json::Value;
use std::sync::Arc;

use super::test_support::{insert_server_row, insert_user, send, test_state};
use crate::auth::generate_jwt;
use crate::server::AppState;

const POWER_ACTIONS: [&str; 3] = ["start", "stop", "restart"];

async fn admin_bearer(state: &Arc<AppState>) -> String {
    let id = insert_user(&state.db, "admin", "admin").await;
    format!("Bearer {}", generate_jwt(id, &state.jwt_keys).unwrap())
}

async fn stored(state: &Arc<AppState>, uuid: &str) -> (String, String) {
    sqlx::query_as("SELECT status, updated_at FROM servers WHERE uuid = ?")
        .bind(uuid)
        .fetch_one(&state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn list_and_get_without_docker_report_no_live_state() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;
    insert_server_row(&state.db, "first", Some("c-1"), "running").await;
    insert_server_row(&state.db, "second", Some("c-2"), "created").await;

    let (status, body) = send(&state, Method::GET, "/api/servers", Some(&bearer), None).await;
    assert_eq!(status, StatusCode::OK);
    let servers = body.unwrap_or(Value::Null);
    let servers = servers.as_array().cloned().unwrap_or_default();
    assert_eq!(servers.len(), 2);
    for server in &servers {
        assert_eq!(server["docker_status"], Value::Null, "{server}");
        assert_eq!(server["running"], Value::Bool(false), "{server}");
    }

    for uuid in ["first", "second"] {
        let uri = format!("/api/servers/{uuid}");
        let (status, body) = send(&state, Method::GET, &uri, Some(&bearer), None).await;
        assert_eq!(status, StatusCode::OK);
        let server = body.unwrap_or(Value::Null);
        assert_eq!(server["docker_status"], Value::Null, "{server}");
        assert_eq!(server["running"], Value::Bool(false), "{server}");
    }
}

#[tokio::test]
async fn power_actions_on_a_server_without_a_container_are_rejected_and_change_nothing() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;
    insert_server_row(&state.db, "bare", None, "stopped").await;
    let before = stored(&state, "bare").await;

    for action in POWER_ACTIONS {
        let uri = format!("/api/servers/bare/{action}");
        let (status, _) = send(&state, Method::POST, &uri, Some(&bearer), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{action}");
        assert_eq!(stored(&state, "bare").await, before, "{action}");
    }
}

#[tokio::test]
async fn power_actions_fail_with_bad_gateway_and_keep_the_stored_status_when_docker_is_down() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;
    insert_server_row(&state.db, "game", Some("c-1"), "stopped").await;
    let before = stored(&state, "game").await;

    for action in POWER_ACTIONS {
        let uri = format!("/api/servers/game/{action}");
        let (status, _) = send(&state, Method::POST, &uri, Some(&bearer), None).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY, "{action}");
        assert_eq!(stored(&state, "game").await, before, "{action}");
    }
}

#[tokio::test]
async fn getting_an_unknown_server_names_it_in_the_404() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;

    let (status, body) = send(
        &state,
        Method::GET,
        "/api/servers/nope",
        Some(&bearer),
        None,
    )
    .await;

    assert_eq!(status, StatusCode::NOT_FOUND);
    let error = body.map(|body| body["error"].clone());
    assert_eq!(error, Some(Value::from("Server 'nope' not found")));
}
