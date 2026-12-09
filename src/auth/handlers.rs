use axum::extract::{Path, State};
use axum::Json;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::Row;
use std::sync::Arc;
use tracing::{info, warn};

use crate::auth::password::{
    dummy_password_hash, is_plausible_login_password, validate_new_password,
};
use crate::auth::rate_limit::ClientIp;
use crate::auth::{generate_jwt, hash_password, verify_password, AuthUser, Permission, Role};
use crate::error::{AppError, AppJson};
use crate::server::AppState;

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Serialize)]
pub struct UserInfo {
    pub id: i64,
    pub username: String,
    pub role: String,
}

#[derive(Debug, Serialize)]
pub struct UserListItem {
    pub id: i64,
    pub username: String,
    pub role: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateUserRequest {
    pub username: String,
    pub password: String,
    pub role: String,
}

#[derive(Debug, Deserialize)]
pub struct ChangePasswordRequest {
    pub current_password: Option<String>,
    pub new_password: String,
}

#[derive(Debug, Serialize)]
pub struct LoginResponse {
    pub success: bool,
    pub token: String,
    pub user: UserInfo,
}

const INVALID_CREDENTIALS_MSG: &str = "Invalid username or password";

/// Handler for POST /api/auth/login
pub async fn login_handler(
    ClientIp(client): ClientIp,
    State(state): State<Arc<AppState>>,
    AppJson(payload): AppJson<LoginRequest>,
) -> Result<Json<LoginResponse>, AppError> {
    // Counted before any verification so that concurrent guesses cannot get past the limit.
    let attempt = state
        .login_limiter
        .begin(client, &payload.username)
        .inspect_err(|_| {
            // The address is operational data; the submitted username is not logged.
            let client = client.map(|ip| ip.to_string());
            warn!(
                client = client.as_deref().unwrap_or("unknown"),
                "Login rate limit reached"
            );
        })?;

    // Over-long inputs are refused without hashing (bounded Argon2 work); the attempt stays counted.
    if !is_plausible_login_password(&payload.password) {
        return Err(AppError::Auth(INVALID_CREDENTIALS_MSG.into()));
    }

    let row = sqlx::query("SELECT id, username, password_hash, role FROM users WHERE username = ?")
        .bind(&payload.username)
        .fetch_optional(&state.db)
        .await?;
    let Some(row) = row else {
        // Same Argon2 work as a wrong password, so the response time does not reveal whether the user exists.
        let dummy_hash = dummy_password_hash().await?;
        verify_password(payload.password, dummy_hash.to_owned()).await?;
        return Err(AppError::Auth(INVALID_CREDENTIALS_MSG.into()));
    };

    let id: i64 = row.get("id");
    let username: String = row.get("username");
    let password_hash: String = row.get("password_hash");
    let role: String = row.get("role");

    let is_valid = verify_password(payload.password, password_hash).await?;
    if !is_valid {
        return Err(AppError::Auth(INVALID_CREDENTIALS_MSG.into()));
    }

    state.login_limiter.succeeded(&attempt);
    let token = generate_jwt(id, &state.jwt_keys)?;

    Ok(Json(LoginResponse {
        success: true,
        token,
        user: UserInfo { id, username, role },
    }))
}

/// Handler for GET /api/auth/me
pub async fn me_handler(AuthUser(user): AuthUser) -> Result<Json<UserInfo>, AppError> {
    Ok(Json(UserInfo {
        id: user.id,
        username: user.username,
        role: user.role.as_str().into(),
    }))
}

/// Handler for GET /api/users - List users (Admin only)
pub async fn list_users_handler(
    AuthUser(user): AuthUser,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<UserListItem>>, AppError> {
    user.require(Permission::ManageUsers)?;

    let rows =
        sqlx::query("SELECT id, username, role, created_at, updated_at FROM users ORDER BY id ASC")
            .fetch_all(&state.db)
            .await?;

    let users = rows
        .into_iter()
        .map(|r| UserListItem {
            id: r.get("id"),
            username: r.get("username"),
            role: r.get("role"),
            created_at: r.get("created_at"),
            updated_at: r.get("updated_at"),
        })
        .collect();

    Ok(Json(users))
}

/// Handler for POST /api/users - Create new user with role (Admin only)
pub async fn create_user_handler(
    AuthUser(user): AuthUser,
    State(state): State<Arc<AppState>>,
    AppJson(payload): AppJson<CreateUserRequest>,
) -> Result<Json<UserListItem>, AppError> {
    user.require(Permission::ManageUsers)?;

    let role = Role::parse(&payload.role.to_lowercase())
        .ok_or_else(|| AppError::BadRequest("Role must be 'admin' or 'editor'".into()))?;

    if payload.username.trim().is_empty() {
        return Err(AppError::BadRequest("Username cannot be empty".into()));
    }

    validate_new_password(&payload.password)?;

    let password_hash = hash_password(payload.password).await?;
    let now = Utc::now().to_rfc3339();

    let res = sqlx::query(
        "INSERT INTO users (username, password_hash, role, created_at, updated_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(payload.username.trim())
    .bind(&password_hash)
    .bind(role.as_str())
    .bind(&now)
    .bind(&now)
    .execute(&state.db)
    .await;

    match res {
        Ok(query_res) => {
            let new_id = query_res.last_insert_rowid();
            info!(username = %payload.username, role = role.as_str(), "New user created");
            Ok(Json(UserListItem {
                id: new_id,
                username: payload.username.trim().to_string(),
                role: role.as_str().into(),
                created_at: now.clone(),
                updated_at: now,
            }))
        }
        Err(sqlx::Error::Database(ref db_err)) if db_err.message().contains("UNIQUE") => Err(
            AppError::BadRequest(format!("Username '{}' is already taken", payload.username)),
        ),
        Err(err) => Err(AppError::Database(err)),
    }
}

/// Handler for PUT /api/users/:id/password - Change user password
pub async fn change_password_handler(
    AuthUser(user): AuthUser,
    Path(target_id): Path<i64>,
    State(state): State<Arc<AppState>>,
    AppJson(payload): AppJson<ChangePasswordRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    let is_self = user.id == target_id;
    if !is_self {
        user.require(Permission::ManageUsers)?;
    }
    validate_new_password(&payload.new_password)?;

    // Everyone, administrators included, must prove they know their current password before changing their own:
    // a stolen session token alone must not be enough to take over the account. Administrators resetting
    // somebody else's password do not need that user's password.
    if is_self {
        let current_pw = payload
            .current_password
            .ok_or_else(|| AppError::BadRequest("Current password is required".into()))?;

        let row = sqlx::query("SELECT password_hash FROM users WHERE id = ?")
            .bind(target_id)
            .fetch_optional(&state.db)
            .await?
            .ok_or_else(|| AppError::NotFound("User not found".into()))?;

        let hash: String = row.get("password_hash");
        let valid = verify_password(current_pw, hash).await?;
        if !valid {
            // 400, not 401: the session is valid, only the submitted form is wrong
            return Err(AppError::BadRequest(
                "Current password does not match".into(),
            ));
        }
    }

    let new_hash = hash_password(payload.new_password).await?;
    let now = Utc::now().to_rfc3339();

    let rows_affected =
        sqlx::query("UPDATE users SET password_hash = ?, updated_at = ? WHERE id = ?")
            .bind(&new_hash)
            .bind(&now)
            .bind(target_id)
            .execute(&state.db)
            .await?
            .rows_affected();

    if rows_affected == 0 {
        return Err(AppError::NotFound("User not found".into()));
    }

    info!(
        target_user_id = target_id,
        "User password updated successfully"
    );
    Ok(Json(
        json!({ "success": true, "message": "Password updated successfully" }),
    ))
}

/// Handler for DELETE /api/users/:id - Delete user (Admin only)
pub async fn delete_user_handler(
    AuthUser(user): AuthUser,
    Path(target_id): Path<i64>,
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, AppError> {
    user.require(Permission::ManageUsers)?;

    if user.id == target_id {
        return Err(AppError::BadRequest(
            "Cannot delete your own administrator account".into(),
        ));
    }

    let rows_affected = sqlx::query("DELETE FROM users WHERE id = ?")
        .bind(target_id)
        .execute(&state.db)
        .await?
        .rows_affected();

    if rows_affected == 0 {
        return Err(AppError::NotFound("User not found".into()));
    }

    info!(target_user_id = target_id, "User deleted successfully");
    Ok(Json(
        json!({ "success": true, "message": "User deleted successfully" }),
    ))
}
