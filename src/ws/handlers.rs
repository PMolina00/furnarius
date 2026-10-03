use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::response::IntoResponse;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::interval;
use tracing::{error, info, warn};

use crate::auth::{authenticate_token, CurrentUser, Permission};
use crate::error::AppError;
use crate::server::AppState;

#[derive(Debug, Deserialize)]
pub struct WsAuthQuery {
    pub token: Option<String>,
}

/// Upgrades HTTP request to bidirectional WebSocket for live console and metrics streaming.
pub async fn server_console_ws_handler(
    ws: WebSocketUpgrade,
    Path(uuid): Path<String>,
    Query(query): Query<WsAuthQuery>,
    State(state): State<Arc<AppState>>,
) -> Result<impl IntoResponse, AppError> {
    let user = authorize_console(&state, query.token.as_deref()).await?;
    info!(user = %user.username, uuid = %uuid, "Authenticated WebSocket console session");

    // Fetch server container ID from database
    let (container_id,): (Option<String>,) =
        sqlx::query_as("SELECT container_id FROM servers WHERE uuid = ?")
            .bind(&uuid)
            .fetch_optional(&state.db)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("Server '{uuid}' not found")))?;

    let cid = container_id
        .ok_or_else(|| AppError::BadRequest("Server has no allocated container".into()))?;

    Ok(ws.on_upgrade(move |socket| handle_console_socket(socket, cid, uuid, state)))
}

/// Authenticates the console caller from the query token and checks the console permission.
/// Browsers cannot set an Authorization header on a WebSocket handshake, hence the query parameter.
async fn authorize_console(state: &AppState, token: Option<&str>) -> Result<CurrentUser, AppError> {
    let token = token.ok_or_else(|| {
        AppError::Auth("Missing token query parameter for WebSocket authentication".into())
    })?;
    let user = authenticate_token(token, state).await?;
    user.require(Permission::UseConsole)?;
    Ok(user)
}

/// Manages bidirectional WebSocket event loop with Ping/Pong heartbeats and binary log streaming.
async fn handle_console_socket(
    socket: WebSocket,
    container_id: String,
    uuid: String,
    state: Arc<AppState>,
) {
    let (mut sender, mut receiver) = socket.split();

    // Attach to real-time Docker logs stream
    let log_stream = state.docker.stream_logs(&container_id);
    let mut pinned_logs = Box::pin(log_stream);

    // Rule 4.1: Heartbeat mechanism (Ping/Pong every 15s)
    let mut ping_interval = interval(Duration::from_secs(15));

    info!(uuid = %uuid, container = %container_id, "Live console streaming session started");

    loop {
        tokio::select! {
            // Heartbeat tick
            _ = ping_interval.tick() => {
                if let Err(err) = sender.send(Message::Ping(vec![1, 2, 3, 4].into())).await {
                    warn!(error = %err, "WebSocket client dropped connection during ping");
                    break;
                }
            }

            // Incoming container stdout/stderr logs
            Some(log_chunk) = pinned_logs.next() => {
                match log_chunk {
                    Ok(output) => {
                        // Rule 4.2: Transmit raw binary chunks (Bytes) to avoid JSON string overhead
                        let bytes = output.into_bytes();
                        if let Err(err) = sender.send(Message::Binary(bytes)).await {
                            warn!(error = %err, "WebSocket failed to deliver binary log chunk to client");
                            break;
                        }
                    }
                    Err(err) => {
                        warn!(error = %err, "Log stream encountered error");
                        break;
                    }
                }
            }

            // Incoming client message (stdin command or close frame)
            client_msg = receiver.next() => {
                match client_msg {
                    Some(Ok(Message::Text(cmd))) => {
                        info!(uuid = %uuid, cmd = %cmd.trim(), "Received stdin command from console client");
                        // In future phase, forward directly into container stdin pipe
                    }
                    Some(Ok(Message::Binary(bin_cmd))) => {
                        if let Ok(text) = std::str::from_utf8(&bin_cmd) {
                            info!(uuid = %uuid, cmd = %text.trim(), "Received binary stdin command from console client");
                        }
                    }
                    Some(Ok(Message::Pong(_))) => {
                        // Healthy heartbeat response received from client
                    }
                    Some(Ok(Message::Close(_))) => {
                        info!(uuid = %uuid, "Client gracefully closed WebSocket console session");
                        break;
                    }
                    Some(Err(err)) => {
                        error!(error = %err, "WebSocket communication error");
                        break;
                    }
                    None => {
                        // Stream finished
                        break;
                    }
                    _ => {}
                }
            }
        }
    }

    info!(uuid = %uuid, "Live console streaming session terminated cleanly");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::generate_jwt;
    use crate::server::test_support::{insert_user, test_state};

    #[tokio::test]
    async fn console_requires_a_token() {
        let (state, _dir) = test_state().await;
        let result = authorize_console(&state, None).await;
        assert!(matches!(result, Err(AppError::Auth(_))), "{result:?}");
    }

    #[tokio::test]
    async fn console_rejects_an_invalid_token() {
        let (state, _dir) = test_state().await;
        let result = authorize_console(&state, Some("not-a-jwt")).await;
        assert!(
            matches!(result, Err(AppError::Jwt(_) | AppError::Auth(_))),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn console_rejects_a_deleted_user() {
        let (state, _dir) = test_state().await;
        let id = insert_user(&state.db, "gone", "editor").await;
        let token = generate_jwt(id, &state.jwt_keys).unwrap();
        sqlx::query("DELETE FROM users WHERE id = ?")
            .bind(id)
            .execute(&state.db)
            .await
            .unwrap();

        let result = authorize_console(&state, Some(&token)).await;
        assert!(matches!(result, Err(AppError::Auth(_))), "{result:?}");
    }

    #[tokio::test]
    async fn console_allows_editor_and_admin_with_their_database_username() {
        let (state, _dir) = test_state().await;
        for (username, role) in [("ed", "editor"), ("ad", "admin")] {
            let id = insert_user(&state.db, username, role).await;
            let token = generate_jwt(id, &state.jwt_keys).unwrap();

            let user = authorize_console(&state, Some(&token)).await.unwrap();
            assert_eq!(user.id, id);
            assert_eq!(user.username, username);
            assert_eq!(user.role.as_str(), role);
        }
    }

    #[tokio::test]
    async fn console_forbids_an_unknown_role() {
        let (state, _dir) = test_state().await;
        let id = insert_user(&state.db, "odd", "superuser").await;
        let token = generate_jwt(id, &state.jwt_keys).unwrap();

        let result = authorize_console(&state, Some(&token)).await;
        assert!(matches!(result, Err(AppError::Forbidden(_))), "{result:?}");
    }
}
