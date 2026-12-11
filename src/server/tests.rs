//! Router-level authentication tests: every `/api/*` route except health and login requires a valid bearer token,
//! and the public health endpoint discloses nothing but liveness.

use axum::http::{Method, StatusCode};
use jsonwebtoken::{encode, EncodingKey, Header};
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::Arc;

use super::test_support::{
    insert_user, insert_user_with_password_hash, send, test_state, TEST_JWT_SECRET,
};
use crate::auth::{generate_jwt, hash_password, Claims};
use crate::server::AppState;

const SERVER_UUID: &str = "00000000-0000-0000-0000-000000000000";
const WS_ROUTE: &str = "/api/ws/servers/{uuid}/console";

/// Routes reachable without a token.
const PUBLIC: &[(Method, &str)] = &[
    (Method::GET, "/api/health"),
    (Method::POST, "/api/auth/login"),
];

/// Every protected method + route pattern registered in `create_router`, with a concrete URI to call it.
const PROTECTED: &[(Method, &str, &str)] = &[
    (Method::GET, "/api/auth/me", "/api/auth/me"),
    (Method::GET, "/api/system", "/api/system"),
    (Method::GET, "/api/users", "/api/users"),
    (Method::POST, "/api/users", "/api/users"),
    (
        Method::PUT,
        "/api/users/{id}/password",
        "/api/users/1/password",
    ),
    (Method::DELETE, "/api/users/{id}", "/api/users/1"),
    (Method::GET, "/api/templates", "/api/templates"),
    (Method::GET, "/api/templates/{id}", "/api/templates/valheim"),
    (
        Method::POST,
        "/api/templates/reload",
        "/api/templates/reload",
    ),
    (Method::GET, "/api/servers", "/api/servers"),
    (Method::POST, "/api/servers", "/api/servers"),
    (
        Method::GET,
        "/api/servers/{uuid}",
        "/api/servers/00000000-0000-0000-0000-000000000000",
    ),
    (
        Method::DELETE,
        "/api/servers/{uuid}",
        "/api/servers/00000000-0000-0000-0000-000000000000",
    ),
    (
        Method::POST,
        "/api/servers/{uuid}/start",
        "/api/servers/00000000-0000-0000-0000-000000000000/start",
    ),
    (
        Method::POST,
        "/api/servers/{uuid}/stop",
        "/api/servers/00000000-0000-0000-0000-000000000000/stop",
    ),
    (
        Method::POST,
        "/api/servers/{uuid}/restart",
        "/api/servers/00000000-0000-0000-0000-000000000000/restart",
    ),
    (
        Method::POST,
        "/api/servers/{uuid}/console/ticket",
        "/api/servers/00000000-0000-0000-0000-000000000000/console/ticket",
    ),
    (
        Method::GET,
        WS_ROUTE,
        "/api/ws/servers/00000000-0000-0000-0000-000000000000/console",
    ),
];

/// Protected routes served over plain HTTP (the WebSocket route authenticates through a single-use ticket).
fn protected_http_routes() -> impl Iterator<Item = &'static (Method, &'static str, &'static str)> {
    PROTECTED
        .iter()
        .filter(|(_, pattern, _)| *pattern != WS_ROUTE)
}

/// Signs arbitrary claims, bypassing `generate_jwt`, so tests can forge tokens the server must reject.
fn sign_claims(exp: i64, secret: &[u8]) -> String {
    let claims = Claims {
        sub: 1,
        exp: exp as usize,
    };
    encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(secret).unwrap(),
    )
    .unwrap()
}

async fn admin_bearer(state: &Arc<AppState>) -> String {
    let id = insert_user(&state.db, "admin", "admin").await;
    let token = generate_jwt(id, &state.jwt_keys).unwrap();
    format!("Bearer {token}")
}

/// Asserts the standard `AppError` 401 body shape for one request.
async fn assert_unauthorized(
    state: &Arc<AppState>,
    method: &Method,
    uri: &str,
    auth: Option<&str>,
) {
    let (status, body) = send(state, method.clone(), uri, auth, None).await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "{method} {uri} with auth {auth:?} must be 401"
    );
    let body = body.unwrap_or_else(|| panic!("{method} {uri}: 401 body must be JSON"));
    assert_eq!(body["success"], json!(false), "{method} {uri}: {body}");
}

/// Limitation: a new HTTP *method* added to an already classified path is not detected, because the guard compares
/// path literals only.
#[test]
fn every_router_path_is_classified_as_public_or_protected() {
    let source = include_str!("mod.rs");
    let start = source
        .find("pub fn create_router")
        .expect("create_router not found in mod.rs");
    let end = start
        + source[start..]
            .find(".fallback(")
            .expect(".fallback( not found after create_router");
    let router_source = &source[start..end];

    // Odd segments of a split on '"' are the contents of string literals (the router has no escaped quotes).
    let registered: BTreeSet<&str> = router_source
        .split('"')
        .skip(1)
        .step_by(2)
        .filter(|literal| literal.starts_with("/api/"))
        .collect();

    let classified: BTreeSet<&str> = PUBLIC
        .iter()
        .map(|(_, pattern)| *pattern)
        .chain(PROTECTED.iter().map(|(_, pattern, _)| *pattern))
        .collect();

    assert!(!registered.is_empty(), "no /api/ route literals found");
    assert_eq!(
        registered, classified,
        "every route in create_router must be listed in PUBLIC or PROTECTED (and vice versa)"
    );
}

#[test]
fn route_tables_have_no_duplicate_or_overlapping_entries() {
    let mut seen = BTreeSet::new();
    for (method, pattern) in PUBLIC
        .iter()
        .map(|(m, p)| (m, *p))
        .chain(PROTECTED.iter().map(|(m, p, _)| (m, *p)))
    {
        assert!(
            seen.insert((method.as_str(), pattern)),
            "{method} {pattern} listed twice"
        );
    }
}

/// Regression: `/api/system` and `/api/templates` used to answer without authentication.
#[tokio::test]
async fn protected_routes_reject_requests_without_token() {
    let (state, _dir) = test_state().await;
    for (method, _, uri) in protected_http_routes() {
        assert_unauthorized(&state, method, uri, None).await;
    }
}

#[tokio::test]
async fn protected_routes_reject_invalid_credentials() {
    let (state, _dir) = test_state().await;
    let now = chrono::Utc::now().timestamp();
    let wrong_key = format!(
        "Bearer {}",
        sign_claims(now + 3600, b"some-other-secret-that-is-at-least-32-bytes")
    );
    // Beyond jsonwebtoken's default 60 s leeway, signed with the right key.
    let expired = format!("Bearer {}", sign_claims(now - 3600, TEST_JWT_SECRET));
    let bad_credentials = [
        "Basic abc",
        "Bearer",
        "Bearer not-a-jwt",
        wrong_key.as_str(),
        expired.as_str(),
    ];

    for credential in bad_credentials {
        for (method, _, uri) in protected_http_routes() {
            assert_unauthorized(&state, method, uri, Some(credential)).await;
        }
    }
}

#[tokio::test]
async fn console_ws_without_upgrade_or_token_is_rejected() {
    let (state, _dir) = test_state().await;
    let uri = format!("/api/ws/servers/{SERVER_UUID}/console");
    let (status, _) = send(&state, Method::GET, &uri, None, None).await;
    assert!(
        !status.is_success(),
        "console WS must not succeed without upgrade/token, got {status}"
    );
}

/// The body must be exactly `{"status": …}`, so re-adding any field fails here. With the unreachable test Docker
/// client the status is deterministically `degraded`.
#[tokio::test]
async fn health_is_public_and_only_reports_status() {
    let (state, _dir) = test_state().await;
    let (status, body) = send(&state, Method::GET, "/api/health", None, None).await;
    assert_eq!(status, StatusCode::OK);

    assert_eq!(body, Some(json!({ "status": "degraded" })));
}

#[tokio::test]
async fn login_is_public() {
    let (state, _dir) = test_state().await;
    let hash = hash_password("secret-pass-1".into()).await.unwrap();
    insert_user_with_password_hash(&state.db, "alice", "admin", &hash).await;

    let (status, body) = send(
        &state,
        Method::POST,
        "/api/auth/login",
        None,
        Some(json!({ "username": "alice", "password": "secret-pass-1" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let token = body.expect("login body must be JSON")["token"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(!token.is_empty(), "login must return a token");

    let (status, _) = send(
        &state,
        Method::POST,
        "/api/auth/login",
        None,
        Some(json!({ "username": "alice", "password": "wrong-pass" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn spa_fallback_is_public() {
    let (state, _dir) = test_state().await;
    for uri in ["/", "/servers"] {
        let (status, body) = send(&state, Method::GET, uri, None, None).await;
        assert_eq!(status, StatusCode::OK, "GET {uri}");
        assert!(
            body.is_none(),
            "GET {uri} must serve the HTML SPA, not JSON"
        );
    }
}

#[tokio::test]
async fn authenticated_requests_reach_the_handlers() {
    let (state, _dir) = test_state().await;
    let bearer = admin_bearer(&state).await;
    let auth = Some(bearer.as_str());

    let (status, body) = send(&state, Method::GET, "/api/templates", auth, None).await;
    assert_eq!(status, StatusCode::OK);
    let templates = body.expect("templates body must be JSON");
    assert!(
        templates.as_array().is_some_and(|list| list.len() >= 2),
        "expected the two seeded templates, got {templates}"
    );

    let (status, body) = send(&state, Method::GET, "/api/templates/valheim", auth, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body.expect("template body must be JSON")["template"]["id"],
        json!("valheim")
    );

    let (status, _) = send(&state, Method::GET, "/api/templates/nope", auth, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, body) = send(&state, Method::GET, "/api/servers", auth, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, Some(json!([])));

    let (status, body) = send(&state, Method::GET, "/api/system", auth, None).await;
    assert_eq!(status, StatusCode::OK);
    let system = body.expect("system body must be JSON");
    for field in ["host_arch", "x86_emulation_supported", "kernel_arch", "os"] {
        assert!(system.get(field).is_some(), "/api/system misses {field}");
    }
    let docker = system["docker"]
        .as_object()
        .unwrap_or_else(|| panic!("docker must be an object: {system}"));
    assert_eq!(docker.get("connected"), Some(&json!(false)));
    assert!(
        docker
            .get("error")
            .and_then(|error| error.as_str())
            .is_some_and(|error| !error.is_empty()),
        "docker.error must be a non-empty string: {system}"
    );
    let docker_keys: BTreeSet<&str> = docker.keys().map(String::as_str).collect();
    assert_eq!(
        docker_keys,
        BTreeSet::from(["connected", "error"]),
        "an unreachable engine must expose only connected + error: {system}"
    );
    assert!(
        system.get("requires_emulation").is_none(),
        "requires_emulation was dropped: {system}"
    );
}
