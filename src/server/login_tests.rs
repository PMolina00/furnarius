//! Router-level tests for the login limiter and the password policy: repeated failures are answered with 429 and
//! `Retry-After` (per username and client address), a successful login clears the account's counter, unknown
//! users and wrong passwords get the same answer, and every password that is set must be 12–128 characters.

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, HeaderMap, Method, Request, StatusCode};
use serde_json::{json, Value};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use tower::ServiceExt;

use super::test_support::{insert_user_with_password_hash, send, test_state, TestDir};
use crate::auth::{generate_jwt, hash_password, verify_password};
use crate::server::{create_router, AppState};

const CORRECT_PASSWORD: &str = "correct-password-1";
const WRONG_PASSWORD: &str = "wrong-password-1";
const INVALID_CREDENTIALS: &str = "Invalid username or password";
const CLIENT_1: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
const CLIENT_2: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2));

struct LoginResponse {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

/// Posts a login, optionally as if the connection came from `client` (what `into_make_service_with_connect_info`
/// provides in production; tests that pass `None` exercise the shared unknown-client key).
async fn login(
    state: &Arc<AppState>,
    client: Option<IpAddr>,
    username: &str,
    password: &str,
) -> LoginResponse {
    let mut request = Request::builder()
        .method(Method::POST)
        .uri("/api/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "username": username, "password": password }).to_string(),
        ))
        .unwrap();
    if let Some(ip) = client {
        request
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::new(ip, 5000)));
    }

    let response = create_router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    LoginResponse {
        status,
        headers,
        body: serde_json::from_slice(&bytes).unwrap(),
    }
}

async fn expect_login(
    state: &Arc<AppState>,
    client: Option<IpAddr>,
    username: &str,
    password: &str,
    expected: StatusCode,
) -> LoginResponse {
    let response = login(state, client, username, password).await;
    assert_eq!(
        response.status, expected,
        "{username}@{client:?}: {}",
        response.body
    );
    response
}

/// Asserts a 429 with the standard body and a `Retry-After` within the 15-minute window.
fn assert_rate_limited(response: &LoginResponse) {
    assert_eq!(response.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(response.body["success"], json!(false));
    assert!(response.body.get("token").is_none());
    let retry_after: u64 = response
        .headers
        .get(header::RETRY_AFTER)
        .unwrap_or_else(|| panic!("429 without Retry-After"))
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=900).contains(&retry_after), "{retry_after}");
}

async fn state_with_user(username: &str) -> (Arc<AppState>, TestDir, i64) {
    let (state, dir) = test_state().await;
    let hash = hash_password(CORRECT_PASSWORD.into()).await.unwrap();
    let id = insert_user_with_password_hash(&state.db, username, "editor", &hash).await;
    (state, dir, id)
}

async fn stored_hash(state: &AppState, user_id: i64) -> String {
    sqlx::query_scalar("SELECT password_hash FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_one(&state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn passwords_set_through_the_api_must_have_12_to_128_characters() {
    let (state, _dir) = test_state().await;
    let admin_hash = hash_password(CORRECT_PASSWORD.into()).await.unwrap();
    let admin_id = insert_user_with_password_hash(&state.db, "admin", "admin", &admin_hash).await;
    let admin = format!(
        "Bearer {}",
        generate_jwt(admin_id, &state.jwt_keys).unwrap()
    );

    let (status, body) = send(
        &state,
        Method::POST,
        "/api/users",
        Some(&admin),
        Some(json!({ "username": "short", "password": "elevenchars", "role": "editor" })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");
    let message = body.unwrap()["error"].as_str().unwrap().to_string();
    assert!(message.contains("at least 12 characters"), "{message}");
    assert!(!message.contains("elevenchars"));

    let (status, body) = send(
        &state,
        Method::POST,
        "/api/users",
        Some(&admin),
        Some(json!({ "username": "twelve", "password": "twelve-chars", "role": "editor" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let created_id = body.unwrap()["id"].as_i64().unwrap();

    let user_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(user_count, 2, "the rejected user must not be created");

    let uri = format!("/api/users/{created_id}/password");
    let before = stored_hash(&state, created_id).await;
    for (new_password, bound) in [
        ("elevenchars".to_string(), "at least 12 characters"),
        ("p".repeat(129), "at most 128 characters"),
    ] {
        let (status, body) = send(
            &state,
            Method::PUT,
            &uri,
            Some(&admin),
            Some(json!({ "new_password": new_password })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");
        let message = body.unwrap()["error"].as_str().unwrap().to_string();
        assert!(message.contains(bound), "{message}");
    }
    assert_eq!(stored_hash(&state, created_id).await, before);

    let (status, body) = send(
        &state,
        Method::PUT,
        &uri,
        Some(&admin),
        Some(json!({ "new_password": "p".repeat(128) })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let after = stored_hash(&state, created_id).await;
    assert!(verify_password("p".repeat(128), after).await.unwrap());
}

#[tokio::test]
async fn unknown_user_and_wrong_password_get_the_same_answer() {
    let (state, _dir, _) = state_with_user("alice").await;

    let unknown = expect_login(
        &state,
        Some(CLIENT_1),
        "nobody",
        WRONG_PASSWORD,
        StatusCode::UNAUTHORIZED,
    )
    .await;
    let wrong = expect_login(
        &state,
        Some(CLIENT_1),
        "alice",
        WRONG_PASSWORD,
        StatusCode::UNAUTHORIZED,
    )
    .await;

    let expected = json!({ "success": false, "error": INVALID_CREDENTIALS });
    assert_eq!(unknown.body, expected);
    assert_eq!(wrong.body, expected);
    assert_eq!(
        unknown.headers.get(header::RETRY_AFTER),
        wrong.headers.get(header::RETRY_AFTER)
    );
}

#[tokio::test]
async fn sixth_attempt_is_refused_even_with_the_correct_password() {
    let (state, _dir, _) = state_with_user("victim").await;
    for _ in 0..5 {
        let response = expect_login(
            &state,
            None,
            "victim",
            WRONG_PASSWORD,
            StatusCode::UNAUTHORIZED,
        )
        .await;
        assert!(response.headers.get(header::RETRY_AFTER).is_none());
    }

    // A locked account is not verified at all, so guessing the right password does not get through.
    let locked = login(&state, None, "victim", CORRECT_PASSWORD).await;
    assert_rate_limited(&locked);
}

#[tokio::test]
async fn the_limit_is_kept_per_client_address() {
    let (state, _dir, _) = state_with_user("victim").await;
    for _ in 0..5 {
        expect_login(
            &state,
            Some(CLIENT_1),
            "victim",
            WRONG_PASSWORD,
            StatusCode::UNAUTHORIZED,
        )
        .await;
    }

    // Another address is not affected by the first one's failures...
    expect_login(
        &state,
        Some(CLIENT_2),
        "victim",
        WRONG_PASSWORD,
        StatusCode::UNAUTHORIZED,
    )
    .await;
    expect_login(
        &state,
        Some(CLIENT_2),
        "victim",
        CORRECT_PASSWORD,
        StatusCode::OK,
    )
    .await;
    // ...while the first one stays locked. Requests without connection info use their own shared key.
    assert_rate_limited(&login(&state, Some(CLIENT_1), "victim", CORRECT_PASSWORD).await);
    expect_login(&state, None, "victim", CORRECT_PASSWORD, StatusCode::OK).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_guesses_cannot_get_past_the_limit() {
    let (state, _dir, _) = state_with_user("victim").await;

    // All ten requests are in flight together (each one spends most of its time in Argon2), so only counting
    // attempts when they start keeps the number that reach password verification at five.
    let responses = futures_util::future::join_all(
        (0..10).map(|_| login(&state, Some(CLIENT_1), "victim", WRONG_PASSWORD)),
    )
    .await;

    let unauthorized = responses
        .iter()
        .filter(|r| r.status == StatusCode::UNAUTHORIZED)
        .count();
    let limited: Vec<&LoginResponse> = responses
        .iter()
        .filter(|r| r.status == StatusCode::TOO_MANY_REQUESTS)
        .collect();
    assert_eq!((unauthorized, limited.len()), (5, 5));
    for response in limited {
        assert_rate_limited(response);
    }
}

#[tokio::test]
async fn a_successful_login_clears_the_account_counter() {
    let (state, _dir, _) = state_with_user("alice").await;
    for _ in 0..4 {
        expect_login(
            &state,
            Some(CLIENT_1),
            "alice",
            WRONG_PASSWORD,
            StatusCode::UNAUTHORIZED,
        )
        .await;
    }
    let success = expect_login(
        &state,
        Some(CLIENT_1),
        "alice",
        CORRECT_PASSWORD,
        StatusCode::OK,
    )
    .await;
    assert!(success.body["token"].is_string());

    for _ in 0..5 {
        expect_login(
            &state,
            Some(CLIENT_1),
            "alice",
            WRONG_PASSWORD,
            StatusCode::UNAUTHORIZED,
        )
        .await;
    }
    assert_rate_limited(&login(&state, Some(CLIENT_1), "alice", WRONG_PASSWORD).await);
}

#[tokio::test]
async fn an_over_long_password_is_refused_with_the_generic_answer_and_counted() {
    let (state, _dir, _) = state_with_user("alice").await;
    let too_long = "x".repeat(129);

    for _ in 0..5 {
        let response = expect_login(
            &state,
            Some(CLIENT_1),
            "alice",
            &too_long,
            StatusCode::UNAUTHORIZED,
        )
        .await;
        assert_eq!(
            response.body,
            json!({ "success": false, "error": INVALID_CREDENTIALS })
        );
    }
    assert_rate_limited(&login(&state, Some(CLIENT_1), "alice", CORRECT_PASSWORD).await);
}

#[tokio::test]
async fn a_password_of_exactly_128_characters_can_log_in() {
    let (state, _dir) = test_state().await;
    let password = "y".repeat(128);
    let hash = hash_password(password.clone()).await.unwrap();
    insert_user_with_password_hash(&state.db, "long", "editor", &hash).await;

    expect_login(&state, Some(CLIENT_1), "long", &password, StatusCode::OK).await;
}

#[tokio::test]
async fn legacy_short_passwords_can_still_log_in() {
    let (state, _dir) = test_state().await;
    let hash = hash_password("abcd".into()).await.unwrap();
    insert_user_with_password_hash(&state.db, "legacy", "editor", &hash).await;

    expect_login(&state, Some(CLIENT_1), "legacy", "abcd", StatusCode::OK).await;
}
