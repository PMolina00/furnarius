use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::response::IntoResponse;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::interval;
use tracing::{error, info, warn};

use crate::auth::verify_jwt;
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
    // Authenticate WebSocket connection via token query param
    let token = query.token.ok_or_else(|| {
        AppError::Auth("Missing token query parameter for WebSocket authentication".into())
    })?;

    let secret = std::env::var("JWT_SECRET")
        .unwrap_or_else(|_| "gameserver_secret_key_change_in_production".to_string());
    let claims = verify_jwt(&token, &secret)?;
    info!(user = %claims.username, uuid = %uuid, "Authenticated WebSocket console session");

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
