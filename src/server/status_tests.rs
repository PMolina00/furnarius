//! Router-level tests for the stored exit code in `GET /api/servers` and `GET /api/servers/{uuid}`.

use axum::http::{Method, StatusCode};
use serde_json::Value;

use super::test_support::{insert_server_row, insert_user, send, test_state};
use crate::auth::generate_jwt;

#[tokio::test]
async fn list_and_get_expose_the_stored_exit_code() {
    let (state, _dir) = test_state().await;
    let id = insert_user(&state.db, "admin", "admin").await;
    let bearer = format!("Bearer {}", generate_jwt(id, &state.jwt_keys).unwrap());
    insert_server_row(&state.db, "crashed", Some("c-1"), "stopped").await;
    insert_server_row(&state.db, "fresh", Some("c-2"), "created").await;
    sqlx::query("UPDATE servers SET exit_code = 137 WHERE uuid = 'crashed'")
        .execute(&state.db)
        .await
        .unwrap();

    let (status, body) = send(&state, Method::GET, "/api/servers", Some(&bearer), None).await;
    assert_eq!(status, StatusCode::OK);
    let servers = body.unwrap_or(Value::Null);
    let exit_code_of = |uuid: &str| {
        servers
            .as_array()
            .and_then(|all| all.iter().find(|server| server["uuid"] == uuid))
            .map(|server| server["exit_code"].clone())
    };
    assert_eq!(exit_code_of("crashed"), Some(Value::from(137)));
    assert_eq!(exit_code_of("fresh"), Some(Value::Null));

    for (uuid, expected) in [("crashed", Value::from(137)), ("fresh", Value::Null)] {
        let uri = format!("/api/servers/{uuid}");
        let (status, body) = send(&state, Method::GET, &uri, Some(&bearer), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body.map(|server| server["exit_code"].clone()),
            Some(expected)
        );
    }
}
