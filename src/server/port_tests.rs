//! Router-level tests for port planning on `POST /api/servers`: invalid ports are rejected with a 400 and host
//! ports already used by another server with a 409, both before the daemon talks to Docker; server responses list
//! every published port.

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
        json!({"name": "x", "template_id": "minecraft-paper", "port": 0, "environment": {"EULA": "TRUE"}}),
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

/// Inserts a server row (without container) and its published ports directly with SQL, so these tests do not
/// rely on the persistence code they exercise.
async fn insert_server(
    state: &Arc<AppState>,
    uuid: &str,
    template_id: &str,
    port: u16,
    ports: &[(u16, u16, &str)],
) -> i64 {
    let now = chrono::Utc::now().to_rfc3339();
    let id = sqlx::query(
        "INSERT INTO servers (uuid, name, template_id, container_id, status, port, memory_mb, cpu_shares, \
         environment, created_at, updated_at) VALUES (?, 'existing', ?, NULL, 'created', ?, 4096, 1024, '{}', ?, ?)",
    )
    .bind(uuid)
    .bind(template_id)
    .bind(i64::from(port))
    .bind(&now)
    .bind(&now)
    .execute(&state.db)
    .await
    .unwrap()
    .last_insert_rowid();

    for &(host_port, container_port, protocol) in ports {
        sqlx::query(
            "INSERT INTO server_ports (server_id, host_port, container_port, protocol) VALUES (?, ?, ?, ?)",
        )
        .bind(id)
        .bind(i64::from(host_port))
        .bind(i64::from(container_port))
        .bind(protocol)
        .execute(&state.db)
        .await
        .unwrap();
    }
    id
}

async fn insert_valheim_on_2456(state: &Arc<AppState>) {
    insert_server(
        state,
        "valheim-2456",
        "valheim",
        2456,
        &[(2456, 2456, "udp"), (2457, 2457, "udp")],
    )
    .await;
}

async fn create(state: &Arc<AppState>, bearer: &str, body: Value) -> (StatusCode, Option<Value>) {
    send(
        state,
        Method::POST,
        "/api/servers",
        Some(bearer),
        Some(body),
    )
    .await
}

/// A 409 (instead of the 502 every Docker call returns in tests) proves the conflict is found before Docker.
fn assert_conflict(status: StatusCode, response: &Option<Value>, port: u16) {
    assert_eq!(status, StatusCode::CONFLICT, "{response:?}");
    let error = response
        .as_ref()
        .and_then(|json| json["error"].as_str())
        .unwrap_or_default();
    let expected = format!("Host port {port} is already used by another server");
    assert!(
        error.contains(&expected),
        "error {error:?} does not contain {expected:?}"
    );
}

#[tokio::test]
async fn host_port_used_by_another_server_is_rejected_before_docker() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;
    insert_valheim_on_2456(&state).await;

    // Port 2457 needs 2457 and 2458; 2457 is the existing server's second port.
    let (status, response) = create(
        &state,
        &bearer,
        json!({"name": "x", "template_id": "valheim", "port": 2457}),
    )
    .await;

    assert_conflict(status, &response, 2457);
    assert_eq!(server_count(&state).await, 1);
}

#[tokio::test]
async fn primary_port_of_a_server_without_stored_mappings_is_reserved() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;
    insert_server(&state, "legacy", "minecraft-paper", 25565, &[]).await;

    let (status, response) = create(
        &state,
        &bearer,
        json!({"name": "x", "template_id": "minecraft-paper", "environment": {"EULA": "TRUE"}}),
    )
    .await;

    assert_conflict(status, &response, 25565);
    assert_eq!(server_count(&state).await, 1);
}

#[tokio::test]
async fn host_port_conflicts_ignore_the_protocol() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;
    insert_server(
        &state,
        "tcp-only",
        "valheim",
        27015,
        &[(27015, 27015, "tcp")],
    )
    .await;

    let (status, response) = create(
        &state,
        &bearer,
        json!({"name": "x", "template_id": "valheim", "port": 27015}),
    )
    .await;

    assert_conflict(status, &response, 27015);
}

#[tokio::test]
async fn free_host_ports_pass_the_conflict_check() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;
    insert_valheim_on_2456(&state).await;

    let (status, response) = create(
        &state,
        &bearer,
        json!({"name": "x", "template_id": "valheim", "port": 2466}),
    )
    .await;

    assert_eq!(status, StatusCode::BAD_GATEWAY, "{response:?}");
    assert_eq!(server_count(&state).await, 1);
}

#[tokio::test]
async fn server_responses_list_every_published_port_in_template_order() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;
    insert_valheim_on_2456(&state).await;
    insert_server(&state, "legacy", "minecraft-paper", 25565, &[]).await;
    let valheim_ports = json!([
        {"host_port": 2456, "container_port": 2456, "protocol": "udp"},
        {"host_port": 2457, "container_port": 2457, "protocol": "udp"}
    ]);

    let (status, list) = send(&state, Method::GET, "/api/servers", Some(&bearer), None).await;
    assert_eq!(status, StatusCode::OK);
    let list = list.unwrap();
    let servers = list.as_array().unwrap();
    assert_eq!(servers.len(), 2);
    let by_uuid = |uuid: &str| {
        servers
            .iter()
            .find(|s| s["uuid"] == uuid)
            .unwrap_or_else(|| panic!("{uuid} missing from {list}"))
    };
    assert_eq!(by_uuid("valheim-2456")["ports"], valheim_ports);
    assert_eq!(by_uuid("valheim-2456")["port"], 2456);
    assert_eq!(by_uuid("legacy")["ports"], json!([]));

    let (status, valheim) = send(
        &state,
        Method::GET,
        "/api/servers/valheim-2456",
        Some(&bearer),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let valheim = valheim.unwrap();
    assert_eq!(valheim["ports"], valheim_ports);
    assert_eq!(valheim["port"], 2456);

    let (status, legacy) = send(
        &state,
        Method::GET,
        "/api/servers/legacy",
        Some(&bearer),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(legacy.unwrap()["ports"], json!([]));
}

#[tokio::test]
async fn deleting_a_server_frees_its_host_ports() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;
    insert_valheim_on_2456(&state).await;

    let (status, _) = send(
        &state,
        Method::DELETE,
        "/api/servers/valheim-2456",
        Some(&bearer),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let port_rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM server_ports")
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(port_rows, 0);

    // Passing the conflict check means reaching the unreachable Docker client.
    let (status, response) = create(
        &state,
        &bearer,
        json!({"name": "x", "template_id": "valheim", "port": 2456}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{response:?}");
}
