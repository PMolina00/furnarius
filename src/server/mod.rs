use axum::extract::State;
use axum::http::{header, HeaderValue, StatusCode};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use rust_embed::RustEmbed;
use serde_json::json;
use std::sync::Arc;

use crate::arch::HostArch;
use crate::auth::handlers::{
    change_password_handler, create_user_handler, delete_user_handler, list_users_handler,
    login_handler, me_handler,
};
use crate::auth::rate_limit::LoginLimiter;
use crate::auth::ticket::ConsoleTickets;
use crate::auth::{AuthUser, JwtKeys, Permission};
use crate::db::DbPool;
use crate::docker::DockerManager;
use crate::error::AppError;
use crate::server::health::HEALTH_CHECK_TIMEOUT;
use crate::servers::handlers::{
    create_server_handler, delete_server_handler, get_server_handler, list_servers_handler,
    restart_server_handler, start_server_handler, stop_server_handler,
    update_server_resources_handler,
};
use crate::templates::handlers::{
    get_template_handler, list_templates_handler, reload_templates_handler,
};
use crate::templates::TemplateManager;
use crate::ws::handlers::{issue_console_ticket_handler, server_console_ws_handler};

pub use health::HealthCache;

/// Embedded Preact frontend assets compiled into the binary.
#[derive(RustEmbed)]
#[folder = "ui/dist"]
pub struct EmbeddedAssets;

/// Global application state shared across Axum routes.
#[derive(Clone)]
pub struct AppState {
    pub docker: DockerManager,
    pub arch: HostArch,
    pub db: DbPool,
    pub templates: TemplateManager,
    pub jwt_keys: JwtKeys,
    /// Unredeemed console WebSocket tickets.
    pub console_tickets: ConsoleTickets,
    /// Failed-login counters per client address and account.
    pub login_limiter: LoginLimiter,
    /// Short-lived result of the public health endpoint's Docker check.
    pub health: HealthCache,
}

/// Builds the Axum router with API endpoints and embedded SPA fallback.
pub fn create_router(state: Arc<AppState>) -> Router {
    Router::new()
        // Health & System Info
        .route("/api/health", get(health_check_handler))
        .route("/api/system", get(system_info_handler))
        // Authentication Endpoints
        .route("/api/auth/login", post(login_handler))
        .route("/api/auth/me", get(me_handler))
        // User Management Endpoints
        .route(
            "/api/users",
            get(list_users_handler).post(create_user_handler),
        )
        .route("/api/users/{id}/password", put(change_password_handler))
        .route("/api/users/{id}", delete(delete_user_handler))
        // Game Templates Endpoints
        .route("/api/templates", get(list_templates_handler))
        .route("/api/templates/{id}", get(get_template_handler))
        .route("/api/templates/reload", post(reload_templates_handler))
        // Game Server Lifecycle Endpoints
        .route(
            "/api/servers",
            get(list_servers_handler).post(create_server_handler),
        )
        .route(
            "/api/servers/{uuid}",
            get(get_server_handler)
                .patch(update_server_resources_handler)
                .delete(delete_server_handler),
        )
        .route("/api/servers/{uuid}/start", post(start_server_handler))
        .route("/api/servers/{uuid}/stop", post(stop_server_handler))
        .route("/api/servers/{uuid}/restart", post(restart_server_handler))
        .route(
            "/api/servers/{uuid}/console/ticket",
            post(issue_console_ticket_handler),
        )
        // Real-Time Console WebSockets
        .route(
            "/api/ws/servers/{uuid}/console",
            get(server_console_ws_handler),
        )
        // Frontend SPA Fallback
        .fallback(static_file_or_spa_handler)
        .with_state(state)
        .layer(middleware::from_fn(security_headers::security_headers))
}

/// Public liveness endpoint: reports only whether the daemon can reach Docker.
async fn health_check_handler(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    // Public endpoint: only liveness, nothing about the host or Docker (details are behind auth in /api/system).
    let status = if state
        .health
        .docker_reachable(&state.docker, HEALTH_CHECK_TIMEOUT)
        .await
    {
        "healthy"
    } else {
        "degraded"
    };
    Json(json!({ "status": status }))
}

/// System info handler providing architecture telemetry and Docker daemon details.
async fn system_info_handler(
    AuthUser(user): AuthUser,
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, AppError> {
    user.require(Permission::ViewSystem)?;

    let docker_info = match state.docker.check_health().await {
        Ok(v) => json!({
            "connected": true,
            "version": v.version.unwrap_or_default(),
            "api_version": v.api_version.unwrap_or_default(),
            "os": v.os.unwrap_or_default(),
            "arch": v.arch.unwrap_or_default(),
        }),
        Err(err) => json!({
            "connected": false,
            "error": format!("{err}"),
        }),
    };

    Ok(Json(json!({
        "host_arch": state.arch.as_str(),
        "x86_emulation_supported": state.arch.requires_x86_emulation(),
        "kernel_arch": std::env::consts::ARCH,
        "os": std::env::consts::OS,
        "docker": docker_info,
    })))
}

/// Serves static assets directly from the embedded binary with SPA fallback for client routing.
async fn static_file_or_spa_handler(uri: axum::http::Uri) -> Response {
    // Unknown API paths must not be answered with the SPA's HTML and a 200.
    if security_headers::is_api_path(uri.path()) {
        return AppError::NotFound("Unknown API endpoint".into()).into_response();
    }
    let raw_path = uri.path().trim_start_matches('/');
    let path = if raw_path.is_empty() {
        "index.html"
    } else {
        raw_path
    };

    match EmbeddedAssets::get(path) {
        Some(file) => {
            let mime = mime_guess::from_path(path).first_or_octet_stream();
            let content_type = if mime == mime_guess::mime::TEXT_HTML {
                HeaderValue::from_static("text/html; charset=utf-8")
            } else {
                HeaderValue::from_str(mime.as_ref())
                    .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"))
            };

            (
                StatusCode::OK,
                [(header::CONTENT_TYPE, content_type)],
                file.data,
            )
                .into_response()
        }
        None => {
            // Client-side SPA routing fallback: serve index.html for unmatched browser paths
            match EmbeddedAssets::get("index.html") {
                Some(index_file) => (
                    StatusCode::OK,
                    [(
                        header::CONTENT_TYPE,
                        HeaderValue::from_static("text/html; charset=utf-8"),
                    )],
                    index_file.data,
                )
                    .into_response(),
                None => (StatusCode::NOT_FOUND, "Embedded UI index.html not found").into_response(),
            }
        }
    }
}

mod health;
mod security_headers;

#[cfg(test)]
mod authz_tests;
#[cfg(test)]
mod console_ticket_tests;
#[cfg(test)]
mod delete_tests;
#[cfg(test)]
mod headers_tests;
#[cfg(test)]
mod login_tests;
#[cfg(test)]
mod port_tests;
#[cfg(test)]
mod resources_tests;
#[cfg(test)]
mod secret_env_tests;
#[cfg(test)]
mod server_action_tests;
#[cfg(test)]
mod status_tests;
#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod tests;
