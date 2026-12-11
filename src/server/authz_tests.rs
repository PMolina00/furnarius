//! Router-level authorization tests: the caller's role is read from the database on every request and checked
//! against the permission matrix, so editors are refused admin-only actions with 403 while still reaching the
//! handlers they are allowed to use, and deleting, demoting or corrupting an account takes effect immediately.

use axum::http::{Method, StatusCode};
use jsonwebtoken::{encode, EncodingKey, Header};
use serde_json::{json, Value};
use std::sync::Arc;

use super::test_support::{
    insert_user, insert_user_with_password_hash, send, test_state, TestDir, TEST_JWT_SECRET,
};
use crate::auth::{generate_jwt, hash_password};
use crate::server::AppState;

const EDITOR_PASSWORD: &str = "editor-pass-1";

struct Fixture {
    state: Arc<AppState>,
    _dir: TestDir,
    admin_id: i64,
    editor_id: i64,
    admin: String,
    editor: String,
}

fn bearer_for(state: &AppState, user_id: i64) -> String {
    format!("Bearer {}", generate_jwt(user_id, &state.jwt_keys).unwrap())
}

/// One admin and one editor; the editor has a real password hash so it can change its own password.
async fn fixture() -> Fixture {
    let (state, dir) = test_state().await;
    let admin_id = insert_user(&state.db, "admin", "admin").await;
    let editor_hash = hash_password(EDITOR_PASSWORD.into()).await.unwrap();
    let editor_id =
        insert_user_with_password_hash(&state.db, "editor", "editor", &editor_hash).await;
    Fixture {
        admin: bearer_for(&state, admin_id),
        editor: bearer_for(&state, editor_id),
        state,
        _dir: dir,
        admin_id,
        editor_id,
    }
}

async fn set_role(state: &AppState, user_id: i64, role: &str) {
    sqlx::query("UPDATE users SET role = ? WHERE id = ?")
        .bind(role)
        .bind(user_id)
        .execute(&state.db)
        .await
        .unwrap();
}

async fn user_count(state: &AppState) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(&state.db)
        .await
        .unwrap()
}

/// Sends a request and asserts the exact status, returning the JSON body (if any).
async fn expect_status(
    state: &Arc<AppState>,
    auth: &str,
    method: Method,
    uri: &str,
    body: Option<Value>,
    expected: StatusCode,
) -> Option<Value> {
    let (status, response) = send(state, method.clone(), uri, Some(auth), body).await;
    assert_eq!(status, expected, "{method} {uri}: body {response:?}");
    response
}

/// Asserts a 403 with the standard error body.
async fn expect_forbidden(
    state: &Arc<AppState>,
    auth: &str,
    method: Method,
    uri: &str,
    body: Option<Value>,
) {
    let response = expect_status(
        state,
        auth,
        method.clone(),
        uri,
        body,
        StatusCode::FORBIDDEN,
    )
    .await
    .unwrap_or_else(|| panic!("{method} {uri}: 403 body must be JSON"));
    assert_eq!(
        response["success"],
        json!(false),
        "{method} {uri}: {response}"
    );
}

#[tokio::test]
async fn editor_is_forbidden_from_admin_only_routes() {
    let f = fixture().await;
    let admin_id = f.admin_id;
    let denied: [(Method, String, Option<Value>); 6] = [
        (Method::POST, "/api/templates/reload".into(), None),
        (Method::GET, "/api/users".into(), None),
        (
            Method::POST,
            "/api/users".into(),
            Some(json!({ "username": "x", "password": "secret1", "role": "editor" })),
        ),
        (Method::DELETE, format!("/api/users/{admin_id}"), None),
        (
            Method::PUT,
            format!("/api/users/{admin_id}/password"),
            Some(json!({ "new_password": "secret12" })),
        ),
        // The permission check runs before the lookup, so an unknown uuid is 403, not 404.
        (Method::DELETE, "/api/servers/does-not-exist".into(), None),
    ];

    for (method, uri, body) in denied {
        expect_forbidden(&f.state, &f.editor, method, &uri, body).await;
    }

    // None of the refused actions had a side effect.
    assert_eq!(user_count(&f.state).await, 2);
    let (status, _) = send(
        &f.state,
        Method::POST,
        "/api/auth/login",
        None,
        Some(json!({ "username": "editor", "password": EDITOR_PASSWORD })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn editor_reaches_the_handlers_it_is_allowed_to_use() {
    let f = fixture().await;
    let (state, editor) = (&f.state, f.editor.as_str());

    let body = expect_status(
        state,
        editor,
        Method::GET,
        "/api/servers",
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(body, Some(json!([])));

    expect_status(
        state,
        editor,
        Method::GET,
        "/api/servers/nope",
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
    for action in ["start", "stop", "restart"] {
        let uri = format!("/api/servers/nope/{action}");
        expect_status(
            state,
            editor,
            Method::POST,
            &uri,
            None,
            StatusCode::NOT_FOUND,
        )
        .await;
    }
    expect_status(
        state,
        editor,
        Method::POST,
        "/api/servers",
        Some(json!({ "name": "x", "template_id": "does-not-exist" })),
        StatusCode::NOT_FOUND,
    )
    .await;

    expect_status(
        state,
        editor,
        Method::GET,
        "/api/templates",
        None,
        StatusCode::OK,
    )
    .await;
    expect_status(
        state,
        editor,
        Method::GET,
        "/api/templates/valheim",
        None,
        StatusCode::OK,
    )
    .await;
    expect_status(
        state,
        editor,
        Method::GET,
        "/api/system",
        None,
        StatusCode::OK,
    )
    .await;

    let me = expect_status(
        state,
        editor,
        Method::GET,
        "/api/auth/me",
        None,
        StatusCode::OK,
    )
    .await
    .unwrap();
    assert_eq!(me["role"], json!("editor"));
    assert_eq!(me["username"], json!("editor"));
}

#[tokio::test]
async fn admin_is_allowed_on_admin_only_routes() {
    let f = fixture().await;
    let (state, admin) = (&f.state, f.admin.as_str());

    expect_status(
        state,
        admin,
        Method::POST,
        "/api/templates/reload",
        None,
        StatusCode::OK,
    )
    .await;

    let users = expect_status(
        state,
        admin,
        Method::GET,
        "/api/users",
        None,
        StatusCode::OK,
    )
    .await
    .unwrap();
    assert_eq!(users.as_array().map(Vec::len), Some(2), "{users}");

    expect_status(
        state,
        admin,
        Method::DELETE,
        "/api/servers/nope",
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
}

/// Regression: a token used to stay valid for its whole lifetime after the account was deleted.
#[tokio::test]
async fn deleted_user_token_is_rejected() {
    let f = fixture().await;
    sqlx::query("DELETE FROM users WHERE id = ?")
        .bind(f.editor_id)
        .execute(&f.state.db)
        .await
        .unwrap();

    for uri in ["/api/auth/me", "/api/servers"] {
        let body = expect_status(
            &f.state,
            &f.editor,
            Method::GET,
            uri,
            None,
            StatusCode::UNAUTHORIZED,
        )
        .await
        .unwrap();
        assert_eq!(body["success"], json!(false));
    }
}

/// Regression: the role used to be trusted from the token, so a demoted admin kept admin rights until it expired.
#[tokio::test]
async fn demoted_admin_loses_admin_rights_immediately() {
    let f = fixture().await;
    set_role(&f.state, f.admin_id, "editor").await;

    expect_forbidden(
        &f.state,
        &f.admin,
        Method::POST,
        "/api/templates/reload",
        None,
    )
    .await;
    let me = expect_status(
        &f.state,
        &f.admin,
        Method::GET,
        "/api/auth/me",
        None,
        StatusCode::OK,
    )
    .await
    .unwrap();
    assert_eq!(me["role"], json!("editor"));
}

/// An unrecognized stored role is denied everywhere, including the endpoint that reports the caller's identity.
#[tokio::test]
async fn unknown_role_is_forbidden_everywhere() {
    let f = fixture().await;
    set_role(&f.state, f.admin_id, "superuser").await;

    for uri in ["/api/auth/me", "/api/servers"] {
        expect_forbidden(&f.state, &f.admin, Method::GET, uri, None).await;
    }
}

/// Tokens issued before the claims were reduced to `sub`/`exp` still authenticate, but their `role` is ignored.
#[tokio::test]
async fn legacy_token_role_claim_is_ignored() {
    let f = fixture().await;
    let exp = chrono::Utc::now().timestamp() + 3600;
    let legacy_claims = json!({
        "sub": f.editor_id,
        "username": "editor",
        "role": "admin",
        "exp": exp,
    });
    let token = encode(
        &Header::default(),
        &legacy_claims,
        &EncodingKey::from_secret(TEST_JWT_SECRET).unwrap(),
    )
    .unwrap();
    let legacy = format!("Bearer {token}");

    expect_forbidden(&f.state, &legacy, Method::GET, "/api/users", None).await;
    let me = expect_status(
        &f.state,
        &legacy,
        Method::GET,
        "/api/auth/me",
        None,
        StatusCode::OK,
    )
    .await
    .unwrap();
    assert_eq!(me["role"], json!("editor"));
}

#[tokio::test]
async fn admin_changes_own_password_only_with_the_current_one() {
    let (state, _dir) = test_state().await;
    let admin_hash = hash_password("admin-pass-12".into()).await.unwrap();
    let admin_id = insert_user_with_password_hash(&state.db, "root", "admin", &admin_hash).await;
    let admin = bearer_for(&state, admin_id);
    let uri = format!("/api/users/{admin_id}/password");

    for body in [
        json!({ "new_password": "secret-12345" }),
        json!({ "current_password": "wrong-pass", "new_password": "secret-12345" }),
    ] {
        expect_status(
            &state,
            &admin,
            Method::PUT,
            &uri,
            Some(body),
            StatusCode::BAD_REQUEST,
        )
        .await;
    }

    expect_status(
        &state,
        &admin,
        Method::PUT,
        &uri,
        Some(json!({ "current_password": "admin-pass-12", "new_password": "secret-12345" })),
        StatusCode::OK,
    )
    .await;
    let (status, _) = send(
        &state,
        Method::POST,
        "/api/auth/login",
        None,
        Some(json!({ "username": "root", "password": "secret-12345" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the new password must be in effect");
}

#[tokio::test]
async fn editor_changes_own_password_only_with_the_current_one() {
    let f = fixture().await;
    let uri = format!("/api/users/{}/password", f.editor_id);

    let body = expect_status(
        &f.state,
        &f.editor,
        Method::PUT,
        &uri,
        Some(json!({ "current_password": "wrong-pass", "new_password": "secret-12345" })),
        StatusCode::BAD_REQUEST,
    )
    .await
    .unwrap();
    assert_eq!(body["success"], json!(false));

    expect_status(
        &f.state,
        &f.editor,
        Method::PUT,
        &uri,
        Some(json!({ "current_password": EDITOR_PASSWORD, "new_password": "secret-12345" })),
        StatusCode::OK,
    )
    .await;

    let (status, _) = send(
        &f.state,
        Method::POST,
        "/api/auth/login",
        None,
        Some(json!({ "username": "editor", "password": "secret-12345" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the new password must be in effect");
}
