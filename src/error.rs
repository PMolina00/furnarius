use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use thiserror::Error;

/// Centralized domain errors for the Hornero.
/// Strict rule: No panics (zero .unwrap() / .expect() in production paths).
#[derive(Debug, Error)]
pub enum AppError {
    #[error("Docker API error: {0}")]
    Docker(#[from] bollard::errors::Error),

    #[error("Database error: {0}")]
    Database(#[from] sqlx::Error),

    #[error("Authentication error: {0}")]
    Auth(String),

    #[error("Forbidden: {0}")]
    Forbidden(String),

    #[error("JWT error: {0}")]
    Jwt(#[from] jsonwebtoken::errors::Error),

    #[error("Resource not found: {0}")]
    NotFound(String),

    #[error("Bad request: {0}")]
    BadRequest(String),

    #[error("Conflict: {0}")]
    Conflict(String),

    #[error("Too many requests: {message}")]
    TooManyRequests {
        message: String,
        /// Seconds the client should wait, sent as `Retry-After` when known.
        retry_after_secs: Option<u64>,
    },

    #[error("Template parsing error: {0}")]
    Template(#[from] serde_yaml::Error),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Failed to parse address: {0}")]
    AddrParse(#[from] std::net::AddrParseError),

    #[allow(dead_code)]
    #[error("System architecture unsupported: {0}")]
    UnsupportedArch(String),

    #[error("Configuration error: {0}")]
    Config(String),

    #[error("Internal server error: {0}")]
    Internal(String),
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let retry_after = match self {
            AppError::TooManyRequests {
                retry_after_secs: Some(secs),
                ..
            } => Some(HeaderValue::from(secs)),
            _ => None,
        };

        let (status, error_message) = match self {
            AppError::Auth(ref msg) => (StatusCode::UNAUTHORIZED, msg.clone()),
            AppError::Forbidden(ref msg) => (StatusCode::FORBIDDEN, msg.clone()),
            AppError::Jwt(ref err) => (StatusCode::UNAUTHORIZED, format!("Invalid token: {err}")),
            AppError::NotFound(ref msg) => (StatusCode::NOT_FOUND, msg.clone()),
            AppError::BadRequest(ref msg) => (StatusCode::BAD_REQUEST, msg.clone()),
            AppError::Conflict(ref msg) => (StatusCode::CONFLICT, msg.clone()),
            AppError::TooManyRequests { ref message, .. } => {
                (StatusCode::TOO_MANY_REQUESTS, message.clone())
            }
            AppError::Docker(ref err) => (StatusCode::BAD_GATEWAY, format!("Docker Error: {err}")),
            AppError::Database(ref err) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Database Error: {err}"),
            ),
            AppError::Template(ref err) => (
                StatusCode::BAD_REQUEST,
                format!("Template Parse Error: {err}"),
            ),
            AppError::UnsupportedArch(ref msg) => (StatusCode::NOT_IMPLEMENTED, msg.clone()),
            AppError::Io(ref err) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("I/O Error: {err}"),
            ),
            AppError::AddrParse(ref err) => {
                (StatusCode::BAD_REQUEST, format!("Invalid Address: {err}"))
            }
            AppError::Internal(ref msg) => (StatusCode::INTERNAL_SERVER_ERROR, msg.clone()),
            // Generic on purpose: configuration details belong in the operator's logs, not in HTTP bodies.
            AppError::Config(_) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Server configuration error".to_string(),
            ),
        };

        let body = serde_json::json!({
            "success": false,
            "error": error_message
        });

        let mut response = (status, axum::Json(body)).into_response();
        if let Some(value) = retry_after {
            response.headers_mut().insert(header::RETRY_AFTER, value);
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn status_and_body(error: AppError) -> (StatusCode, serde_json::Value) {
        let response = error.into_response();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        (status, serde_json::from_slice(&bytes).unwrap())
    }

    #[tokio::test]
    async fn forbidden_maps_to_403_with_standard_body() {
        let (status, body) = status_and_body(AppError::Forbidden("x".into())).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body, serde_json::json!({ "success": false, "error": "x" }));
    }

    #[tokio::test]
    async fn conflict_maps_to_409_with_standard_body() {
        let (status, body) = status_and_body(AppError::Conflict("x".into())).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body, serde_json::json!({ "success": false, "error": "x" }));
    }

    #[tokio::test]
    async fn too_many_requests_maps_to_429_with_standard_body() {
        let error = AppError::TooManyRequests {
            message: "x".into(),
            retry_after_secs: None,
        };
        assert!(error
            .into_response()
            .headers()
            .get(header::RETRY_AFTER)
            .is_none());

        let (status, body) = status_and_body(AppError::TooManyRequests {
            message: "x".into(),
            retry_after_secs: None,
        })
        .await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(body, serde_json::json!({ "success": false, "error": "x" }));
    }

    #[tokio::test]
    async fn too_many_requests_sends_retry_after_when_known() {
        let error = AppError::TooManyRequests {
            message: "x".into(),
            retry_after_secs: Some(42),
        };
        let response = error.into_response();
        assert_eq!(
            response.headers().get(header::RETRY_AFTER),
            Some(&HeaderValue::from_static("42"))
        );

        let (status, body) = status_and_body(AppError::TooManyRequests {
            message: "x".into(),
            retry_after_secs: Some(42),
        })
        .await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(body, serde_json::json!({ "success": false, "error": "x" }));
    }

    #[tokio::test]
    async fn retry_after_is_only_sent_for_too_many_requests() {
        let response = AppError::Auth("x".into()).into_response();
        assert!(response.headers().get(header::RETRY_AFTER).is_none());
    }
}
