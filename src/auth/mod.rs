pub mod handlers;
pub mod roles;
pub mod secret;
pub mod ticket;

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use chrono::{Duration, Utc};
use jsonwebtoken::{decode, encode, Header, Validation};
use rand_core::OsRng;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use std::sync::Arc;
use tracing::{info, warn};

use crate::db::DbPool;
use crate::error::AppError;
use crate::server::AppState;

pub use roles::{Permission, Role};
pub use secret::JwtKeys;

/// JWT Claims payload. The token only proves who the caller is; username and role are read from the
/// database on every request so that deleting or demoting a user takes effect immediately.
/// Tokens issued before this shape still decode (unknown fields are ignored) and their extra claims are never read.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Claims {
    pub sub: i64,
    pub exp: usize,
}

/// Caller identity and role, always read from the database (the token only proves `sub`).
#[derive(Debug, Clone)]
pub struct CurrentUser {
    pub id: i64,
    pub username: String,
    pub role: Role,
}

impl CurrentUser {
    /// Fails with 403 when the caller's role does not grant `permission`.
    pub fn require(&self, permission: Permission) -> Result<(), AppError> {
        if self.role.allows(permission) {
            Ok(())
        } else {
            Err(AppError::Forbidden("Insufficient permissions".into()))
        }
    }
}

/// Extractor to protect authenticated Axum routes.
#[derive(Debug, Clone)]
pub struct AuthUser(pub CurrentUser);

impl FromRequestParts<Arc<AppState>> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let auth_header = parts
            .headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|val| val.to_str().ok())
            .ok_or_else(|| AppError::Auth("Missing Authorization header".into()))?;

        let token = auth_header.strip_prefix("Bearer ").ok_or_else(|| {
            AppError::Auth("Invalid Authorization header format. Expected 'Bearer <token>'".into())
        })?;

        authenticate_token(token, state).await.map(AuthUser)
    }
}

/// Verifies the token and resolves the caller from the database.
pub async fn authenticate_token(token: &str, state: &AppState) -> Result<CurrentUser, AppError> {
    let claims = verify_jwt(token, &state.jwt_keys)?;
    load_current_user(&state.db, claims.sub).await
}

/// Loads the caller's current username and role (primary-key lookup, one per request).
/// A missing row means the account was deleted after the token was issued, so the session is no longer valid.
pub async fn load_current_user(db: &DbPool, user_id: i64) -> Result<CurrentUser, AppError> {
    let row = sqlx::query("SELECT username, role FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| AppError::Auth("Session is no longer valid".into()))?;

    let username: String = row.try_get("username")?;
    let stored_role: String = row.try_get("role")?;

    let role = Role::parse(&stored_role).ok_or_else(|| {
        warn!(user_id, "User has an unrecognized role; access denied");
        AppError::Forbidden("Account role is not recognized".into())
    })?;

    Ok(CurrentUser {
        id: user_id,
        username,
        role,
    })
}

/// Generates a signed JWT valid for 24 hours.
pub fn generate_jwt(user_id: i64, keys: &JwtKeys) -> Result<String, AppError> {
    let expiration = Utc::now()
        .checked_add_signed(Duration::hours(24))
        .ok_or_else(|| AppError::Internal("Timestamp calculation overflow".into()))?
        .timestamp() as usize;

    let claims = Claims {
        sub: user_id,
        exp: expiration,
    };

    let token = encode(&Header::default(), &claims, keys.encoding_key())?;

    Ok(token)
}

/// Decodes and verifies a JWT token.
pub fn verify_jwt(token: &str, keys: &JwtKeys) -> Result<Claims, AppError> {
    let token_data = decode::<Claims>(token, keys.decoding_key(), &Validation::default())?;

    Ok(token_data.claims)
}

/// Hashes a password using Argon2 on a blocking worker thread (Rule 2.1: Non-blocking async).
pub async fn hash_password(password: String) -> Result<String, AppError> {
    tokio::task::spawn_blocking(move || {
        let salt = SaltString::generate(&mut OsRng);
        let argon2 = Argon2::default();
        argon2
            .hash_password(password.as_bytes(), &salt)
            .map(|hash| hash.to_string())
            .map_err(|e| AppError::Internal(format!("Failed to hash password: {e}")))
    })
    .await
    .map_err(|e| AppError::Internal(format!("Spawn blocking error: {e}")))?
}

/// Verifies a password against an Argon2 hash on a blocking worker thread.
pub async fn verify_password(password: String, hash: String) -> Result<bool, AppError> {
    tokio::task::spawn_blocking(move || {
        let parsed_hash = match PasswordHash::new(&hash) {
            Ok(h) => h,
            Err(_) => return Ok(false),
        };

        Ok(Argon2::default()
            .verify_password(password.as_bytes(), &parsed_hash)
            .is_ok())
    })
    .await
    .map_err(|e| AppError::Internal(format!("Spawn blocking error: {e}")))?
}

/// Ensures at least one administrator account exists in the database.
pub async fn ensure_admin_user(pool: &DbPool) -> Result<(), AppError> {
    let user_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(pool)
        .await?;

    if user_count == 0 {
        let default_username = "admin".to_string();
        let default_password = std::env::var("ADMIN_PASSWORD").unwrap_or_else(|_| {
            let rand_suffix = &uuid::Uuid::new_v4().simple().to_string()[..12];
            format!("gs-{rand_suffix}")
        });

        let password_hash = hash_password(default_password.clone()).await?;
        let now = Utc::now().to_rfc3339();

        sqlx::query(
            "INSERT INTO users (username, password_hash, role, created_at, updated_at) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(&default_username)
        .bind(&password_hash)
        .bind(Role::Admin.as_str())
        .bind(&now)
        .bind(&now)
        .execute(pool)
        .await?;

        // Prominently output the one-time initial password in the console
        println!("\n{}", "=".repeat(76));
        println!(" [!] PRIMER INICIO DETECTADO - CONFIGURACIÓN INICIAL DE ADMINISTRADOR");
        println!(" [!] Se ha autogenerado una cuenta de administrador de uso inicial:");
        println!(" [!] Usuario:     {}", default_username);
        println!(" [!] Contraseña:  {}", default_password);
        println!(" [!] Ingrese a http://localhost:8080 e inicie sesión.");
        println!(" [!] Se recomienda cambiar esta contraseña en el menú de usuario.");
        println!("{}\n", "=".repeat(76));

        // Save a backup note in data/initial_credentials.txt for headless/daemon runs
        // Only if not running with custom test database
        let is_custom_db = std::env::var("DATABASE_URL")
            .map(|url| url != "sqlite:data/hornero.db")
            .unwrap_or(false);

        if !is_custom_db {
            let _ = tokio::fs::create_dir_all("data").await;
            let creds_file = format!(
                "Hornero Initial Administrator Credentials\nUsername: {}\nPassword: {}\nGenerated: {}\n",
                default_username, default_password, now
            );
            let _ = tokio::fs::write("data/initial_credentials.txt", creds_file).await;
        }

        info!(
            username = %default_username,
            "Initial administrator account created with one-time credentials"
        );
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_password_hashing_and_verification() {
        let password = "super_secure_password_123".to_string();
        let hash = hash_password(password.clone()).await.unwrap();

        assert!(!hash.is_empty());
        assert!(verify_password(password, hash.clone()).await.unwrap());
        assert!(!verify_password("wrong_password".to_string(), hash)
            .await
            .unwrap());
    }

    #[test]
    fn test_jwt_generation_and_validation() {
        let secret = JwtKeys::from_secret(b"test_jwt_secret_key_123456789_abcdef");
        let token = generate_jwt(1, &secret).unwrap();

        let claims = verify_jwt(&token, &secret).unwrap();
        assert_eq!(claims.sub, 1);

        let bad_secret = JwtKeys::from_secret(b"invalid_secret_key_invalid_secret_key");
        assert!(verify_jwt(&token, &bad_secret).is_err());
    }

    fn user_with(role: Role) -> CurrentUser {
        CurrentUser {
            id: 7,
            username: "someone".into(),
            role,
        }
    }

    #[test]
    fn require_allows_granted_and_forbids_denied_permissions() {
        assert!(user_with(Role::Editor)
            .require(Permission::OperateServer)
            .is_ok());
        assert!(user_with(Role::Admin)
            .require(Permission::DeleteServer)
            .is_ok());

        for denied in [
            Permission::DeleteServer,
            Permission::ReloadTemplates,
            Permission::ManageUsers,
        ] {
            let result = user_with(Role::Editor).require(denied);
            assert!(
                matches!(result, Err(AppError::Forbidden(_))),
                "editor / {denied:?} must be Forbidden, got {result:?}"
            );
        }
    }

    /// The token must carry identity only; role and username come from the database on every request.
    #[test]
    fn generated_token_carries_only_subject_and_expiry() {
        let keys = JwtKeys::from_secret(b"test_jwt_secret_key_123456789_abcdef");
        let token = generate_jwt(42, &keys).unwrap();

        let payload =
            decode::<serde_json::Value>(&token, keys.decoding_key(), &Validation::default())
                .unwrap()
                .claims;
        assert_eq!(payload["sub"], serde_json::json!(42));
        assert!(payload["exp"].is_u64(), "exp missing: {payload}");
        assert!(payload.get("role").is_none(), "role leaked: {payload}");
        assert!(
            payload.get("username").is_none(),
            "username leaked: {payload}"
        );
    }
}
