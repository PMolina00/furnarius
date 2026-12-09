//! Router-level tests for the security headers on every kind of response, the JSON 404 of unknown API paths and
//! the absence of internal error details in 5xx bodies.
use axum::http::{header, HeaderName, Method, StatusCode};
use serde_json::{json, Value};

use super::security_headers::CONTENT_SECURITY_POLICY;
use super::test_support::{insert_user, send, send_raw, test_state};
use super::EmbeddedAssets;
use crate::auth::generate_jwt;

fn header_text(
    response: &axum::http::Response<axum::body::Body>,
    name: HeaderName,
) -> Option<&str> {
    response.headers().get(name).and_then(|v| v.to_str().ok())
}

fn assert_security_headers(response: &axum::http::Response<axum::body::Body>, what: &str) {
    assert_eq!(
        header_text(response, header::CONTENT_SECURITY_POLICY),
        Some(CONTENT_SECURITY_POLICY),
        "{what}"
    );
    assert_eq!(
        header_text(response, header::X_CONTENT_TYPE_OPTIONS),
        Some("nosniff"),
        "{what}"
    );
    assert_eq!(
        header_text(response, header::REFERRER_POLICY),
        Some("no-referrer"),
        "{what}"
    );
    assert_eq!(
        header_text(response, header::X_FRAME_OPTIONS),
        Some("DENY"),
        "{what}"
    );
}

#[tokio::test]
async fn every_kind_of_response_carries_the_security_headers() {
    let (state, _dir) = test_state().await;
    for (uri, expected_status) in [
        ("/", StatusCode::OK),
        ("/servidores", StatusCode::OK),
        ("/api/health", StatusCode::OK),
        ("/api/servers", StatusCode::UNAUTHORIZED),
        ("/api/does-not-exist", StatusCode::NOT_FOUND),
    ] {
        let response = send_raw(&state, Method::GET, uri).await;
        assert_eq!(response.status(), expected_status, "{uri}");
        assert_security_headers(&response, uri);
    }
}

#[tokio::test]
async fn only_api_responses_and_not_the_ui_are_marked_no_store() {
    let (state, _dir) = test_state().await;
    for uri in ["/api/health", "/api/servers", "/api/does-not-exist"] {
        let response = send_raw(&state, Method::GET, uri).await;
        assert_eq!(
            header_text(&response, header::CACHE_CONTROL),
            Some("no-store"),
            "{uri}"
        );
    }

    let index = send_raw(&state, Method::GET, "/").await;
    assert!(index.headers().get(header::CACHE_CONTROL).is_none());

    // Hashed assets keep their cacheability; skipped when the UI build embeds none.
    if let Some(asset) = EmbeddedAssets::iter().find(|path| path.starts_with("assets/")) {
        let response = send_raw(&state, Method::GET, &format!("/{asset}")).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_security_headers(&response, &asset);
        assert!(response.headers().get(header::CACHE_CONTROL).is_none());
    }
}

#[tokio::test]
async fn the_index_page_declares_its_charset_on_the_root_and_on_spa_routes() {
    let (state, _dir) = test_state().await;
    for uri in ["/", "/index.html", "/some/client/route"] {
        let response = send_raw(&state, Method::GET, uri).await;
        assert_eq!(response.status(), StatusCode::OK, "{uri}");
        assert_eq!(
            header_text(&response, header::CONTENT_TYPE),
            Some("text/html; charset=utf-8"),
            "{uri}"
        );
    }
}

#[tokio::test]
async fn unknown_api_paths_answer_a_json_404_instead_of_the_spa() {
    let (state, _dir) = test_state().await;
    for (method, uri) in [
        (Method::GET, "/api/does-not-exist"),
        (Method::POST, "/api/nope"),
        (Method::GET, "/api/servers/x/unknown"),
    ] {
        let (status, body) = send(&state, method.clone(), uri, None, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {uri}");
        assert_eq!(
            body,
            Some(json!({"success": false, "error": "Unknown API endpoint"})),
            "{method} {uri}"
        );
    }

    for uri in ["/", "/servidores"] {
        let response = send_raw(&state, Method::GET, uri).await;
        assert_eq!(response.status(), StatusCode::OK, "{uri}");
    }
}

#[tokio::test]
async fn docker_failures_do_not_leak_engine_details() {
    let (state, _dir) = test_state().await;
    let admin = insert_user(&state.db, "ad", "admin").await;
    let bearer = format!("Bearer {}", generate_jwt(admin, &state.jwt_keys).unwrap());

    let (status, body) = send(
        &state,
        Method::POST,
        "/api/servers",
        Some(&bearer),
        Some(json!({"name": "x", "template_id": "minecraft-paper", "port": 25565, "environment": {"EULA": "TRUE"}})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    let body = body.unwrap().to_string();
    assert!(body.contains("reference"), "{body}");
    assert!(!body.contains("Docker is not available in tests"), "{body}");
    assert!(!body.contains("docker.invalid"), "{body}");

    // The diagnostics page for administrators deliberately keeps the connection error text.
    let (status, body) = send(&state, Method::GET, "/api/system", Some(&bearer), None).await;
    assert_eq!(status, StatusCode::OK);
    let docker = &body.unwrap()["docker"];
    assert_eq!(docker["connected"], Value::Bool(false));
    assert!(docker["error"].is_string());
}

#[tokio::test]
async fn health_stays_degraded_across_cached_calls() {
    let (state, _dir) = test_state().await;
    for _ in 0..2 {
        let (status, body) = send(&state, Method::GET, "/api/health", None, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, Some(json!({"status": "degraded"})));
    }
}

#[tokio::test]
async fn malformed_json_bodies_use_the_standard_error_envelope() {
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    let (state, _dir) = test_state().await;
    let request = Request::post("/api/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{broken"))
        .unwrap();
    let response = super::create_router(state.clone())
        .oneshot(request)
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        header_text(&response, header::CONTENT_TYPE),
        Some("application/json")
    );
    let bytes = axum::body::to_bytes(response.into_body(), 4096)
        .await
        .unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["success"], Value::Bool(false));
    assert!(body["error"].is_string(), "{body}");
}

#[tokio::test]
async fn an_invalid_token_does_not_expose_the_library_error_name() {
    let (state, _dir) = test_state().await;
    let (status, body) = send(
        &state,
        Method::GET,
        "/api/templates",
        Some("Bearer abc"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let text = body.unwrap().to_string();
    assert!(!text.contains("InvalidToken"), "{text}");
}
