use axum::extract::rejection::JsonRejection;
use axum::extract::FromRequest;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use thiserror::Error;
use uuid::Uuid;

/// Centralized domain errors for the Furnarius.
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

    /// Wrong command line; the CLI reports it on stderr and exits with status 2.
    #[error("{0}")]
    Usage(String),

    /// A request body the JSON extractor refused (syntax error, wrong content type, missing field...).
    #[error("Invalid request body: {message}")]
    InvalidBody { status: StatusCode, message: String },

    #[error("Too many requests: {message}")]
    TooManyRequests {
        message: String,
        /// Seconds the client should wait, sent as `Retry-After` when known.
        retry_after_secs: Option<u64>,
    },

    #[error("Timeout: {0}")]
    GatewayTimeout(String),

    #[error("Template parsing error: {0}")]
    Template(#[from] serde_saphyr::Error),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Failed to parse address: {0}")]
    AddrParse(#[from] std::net::AddrParseError),

    #[error("Configuration error: {0}")]
    Config(String),

    #[error("Internal server error: {0}")]
    Internal(String),
}

impl AppError {
    fn status_code(&self) -> StatusCode {
        match self {
            AppError::Auth(_) | AppError::Jwt(_) => StatusCode::UNAUTHORIZED,
            AppError::Forbidden(_) => StatusCode::FORBIDDEN,
            AppError::NotFound(_) => StatusCode::NOT_FOUND,
            AppError::BadRequest(_)
            | AppError::Usage(_)
            | AppError::Template(_)
            | AppError::AddrParse(_) => StatusCode::BAD_REQUEST,
            AppError::Conflict(_) => StatusCode::CONFLICT,
            AppError::InvalidBody { status, .. } => *status,
            AppError::TooManyRequests { .. } => StatusCode::TOO_MANY_REQUESTS,
            AppError::Docker(_) => StatusCode::BAD_GATEWAY,
            AppError::GatewayTimeout(_) => StatusCode::GATEWAY_TIMEOUT,
            AppError::Database(_)
            | AppError::Io(_)
            | AppError::Config(_)
            | AppError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// Generic message for errors whose details (socket paths, SQL, file paths, configuration) must stay in the
    /// operator's logs. `None` for errors whose message is meant for the client.
    fn internal_error_message(&self, reference: Uuid) -> Option<String> {
        match self {
            AppError::Docker(_) => Some(format!(
                "The Docker engine could not complete the operation (reference {reference})"
            )),
            AppError::Database(_) | AppError::Io(_) | AppError::Internal(_) => {
                Some(format!("Internal server error (reference {reference})"))
            }
            AppError::Config(_) => Some(format!(
                "Server configuration error (reference {reference})"
            )),
            _ => None,
        }
    }

    /// Message for errors that are safe to show as they are (`internal_error_message` handles the others).
    fn client_message(&self) -> String {
        match self {
            AppError::Auth(msg)
            | AppError::Forbidden(msg)
            | AppError::NotFound(msg)
            | AppError::BadRequest(msg)
            | AppError::Usage(msg)
            | AppError::Conflict(msg)
            // Not in the generic 5xx list: the message names the image and the limit, no internal detail.
            | AppError::GatewayTimeout(msg) => msg.clone(),
            AppError::TooManyRequests { message, .. } | AppError::InvalidBody { message, .. } => {
                message.clone()
            }
            // The library's error variant names (`InvalidToken`, `ExpiredSignature`...) are internal detail.
            AppError::Jwt(_) => "Invalid or expired token".to_string(),
            AppError::Template(err) => format!("Template Parse Error: {err}"),
            AppError::AddrParse(err) => format!("Invalid Address: {err}"),
            AppError::Docker(_)
            | AppError::Database(_)
            | AppError::Io(_)
            | AppError::Config(_)
            | AppError::Internal(_) => "Internal server error".to_string(),
        }
    }
}

impl From<JsonRejection> for AppError {
    fn from(rejection: JsonRejection) -> Self {
        AppError::InvalidBody {
            status: rejection.status(),
            message: rejection.body_text(),
        }
    }
}

/// `axum::Json` for request bodies, but a malformed body is answered with the standard error envelope
/// (`{"success": false, "error": ...}`) instead of axum's plain-text rejection.
#[derive(FromRequest)]
#[from_request(via(axum::Json), rejection(AppError))]
pub struct AppJson<T>(pub T);

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let retry_after = match self {
            AppError::TooManyRequests {
                retry_after_secs: Some(secs),
                ..
            } => Some(HeaderValue::from(secs)),
            _ => None,
        };

        let reference = Uuid::new_v4();
        let error_message = match self.internal_error_message(reference) {
            Some(generic) => {
                // The client only gets the reference to quote when reporting the problem.
                tracing::error!(reference = %reference, error = %self, "Request failed");
                generic
            }
            None => self.client_message(),
        };

        let body = serde_json::json!({
            "success": false,
            "error": error_message
        });

        let mut response = (self.status_code(), axum::Json(body)).into_response();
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
    async fn gateway_timeout_maps_to_504_and_keeps_its_message() {
        let (status, body) = status_and_body(AppError::GatewayTimeout("x".into())).await;
        assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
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

    fn error_text(body: &serde_json::Value) -> &str {
        body["error"].as_str().unwrap()
    }

    /// The UUID quoted in a message ending in `(reference <uuid>)`.
    fn reference_in(message: &str) -> Uuid {
        let (_, rest) = message.split_once("(reference ").unwrap();
        Uuid::parse_str(rest.strip_suffix(')').unwrap()).unwrap()
    }

    #[tokio::test]
    async fn internal_errors_hide_their_detail_and_quote_a_reference() {
        let (status, body) =
            status_and_body(AppError::Internal("secret path /var/lib/x".into())).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        let message = error_text(&body);
        assert!(message.starts_with("Internal server error (reference "));
        assert!(!message.contains("/var/lib/x"), "{message}");
        reference_in(message);
    }

    #[tokio::test]
    async fn docker_errors_hide_their_detail() {
        let detail =
            std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "docker.sock detail");
        let (status, body) = status_and_body(AppError::Docker(detail.into())).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        let message = error_text(&body);
        assert!(
            message.starts_with("The Docker engine could not complete the operation (reference ")
        );
        assert!(!message.contains("docker.sock detail"), "{message}");
        reference_in(message);
    }

    #[tokio::test]
    async fn database_io_and_config_errors_are_generic() {
        let cases = [
            (
                AppError::Database(sqlx::Error::RowNotFound),
                "Internal server error (reference ",
                "no rows",
            ),
            (
                AppError::Io(std::io::Error::other("/etc/passwd")),
                "Internal server error (reference ",
                "/etc/passwd",
            ),
            (
                AppError::Config("hidden-setting".into()),
                "Server configuration error (reference ",
                "hidden-setting",
            ),
        ];
        for (error, prefix, detail) in cases {
            let (status, body) = status_and_body(error).await;
            assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
            let message = error_text(&body);
            assert!(message.starts_with(prefix), "{message}");
            assert!(!message.contains(detail), "{message}");
            reference_in(message);
        }
    }

    #[tokio::test]
    async fn every_failure_gets_its_own_reference_and_client_errors_keep_their_message() {
        let (_, first) = status_and_body(AppError::Internal("x".into())).await;
        let (_, second) = status_and_body(AppError::Internal("x".into())).await;
        assert_ne!(
            reference_in(error_text(&first)),
            reference_in(error_text(&second))
        );

        let client_errors = [
            AppError::BadRequest("keep me".into()),
            AppError::NotFound("keep me".into()),
            AppError::Conflict("keep me".into()),
            AppError::Forbidden("keep me".into()),
            AppError::Auth("keep me".into()),
            AppError::TooManyRequests {
                message: "keep me".into(),
                retry_after_secs: Some(1),
            },
        ];
        for error in client_errors {
            let (_, body) = status_and_body(error).await;
            assert_eq!(error_text(&body), "keep me");
        }
    }

    #[tokio::test]
    async fn invalid_token_message_does_not_name_the_library_error() {
        let jwt_error: jsonwebtoken::errors::Error =
            jsonwebtoken::errors::ErrorKind::InvalidToken.into();
        let (status, body) = status_and_body(AppError::Jwt(jwt_error)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(error_text(&body), "Invalid or expired token");
    }

    #[tokio::test]
    async fn malformed_json_body_gets_the_standard_envelope() {
        use axum::body::Body;
        use axum::http::Request;
        use axum::routing::post;
        use tower::ServiceExt;

        async fn echo(AppJson(value): AppJson<serde_json::Value>) -> axum::Json<serde_json::Value> {
            axum::Json(value)
        }
        let app = axum::Router::new().route("/", post(echo));
        let request = Request::post("/")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{not json"))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            response.headers().get(header::CONTENT_TYPE),
            Some(&HeaderValue::from_static("application/json"))
        );
        let bytes = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["success"], false);
        assert!(error_text(&body).contains("JSON"), "{body}");
    }

    #[tokio::test]
    async fn template_parse_error_is_a_400_with_a_prefixed_message() {
        let parse_error =
            crate::templates::model::GameTemplate::from_yaml("id: [unclosed").unwrap_err();
        let (status, body) = status_and_body(AppError::from(parse_error)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body.to_string().contains("Template Parse Error:"), "{body}");
    }
}
