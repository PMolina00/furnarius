//! Console input: validates one client frame as a single command line and delivers it to the container's stdin.
//!
//! Command content is never logged at any level: operators type passwords and private commands into consoles.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncWrite, AsyncWriteExt};
use tracing::{info, warn};

use crate::auth::{load_current_user, Permission};
use crate::docker::ContainerStdin;
use crate::error::AppError;
use crate::server::AppState;

/// Longest command, in bytes, without the trailing newline. Kept under the 4095-byte canonical-mode line limit
/// of containers created with a TTY, which would otherwise silently truncate or drop longer lines.
pub const MAX_CONSOLE_COMMAND_BYTES: usize = 2048;
/// Largest WebSocket message the console accepts from a client; commands are far smaller, so anything bigger is
/// abuse and is refused with close code 1009 by the session.
pub const MAX_CLIENT_MESSAGE_BYTES: usize = 8 * 1024;
/// Transport ceiling handed to the WebSocket library, a memory guard only. The library refuses a larger frame by
/// dropping the connection without a close frame, so it must sit above `MAX_CLIENT_MESSAGE_BYTES`: frames in
/// between are read completely and answered with a proper close frame by the session.
pub const MAX_CLIENT_FRAME_BYTES: usize = 64 * 1024;
/// Upper bound for inspecting and attaching to the container.
const STDIN_OPEN_TIMEOUT: Duration = Duration::from_secs(5);
/// Upper bound for one write: a game that stops reading stdin fills the pipe and would stall the session loop.
const STDIN_WRITE_TIMEOUT: Duration = Duration::from_secs(5);

/// Why a client frame is not a valid command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputRejection {
    TooLong,
    InvalidCharacters,
}

impl InputRejection {
    /// Code sent to the client in an `input_error` frame.
    pub fn code(self) -> &'static str {
        match self {
            Self::TooLong => "too_long",
            Self::InvalidCharacters => "invalid_characters",
        }
    }
}

/// Why a valid command could not be delivered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputFailure {
    /// The container was created without an open stdin.
    NotEnabled,
    /// Docker could not attach or the write failed or timed out; the next command tries again.
    Unavailable,
    /// The user no longer holds the console permission.
    Forbidden,
}

impl InputFailure {
    /// Code sent to the client in an `input_error` frame; `Forbidden` ends the session instead.
    pub fn code(self) -> Option<&'static str> {
        match self {
            Self::NotEnabled => Some("not_enabled"),
            Self::Unavailable => Some("unavailable"),
            Self::Forbidden => None,
        }
    }
}

/// Turns one client frame into the bytes to write to stdin: one line, terminated by exactly one `\n`.
pub fn parse_console_input(frame: &[u8]) -> Result<Vec<u8>, InputRejection> {
    let line = frame
        .strip_suffix(b"\n")
        .map(|rest| rest.strip_suffix(b"\r").unwrap_or(rest))
        .unwrap_or(frame);
    // Checked before decoding so an oversized frame costs no scan.
    if line.len() > MAX_CONSOLE_COMMAND_BYTES {
        return Err(InputRejection::TooLong);
    }
    let text = std::str::from_utf8(line).map_err(|_| InputRejection::InvalidCharacters)?;
    // Control characters could inject extra lines (a game would run them as separate commands), escape sequences
    // or the container runtime's detach keys.
    if text.chars().any(|c| c.is_control() && c != '\t') {
        return Err(InputRejection::InvalidCharacters);
    }
    let mut bytes = Vec::with_capacity(line.len() + 1);
    bytes.extend_from_slice(line);
    bytes.push(b'\n');
    Ok(bytes)
}

/// Destination of validated command lines; faked in session tests.
pub trait ConsoleInput {
    fn send_line(&mut self, line: &[u8]) -> impl Future<Output = Result<(), InputFailure>> + Send;
}

pub(crate) async fn write_line(
    writer: &mut (dyn AsyncWrite + Send + Unpin),
    line: &[u8],
    timeout: Duration,
) -> Result<(), InputFailure> {
    let delivery = async {
        writer.write_all(line).await?;
        writer.flush().await
    };
    match tokio::time::timeout(timeout, delivery).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(err)) => {
            warn!(error = %err, "Could not write to the container stdin");
            Err(InputFailure::Unavailable)
        }
        Err(_) => {
            warn!("Writing to the container stdin timed out");
            Err(InputFailure::Unavailable)
        }
    }
}

/// Sessions last hours, so the permission is read from the database again before every command. A free function
/// because `&ContainerConsoleInput` is not `Sync` (the Docker writer is only `Send`), which the returned future needs.
async fn ensure_permitted(state: &AppState, user_id: i64, uuid: &str) -> Result<(), InputFailure> {
    match load_current_user(&state.db, user_id).await {
        // Not redundant with the permission check at connect time: roles can change during a session.
        Ok(user) => user
            .require(Permission::UseConsole)
            .map_err(|_| InputFailure::Forbidden),
        Err(AppError::Auth(_) | AppError::Forbidden(_)) => Err(InputFailure::Forbidden),
        Err(err) => {
            warn!(uuid = %uuid, error = %err, "Could not verify the console permission");
            Err(InputFailure::Unavailable)
        }
    }
}

/// Stdin of one game container for one console session. The attachment is opened on the first command so sessions
/// that only watch the output never hold a hijacked Docker connection.
pub struct ContainerConsoleInput {
    state: Arc<AppState>,
    user_id: i64,
    uuid: String,
    container_id: String,
    writer: Option<Pin<Box<dyn AsyncWrite + Send>>>,
}

impl ContainerConsoleInput {
    pub fn new(state: Arc<AppState>, user_id: i64, uuid: String, container_id: String) -> Self {
        Self {
            state,
            user_id,
            uuid,
            container_id,
            writer: None,
        }
    }

    async fn open_writer(&mut self) -> Result<(), InputFailure> {
        if self.writer.is_some() {
            return Ok(());
        }
        let opened = tokio::time::timeout(
            STDIN_OPEN_TIMEOUT,
            self.state.docker.open_stdin(&self.container_id),
        )
        .await;
        match opened {
            Ok(Ok(ContainerStdin::Attached(writer))) => {
                self.writer = Some(writer);
                Ok(())
            }
            Ok(Ok(ContainerStdin::NotEnabled)) => Err(InputFailure::NotEnabled),
            Ok(Err(err)) => {
                warn!(uuid = %self.uuid, error = %err, "Could not attach to the container stdin");
                Err(InputFailure::Unavailable)
            }
            Err(_) => {
                warn!(uuid = %self.uuid, "Attaching to the container stdin timed out");
                Err(InputFailure::Unavailable)
            }
        }
    }
}

impl ConsoleInput for ContainerConsoleInput {
    async fn send_line(&mut self, line: &[u8]) -> Result<(), InputFailure> {
        ensure_permitted(&self.state, self.user_id, &self.uuid).await?;
        self.open_writer().await?;
        let Some(writer) = self.writer.as_mut() else {
            return Err(InputFailure::Unavailable);
        };
        if let Err(failure) = write_line(writer, line, STDIN_WRITE_TIMEOUT).await {
            // A broken attachment is replaced by a fresh one on the next command.
            self.writer = None;
            return Err(failure);
        }
        info!(uuid = %self.uuid, bytes = line.len(), "Console command forwarded");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::test_support::{insert_user, test_state};
    use tokio::io::{duplex, AsyncReadExt};

    #[test]
    fn size_limits_are_ordered_from_command_to_transport() {
        // black_box keeps clippy from rejecting an assertion on constants.
        let [command, message, frame] = std::hint::black_box([
            MAX_CONSOLE_COMMAND_BYTES,
            MAX_CLIENT_MESSAGE_BYTES,
            MAX_CLIENT_FRAME_BYTES,
        ]);
        assert!(message > command);
        assert!(frame > message);
    }

    #[test]
    fn plain_command_gets_a_newline() {
        assert_eq!(parse_console_input(b"list").unwrap(), b"list\n");
    }

    #[test]
    fn one_trailing_line_ending_is_stripped() {
        assert_eq!(parse_console_input(b"say hi\n").unwrap(), b"say hi\n");
        assert_eq!(parse_console_input(b"say hi\r\n").unwrap(), b"say hi\n");
    }

    #[test]
    fn embedded_or_repeated_newlines_are_rejected() {
        for frame in [&b"a\n\n"[..], b"a\nb"] {
            assert_eq!(
                parse_console_input(frame),
                Err(InputRejection::InvalidCharacters),
                "{frame:?}"
            );
        }
    }

    #[test]
    fn empty_command_is_just_a_newline() {
        assert_eq!(parse_console_input(b"").unwrap(), b"\n");
    }

    #[test]
    fn length_limit_counts_bytes_not_characters() {
        // Two bytes per character: 1024 characters are exactly the limit.
        let at_limit = "ñ".repeat(MAX_CONSOLE_COMMAND_BYTES / 2);
        assert_eq!(at_limit.len(), MAX_CONSOLE_COMMAND_BYTES);
        assert!(parse_console_input(at_limit.as_bytes()).is_ok());

        let over = format!("{at_limit}a");
        assert_eq!(
            parse_console_input(over.as_bytes()),
            Err(InputRejection::TooLong)
        );
        let huge = vec![b'a'; 1024 * 1024];
        assert_eq!(parse_console_input(&huge), Err(InputRejection::TooLong));
    }

    #[test]
    fn control_characters_are_rejected_but_tab_is_allowed() {
        for bad in ["\x03", "\x1b", "\x7f", "\x00", "\u{85}", "\x10"] {
            let frame = format!("a{bad}b");
            assert_eq!(
                parse_console_input(frame.as_bytes()),
                Err(InputRejection::InvalidCharacters),
                "{bad:?}"
            );
        }
        assert_eq!(parse_console_input(b"a\tb").unwrap(), b"a\tb\n");
    }

    #[test]
    fn invalid_utf8_is_rejected() {
        assert_eq!(
            parse_console_input(&[b'a', 0xff, 0xfe]),
            Err(InputRejection::InvalidCharacters)
        );
    }

    #[tokio::test]
    async fn write_line_delivers_the_exact_bytes() {
        let (mut writer, mut peer) = duplex(64);
        write_line(&mut writer, b"list\n", Duration::from_secs(5))
            .await
            .unwrap();
        drop(writer);
        let mut received = Vec::new();
        peer.read_to_end(&mut received).await.unwrap();
        assert_eq!(received, b"list\n");
    }

    /// The peer never reads and the pipe holds 4 bytes, so the write can only end through the timeout.
    #[tokio::test]
    async fn write_line_to_a_stalled_reader_times_out() {
        let (mut writer, _peer) = duplex(4);
        let result = write_line(&mut writer, b"a long command\n", Duration::from_millis(50)).await;
        assert_eq!(result, Err(InputFailure::Unavailable));
    }

    fn input_for(state: Arc<AppState>, user_id: i64) -> ContainerConsoleInput {
        ContainerConsoleInput::new(state, user_id, "uuid".into(), "container".into())
    }

    #[tokio::test]
    async fn deleted_user_is_forbidden_before_docker_is_touched() {
        let (state, _dir) = test_state().await;
        let mut input = input_for(state, 9999);
        assert_eq!(
            input.send_line(b"list\n").await,
            Err(InputFailure::Forbidden)
        );
    }

    #[tokio::test]
    async fn unknown_role_is_forbidden() {
        let (state, _dir) = test_state().await;
        let id = insert_user(&state.db, "odd", "superuser").await;
        let mut input = input_for(state, id);
        assert_eq!(
            input.send_line(b"list\n").await,
            Err(InputFailure::Forbidden)
        );
    }

    #[tokio::test]
    async fn unreachable_docker_is_unavailable_and_keeps_no_writer() {
        let (state, _dir) = test_state().await;
        let id = insert_user(&state.db, "ed", "editor").await;
        let mut input = input_for(state, id);
        assert_eq!(
            input.send_line(b"list\n").await,
            Err(InputFailure::Unavailable)
        );
        assert!(input.writer.is_none());
    }
}
