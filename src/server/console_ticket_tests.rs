//! Router-level tests for the console ticket endpoint: only authenticated users allowed to use the console get a
//! ticket, the ticket is bound to the caller and the requested server, nothing is issued for a server that cannot
//! have a console, and the response is never cached.

use axum::body::Body;
use axum::http::{header, HeaderMap, Method, Request, StatusCode};
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::Arc;
use tower::ServiceExt;

use super::test_support::{insert_user, send, test_state};
use crate::auth::generate_jwt;
use crate::db::DbPool;
use crate::server::{create_router, AppState};

const SERVER_UUID: &str = "33333333-3333-3333-3333-333333333333";

fn ticket_uri(uuid: &str) -> String {
    format!("/api/servers/{uuid}/console/ticket")
}

/// Inserts a `servers` row directly, so the test controls whether it has a container.
async fn insert_server(db: &DbPool, uuid: &str, container_id: Option<&str>) {
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO servers (uuid, name, template_id, container_id, status, port, memory_mb, cpu_shares, \
         environment, created_at, updated_at) \
         VALUES (?, 'console-test', 'minecraft-paper', ?, 'created', 25565, 2048, 1024, '{}', ?, ?)",
    )
    .bind(uuid)
    .bind(container_id)
    .bind(&now)
    .bind(&now)
    .execute(db)
    .await
    .unwrap();
}

async fn bearer_for_new_user(state: &AppState, username: &str, role: &str) -> (i64, String) {
    let id = insert_user(&state.db, username, role).await;
    let bearer = format!("Bearer {}", generate_jwt(id, &state.jwt_keys).unwrap());
    (id, bearer)
}

/// Requests a ticket and returns the status, the response headers and the JSON body.
async fn request_ticket(
    state: &Arc<AppState>,
    uuid: &str,
    bearer: &str,
) -> (StatusCode, HeaderMap, Value) {
    let request = Request::builder()
        .method(Method::POST)
        .uri(ticket_uri(uuid))
        .header(header::AUTHORIZATION, bearer)
        .body(Body::empty())
        .unwrap();
    let response = create_router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    (status, headers, serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test]
async fn ticket_requires_authentication() {
    let (state, _dir) = test_state().await;
    insert_server(&state.db, SERVER_UUID, Some("c-1")).await;

    let (status, body) = send(&state, Method::POST, &ticket_uri(SERVER_UUID), None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body.unwrap()["success"], Value::Bool(false));
    assert_eq!(state.console_tickets.len(), 0);
}

#[tokio::test]
async fn editor_and_admin_get_a_ticket_bound_to_them_and_the_server() {
    let (state, _dir) = test_state().await;
    insert_server(&state.db, SERVER_UUID, Some("c-1")).await;

    for (username, role) in [("ed", "editor"), ("ad", "admin")] {
        let (id, bearer) = bearer_for_new_user(&state, username, role).await;
        let (status, _, body) = request_ticket(&state, SERVER_UUID, &bearer).await;
        assert_eq!(status, StatusCode::OK, "{role}: {body}");

        let keys: BTreeSet<&str> = body
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, BTreeSet::from(["ticket", "expires_in"]), "{body}");
        assert_eq!(body["expires_in"], Value::from(30));
        let ticket = body["ticket"].as_str().unwrap();
        assert_eq!(ticket.len(), 64, "{ticket}");
        assert!(
            ticket
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            "{ticket}"
        );

        assert_eq!(state.console_tickets.len(), 1);
        assert_eq!(
            state.console_tickets.redeem(ticket, SERVER_UUID).unwrap(),
            id
        );
    }
}

#[tokio::test]
async fn no_ticket_is_issued_for_an_unknown_server_or_one_without_container() {
    let (state, _dir) = test_state().await;
    let (_, bearer) = bearer_for_new_user(&state, "ad", "admin").await;
    let without_container = "44444444-4444-4444-4444-444444444444";
    insert_server(&state.db, without_container, None).await;

    let (status, _, body) = request_ticket(&state, SERVER_UUID, &bearer).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(state.console_tickets.len(), 0);

    let (status, _, body) = request_ticket(&state, without_container, &bearer).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(state.console_tickets.len(), 0);
}

#[tokio::test]
async fn a_role_without_console_access_gets_403_and_no_ticket() {
    let (state, _dir) = test_state().await;
    insert_server(&state.db, SERVER_UUID, Some("c-1")).await;
    let (_, bearer) = bearer_for_new_user(&state, "odd", "superuser").await;

    let (status, _, body) = request_ticket(&state, SERVER_UUID, &bearer).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(state.console_tickets.len(), 0);
}

#[tokio::test]
async fn ticket_response_is_never_cached() {
    let (state, _dir) = test_state().await;
    insert_server(&state.db, SERVER_UUID, Some("c-1")).await;
    let (_, bearer) = bearer_for_new_user(&state, "ad", "admin").await;

    let (status, headers, _) = request_ticket(&state, SERVER_UUID, &bearer).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers
            .get(header::CACHE_CONTROL)
            .and_then(|value| value.to_str().ok()),
        Some("no-store")
    );
    // The security-headers layer must not add a second value next to the handler's own.
    assert_eq!(headers.get_all(header::CACHE_CONTROL).iter().count(), 1);
}
