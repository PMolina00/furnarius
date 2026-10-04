use axum::extract::ws::{WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::IntoResponse;
use axum::Json;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tracing::info;

use crate::auth::ticket::CONSOLE_TICKET_TTL;
use crate::auth::{load_current_user, AuthUser, CurrentUser, Permission};
use crate::error::AppError;
use crate::server::AppState;
use crate::servers::store;
use crate::ws::console::{run_console_session, HEARTBEAT_INTERVAL, MAX_MISSED_HEARTBEATS};
use crate::ws::input::{ContainerConsoleInput, MAX_CLIENT_FRAME_BYTES};

#[derive(Debug, Deserialize)]
pub struct ConsoleQuery {
    pub ticket: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ConsoleTicketResponse {
    pub ticket: String,
    /// Seconds the ticket stays valid.
    pub expires_in: u64,
}

/// POST /api/servers/{uuid}/console/ticket — exchanges the caller's session for a single-use console ticket.
pub async fn issue_console_ticket_handler(
    AuthUser(user): AuthUser,
    Path(uuid): Path<String>,
    State(state): State<Arc<AppState>>,
) -> Result<impl IntoResponse, AppError> {
    user.require(Permission::UseConsole)?;
    // Checked over HTTP, where the client can read the status code; a refused WebSocket handshake is opaque.
    store::require_container_id(&state.db, &uuid).await?;

    let ticket = state.console_tickets.issue(user.id, &uuid)?;
    info!(user = %user.username, uuid = %uuid, "Issued console ticket");

    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(ConsoleTicketResponse {
            ticket,
            expires_in: CONSOLE_TICKET_TTL.as_secs(),
        }),
    ))
}

/// Upgrades to the live console after redeeming the ticket and re-checking the caller's role.
pub async fn server_console_ws_handler(
    ws: WebSocketUpgrade,
    Path(uuid): Path<String>,
    Query(query): Query<ConsoleQuery>,
    State(state): State<Arc<AppState>>,
) -> Result<impl IntoResponse, AppError> {
    let user = authorize_console(&state, &uuid, query.ticket.as_deref()).await?;
    info!(user = %user.username, uuid = %uuid, "Authenticated WebSocket console session");

    // Looked up again: the server may have been deleted since the ticket was issued.
    let cid = store::require_container_id(&state.db, &uuid).await?;

    // Clients only send short commands; the default 64 MiB limits would let one frame exhaust memory. This is only
    // the transport ceiling: the session enforces the real (smaller) limit and answers it with close code 1009.
    Ok(ws
        .max_message_size(MAX_CLIENT_FRAME_BYTES)
        .max_frame_size(MAX_CLIENT_FRAME_BYTES)
        .on_upgrade(move |socket| handle_console_socket(socket, cid, uuid, user.id, state)))
}

/// Redeems the console ticket, then resolves the user from the database and checks the console permission,
/// so an account deleted or demoted after the ticket was issued is refused.
async fn authorize_console(
    state: &AppState,
    server_uuid: &str,
    ticket: Option<&str>,
) -> Result<CurrentUser, AppError> {
    let ticket = ticket.ok_or_else(|| AppError::Auth("Missing console ticket".into()))?;
    let user_id = state.console_tickets.redeem(ticket, server_uuid)?;
    let user = load_current_user(&state.db, user_id).await?;
    user.require(Permission::UseConsole)?;
    Ok(user)
}

/// Streams the container's logs to the client and forwards its commands until either side ends the session.
async fn handle_console_socket(
    socket: WebSocket,
    container_id: String,
    uuid: String,
    user_id: i64,
    state: Arc<AppState>,
) {
    let (mut sender, mut receiver) = socket.split();
    let mut logs = Box::pin(state.docker.stream_logs(&container_id));
    let mut input =
        ContainerConsoleInput::new(state.clone(), user_id, uuid.clone(), container_id.clone());

    info!(uuid = %uuid, container = %container_id, "Live console streaming session started");
    let end = run_console_session(
        &mut sender,
        &mut receiver,
        &mut logs,
        &mut input,
        HEARTBEAT_INTERVAL,
        MAX_MISSED_HEARTBEATS,
    )
    .await;
    info!(uuid = %uuid, reason = ?end, "Live console streaming session ended");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::generate_jwt;
    use crate::server::test_support::{insert_user, test_state};
    use axum::http::Uri;

    const SERVER_A: &str = "11111111-1111-1111-1111-111111111111";
    const SERVER_B: &str = "22222222-2222-2222-2222-222222222222";

    async fn set_role(state: &AppState, user_id: i64, role: &str) {
        sqlx::query("UPDATE users SET role = ? WHERE id = ?")
            .bind(role)
            .bind(user_id)
            .execute(&state.db)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn console_requires_a_ticket() {
        let (state, _dir) = test_state().await;
        let result = authorize_console(&state, SERVER_A, None).await;
        assert!(matches!(result, Err(AppError::Auth(_))), "{result:?}");
    }

    /// Regression: the session token used to be accepted in the console URL.
    #[tokio::test]
    async fn console_refuses_the_session_token_in_place_of_a_ticket() {
        let (state, _dir) = test_state().await;
        let id = insert_user(&state.db, "ad", "admin").await;
        let jwt = generate_jwt(id, &state.jwt_keys).unwrap();

        let result = authorize_console(&state, SERVER_A, Some(&jwt)).await;
        assert!(matches!(result, Err(AppError::Auth(_))), "{result:?}");
    }

    /// Regression: `?token=` is no longer read, so a URL carrying only the session token has no ticket at all.
    #[tokio::test]
    async fn console_query_ignores_a_token_parameter() {
        let (state, _dir) = test_state().await;
        let id = insert_user(&state.db, "ad", "admin").await;
        let jwt = generate_jwt(id, &state.jwt_keys).unwrap();
        let uri: Uri = format!("/api/ws/servers/{SERVER_A}/console?token={jwt}")
            .parse()
            .unwrap();

        let Query(query) = Query::<ConsoleQuery>::try_from_uri(&uri).unwrap();
        assert_eq!(query.ticket, None);
        let result = authorize_console(&state, SERVER_A, query.ticket.as_deref()).await;
        assert!(matches!(result, Err(AppError::Auth(_))), "{result:?}");
    }

    #[tokio::test]
    async fn console_rejects_a_ticket_of_a_deleted_user() {
        let (state, _dir) = test_state().await;
        let id = insert_user(&state.db, "gone", "editor").await;
        let ticket = state.console_tickets.issue(id, SERVER_A).unwrap();
        sqlx::query("DELETE FROM users WHERE id = ?")
            .bind(id)
            .execute(&state.db)
            .await
            .unwrap();

        let result = authorize_console(&state, SERVER_A, Some(&ticket)).await;
        match result {
            Err(AppError::Auth(message)) => assert_eq!(message, "Session is no longer valid"),
            other => panic!("expected a 401 for a deleted user, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn console_allows_editor_and_admin_with_their_database_username() {
        let (state, _dir) = test_state().await;
        for (username, role) in [("ed", "editor"), ("ad", "admin")] {
            let id = insert_user(&state.db, username, role).await;
            let ticket = state.console_tickets.issue(id, SERVER_A).unwrap();

            let user = authorize_console(&state, SERVER_A, Some(&ticket))
                .await
                .unwrap();
            assert_eq!(user.id, id);
            assert_eq!(user.username, username);
            assert_eq!(user.role.as_str(), role);
        }
    }

    #[tokio::test]
    async fn console_forbids_an_unknown_role() {
        let (state, _dir) = test_state().await;
        let id = insert_user(&state.db, "odd", "superuser").await;
        let ticket = state.console_tickets.issue(id, SERVER_A).unwrap();

        let result = authorize_console(&state, SERVER_A, Some(&ticket)).await;
        assert!(matches!(result, Err(AppError::Forbidden(_))), "{result:?}");
    }

    /// The role is read again at upgrade time, not taken from the moment the ticket was issued.
    #[tokio::test]
    async fn console_rereads_the_role_after_the_ticket_was_issued() {
        let (state, _dir) = test_state().await;
        let id = insert_user(&state.db, "ed", "editor").await;
        let ticket = state.console_tickets.issue(id, SERVER_A).unwrap();
        set_role(&state, id, "superuser").await;

        let result = authorize_console(&state, SERVER_A, Some(&ticket)).await;
        assert!(matches!(result, Err(AppError::Forbidden(_))), "{result:?}");
    }

    #[tokio::test]
    async fn console_rejects_a_ticket_issued_for_another_server() {
        let (state, _dir) = test_state().await;
        let id = insert_user(&state.db, "ed", "editor").await;
        let ticket = state.console_tickets.issue(id, SERVER_A).unwrap();

        let result = authorize_console(&state, SERVER_B, Some(&ticket)).await;
        assert!(matches!(result, Err(AppError::Auth(_))), "{result:?}");
    }

    #[tokio::test]
    async fn console_ticket_cannot_be_reused() {
        let (state, _dir) = test_state().await;
        let id = insert_user(&state.db, "ed", "editor").await;
        let ticket = state.console_tickets.issue(id, SERVER_A).unwrap();

        authorize_console(&state, SERVER_A, Some(&ticket))
            .await
            .unwrap();
        let result = authorize_console(&state, SERVER_A, Some(&ticket)).await;
        assert!(matches!(result, Err(AppError::Auth(_))), "{result:?}");
    }
}
