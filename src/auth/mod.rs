pub mod handlers;

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use chrono::{Duration, Utc};
use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use rand_core::OsRng;
use serde::{Deserialize, Serialize};
use tracing::info;

use crate::db::DbPool;
use crate::error::AppError;

/// JWT Claims payload.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Claims {
    pub sub: i64,
    pub username: String,
    pub role: String,
    pub exp: usize,
}

/// Extractor to protect authenticated Axum routes.
#[derive(Debug, Clone)]
pub struct AuthUser(pub Claims);

impl<S> FromRequestParts<S> for AuthUser
where
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let auth_header = parts
            .headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|val| val.to_str().ok())
            .ok_or_else(|| AppError::Auth("Missing Authorization header".into()))?;

        let token = auth_header.strip_prefix("Bearer ").ok_or_else(|| {
            AppError::Auth("Invalid Authorization header format. Expected 'Bearer <token>'".into())
        })?;

        let secret = std::env::var("JWT_SECRET")
            .unwrap_or_else(|_| "gameserver_secret_key_change_in_production".to_string());
        let claims = verify_jwt(token, &secret)?;

        Ok(AuthUser(claims))
    }
}

/// Generates a signed JWT valid for 24 hours.
pub fn generate_jwt(
    user_id: i64,
    username: &str,
    role: &str,
    secret: &str,
) -> Result<String, AppError> {
    let expiration = Utc::now()
        .checked_add_signed(Duration::hours(24))
        .ok_or_else(|| AppError::Internal("Timestamp calculation overflow".into()))?
        .timestamp() as usize;

    let claims = Claims {
        sub: user_id,
        username: username.to_string(),
        role: role.to_string(),
        exp: expiration,
    };

    let token = encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )?;

    Ok(token)
}

/// Decodes and verifies a JWT token.
pub fn verify_jwt(token: &str, secret: &str) -> Result<Claims, AppError> {
    let token_data = decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &Validation::default(),
    )?;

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
            "INSERT INTO users (username, password_hash, role, created_at, updated_at) VALUES (?, ?, 'admin', ?, ?)",
        )
        .bind(&default_username)
        .bind(&password_hash)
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
        let secret = "test_jwt_secret_key_123456789";
        let token = generate_jwt(1, "tester", "admin", secret).unwrap();

        let claims = verify_jwt(&token, secret).unwrap();
        assert_eq!(claims.sub, 1);
        assert_eq!(claims.username, "tester");
        assert_eq!(claims.role, "admin");

        let bad_secret = "invalid_secret_key";
        assert!(verify_jwt(&token, bad_secret).is_err());
    }
}
