use axum::extract::{Path, State};
use axum::Json;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::Row;
use std::sync::Arc;
use tracing::info;

use crate::auth::{generate_jwt, hash_password, verify_password, AuthUser};
use crate::error::AppError;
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

/// Handler for POST /api/auth/login
pub async fn login_handler(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<LoginRequest>,
) -> Result<Json<LoginResponse>, AppError> {
    let row = sqlx::query("SELECT id, username, password_hash, role FROM users WHERE username = ?")
        .bind(&payload.username)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::Auth("Invalid username or password".into()))?;

    let id: i64 = row.get("id");
    let username: String = row.get("username");
    let password_hash: String = row.get("password_hash");
    let role: String = row.get("role");

    let is_valid = verify_password(payload.password, password_hash).await?;
    if !is_valid {
        return Err(AppError::Auth("Invalid username or password".into()));
    }

    let secret = std::env::var("JWT_SECRET")
        .unwrap_or_else(|_| "gameserver_secret_key_change_in_production".to_string());
    let token = generate_jwt(id, &username, &role, &secret)?;

    Ok(Json(LoginResponse {
        success: true,
        token,
        user: UserInfo { id, username, role },
    }))
}

/// Handler for GET /api/auth/me
pub async fn me_handler(auth_user: AuthUser) -> Result<Json<UserInfo>, AppError> {
    Ok(Json(UserInfo {
        id: auth_user.0.sub,
        username: auth_user.0.username,
        role: auth_user.0.role,
    }))
}

/// Handler for GET /api/users - List users (Admin only)
pub async fn list_users_handler(
    auth_user: AuthUser,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<UserListItem>>, AppError> {
    if auth_user.0.role != "admin" {
        return Err(AppError::Auth(
            "Administrator privileges required to list users".into(),
        ));
    }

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
    auth_user: AuthUser,
    State(state): State<Arc<AppState>>,
    Json(payload): Json<CreateUserRequest>,
) -> Result<Json<UserListItem>, AppError> {
    if auth_user.0.role != "admin" {
        return Err(AppError::Auth(
            "Administrator privileges required to create users".into(),
        ));
    }

    let role = payload.role.to_lowercase();
    if role != "admin" && role != "editor" {
        return Err(AppError::BadRequest(
            "Role must be 'admin' or 'editor'".into(),
        ));
    }

    if payload.username.trim().is_empty() {
        return Err(AppError::BadRequest("Username cannot be empty".into()));
    }

    if payload.password.len() < 4 {
        return Err(AppError::BadRequest(
            "Password must be at least 4 characters long".into(),
        ));
    }

    let password_hash = hash_password(payload.password).await?;
    let now = Utc::now().to_rfc3339();

    let res = sqlx::query(
        "INSERT INTO users (username, password_hash, role, created_at, updated_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(payload.username.trim())
    .bind(&password_hash)
    .bind(&role)
    .bind(&now)
    .bind(&now)
    .execute(&state.db)
    .await;

    match res {
        Ok(query_res) => {
            let new_id = query_res.last_insert_rowid();
            info!(username = %payload.username, role = %role, "New user created");
            Ok(Json(UserListItem {
                id: new_id,
                username: payload.username.trim().to_string(),
                role,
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
    auth_user: AuthUser,
    Path(target_id): Path<i64>,
    State(state): State<Arc<AppState>>,
    Json(payload): Json<ChangePasswordRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    let is_self = auth_user.0.sub == target_id;
    let is_admin = auth_user.0.role == "admin";

    if !is_self && !is_admin {
        return Err(AppError::Auth(
            "Cannot change password for other users".into(),
        ));
    }

    if payload.new_password.len() < 4 {
        return Err(AppError::BadRequest(
            "New password must be at least 4 characters long".into(),
        ));
    }

    // If changing own password and not admin, require current password verification
    if is_self && !is_admin {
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
            return Err(AppError::Auth("Current password does not match".into()));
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
    auth_user: AuthUser,
    Path(target_id): Path<i64>,
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, AppError> {
    if auth_user.0.role != "admin" {
        return Err(AppError::Auth(
            "Administrator privileges required to delete users".into(),
        ));
    }

    if auth_user.0.sub == target_id {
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
