//! Router-level tests: secret environment values never appear in API responses.

use axum::http::{Method, StatusCode};
use serde_json::Value;
use std::sync::Arc;

use super::test_support::{insert_server_row, insert_user, send, test_state};
use crate::auth::generate_jwt;
use crate::server::AppState;

const STORED_ENV: &str =
    r#"{"SERVER_NAME":"x","SERVER_PASS":"hunter22","PUID":"1000","LEGACY":"hunter22"}"#;

async fn admin_bearer(state: &Arc<AppState>) -> String {
    let id = insert_user(&state.db, "admin", "admin").await;
    format!("Bearer {}", generate_jwt(id, &state.jwt_keys).unwrap())
}

async fn store_environment(state: &Arc<AppState>, uuid: &str, template_id: &str) {
    sqlx::query("UPDATE servers SET environment = ?, template_id = ? WHERE uuid = ?")
        .bind(STORED_ENV)
        .bind(template_id)
        .bind(uuid)
        .execute(&state.db)
        .await
        .unwrap();
}

#[tokio::test]
async fn get_one_masks_the_secret_value() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;
    insert_server_row(&state.db, "s-1", Some("c-1"), "created").await;
    store_environment(&state, "s-1", "valheim").await;

    let (status, body) = send(&state, Method::GET, "/api/servers/s-1", Some(&bearer), None).await;
    assert_eq!(status, StatusCode::OK);
    let body = body.unwrap_or(Value::Null);
    assert_eq!(body["environment"]["SERVER_PASS"], Value::Null);
    assert_eq!(body["environment"]["SERVER_NAME"], "x");
    assert_eq!(body["environment"]["PUID"], "1000");
    assert!(!body.to_string().contains("hunter22"));
}

#[tokio::test]
async fn list_masks_the_secret_value() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;
    insert_server_row(&state.db, "s-1", Some("c-1"), "created").await;
    store_environment(&state, "s-1", "valheim").await;

    let (status, body) = send(&state, Method::GET, "/api/servers", Some(&bearer), None).await;
    assert_eq!(status, StatusCode::OK);
    let body = body.unwrap_or(Value::Null);
    assert_eq!(body[0]["environment"]["SERVER_PASS"], Value::Null);
    assert!(!body.to_string().contains("hunter22"));
}

#[tokio::test]
async fn server_whose_template_is_not_loaded_has_every_value_masked() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;
    insert_server_row(&state.db, "s-1", Some("c-1"), "created").await;
    store_environment(&state, "s-1", "removed-template").await;

    let (status, body) = send(&state, Method::GET, "/api/servers/s-1", Some(&bearer), None).await;
    assert_eq!(status, StatusCode::OK);
    let body = body.unwrap_or(Value::Null);
    let environment = body["environment"].as_object().unwrap();
    assert_eq!(environment.len(), 4);
    assert!(environment.values().all(Value::is_null));
}
