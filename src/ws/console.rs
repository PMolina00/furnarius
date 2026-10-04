//! Live console session: forwards container output to one WebSocket client and detects dead connections.
//!
//! Wire protocol:
//! - Server to client binary frames carry raw console output bytes.
//! - Server to client text frames carry small JSON control messages. Only `{"type":"heartbeat"}` exists: it is sent
//!   with every ping because browser JavaScript cannot see ping frames and needs a way to detect a dead server.
//! - Close code `4001` ("Container output ended") means Docker ended the log stream, so the client must not
//!   reconnect on its own; `1011` ("Log stream failed") means a transient error and the client may retry.
//! - Close code `4003` ("Console permission revoked") means the user lost the console permission; the client must
//!   not reconnect.
//! - Close code `1009` ("Message too big") means the client sent a frame larger than `MAX_CLIENT_MESSAGE_BYTES`;
//!   the client must not reconnect on its own. Frames larger than `MAX_CLIENT_FRAME_BYTES` are refused by the
//!   transport before the session sees them, so for those the connection is dropped without a close frame.
//! - Each client text or binary frame is one command line for the container's stdin (see `ws::input`). A command
//!   that is not delivered is answered with a text frame `{"type":"input_error","code":"<code>"}` where the code is
//!   `too_long`, `invalid_characters`, `not_enabled` or `unavailable`; the session stays open. Any client frame
//!   proves the client is alive.

use axum::extract::ws::{CloseFrame, Message};
use bollard::container::LogOutput;
use futures_util::{Sink, SinkExt, Stream, StreamExt};
use std::fmt::Display;
use std::time::Duration;
use tokio::time::{interval, MissedTickBehavior};
use tracing::{debug, warn};

use crate::ws::input::{parse_console_input, ConsoleInput, InputFailure, MAX_CLIENT_MESSAGE_BYTES};

/// How often the server pings the client and sends a heartbeat control frame.
pub const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(15);
/// Consecutive pings without any frame from the client before the connection is considered dead.
pub const MAX_MISSED_HEARTBEATS: u32 = 2;
/// Close code sent when Docker ends the log stream (application-defined range 4000-4999).
pub const CLOSE_OUTPUT_ENDED: u16 = 4001;
/// Close code sent when the user no longer holds the console permission.
pub const CLOSE_PERMISSION_REVOKED: u16 = 4003;
/// Close code sent when a client frame exceeds the application limit (RFC 6455 "Message Too Big").
pub const CLOSE_MESSAGE_TOO_BIG: u16 = 1009;
const CLOSE_LOG_STREAM_FAILED: u16 = 1011;
/// Text control frame sent with every ping so the browser can detect a dead server.
pub const HEARTBEAT_FRAME: &str = r#"{"type":"heartbeat"}"#;

/// Missed-pong counter, kept pure so the timeout rule is tested without timers.
#[derive(Debug, Clone, Copy)]
pub struct Heartbeat {
    missed: u32,
    max_missed: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeartbeatAction {
    SendPing,
    Disconnect,
}

impl Heartbeat {
    pub fn new(max_missed: u32) -> Self {
        Self {
            missed: 0,
            max_missed,
        }
    }

    /// Called on every interval tick: disconnects once `max_missed` pings went unanswered, otherwise pings again.
    pub fn on_tick(&mut self) -> HeartbeatAction {
        if self.missed >= self.max_missed {
            return HeartbeatAction::Disconnect;
        }
        self.missed = self.missed.saturating_add(1);
        HeartbeatAction::SendPing
    }

    /// Any frame from the client (pong, text, binary) proves it is alive.
    pub fn on_client_activity(&mut self) {
        self.missed = 0;
    }
}

/// Why a console session ended (logged and asserted by tests).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEnd {
    ClientClosed,
    ClientError,
    Forbidden,
    HeartbeatTimeout,
    MessageTooBig,
    OutputEnded,
    OutputFailed,
    SendFailed,
}

fn close_message(code: u16, reason: &'static str) -> Message {
    Message::Close(Some(CloseFrame {
        code,
        reason: reason.into(),
    }))
}

/// Closing is best effort: the peer may already be gone, and the session ends either way.
async fn send_close<S>(sender: &mut S, code: u16, reason: &'static str)
where
    S: Sink<Message> + Unpin,
    S::Error: Display,
{
    if let Err(err) = sender.send(close_message(code, reason)).await {
        debug!(error = %err, "Could not deliver the console close frame");
    }
}

/// The bytes of a frame that carries a command; pings, pongs and close frames carry none.
fn command_frame(message: &Message) -> Option<&[u8]> {
    match message {
        Message::Text(text) => Some(text.as_bytes()),
        Message::Binary(bytes) => Some(bytes.as_ref()),
        _ => None,
    }
}

fn input_error_frame(code: &str) -> Message {
    Message::Text(format!(r#"{{"type":"input_error","code":"{code}"}}"#).into())
}

/// Drives one console session: forwards log chunks as binary frames, forwards client commands to `input`, pings
/// on every tick, and ends on client close, heartbeat timeout, end or failure of the log stream, a revoked
/// permission, or a failed send.
pub async fn run_console_session<S, R, E, L, I>(
    sender: &mut S,
    receiver: &mut R,
    logs: &mut L,
    input: &mut I,
    heartbeat_interval: Duration,
    max_missed: u32,
) -> SessionEnd
where
    S: Sink<Message> + Unpin,
    S::Error: Display,
    R: Stream<Item = Result<Message, E>> + Unpin,
    E: Display,
    L: Stream<Item = Result<LogOutput, bollard::errors::Error>> + Unpin,
    I: ConsoleInput,
{
    let mut heartbeat = Heartbeat::new(max_missed);
    let mut ticker = interval(heartbeat_interval);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    // The first tick completes immediately; consuming it makes the first ping go out after one full interval.
    ticker.tick().await;

    loop {
        // Biased so a busy log stream is never starved by the timer.
        tokio::select! {
            biased;

            log_item = logs.next() => match log_item {
                Some(Ok(output)) => {
                    if let Err(err) = sender.send(Message::Binary(output.into_bytes())).await {
                        warn!(error = %err, "Could not deliver a console log chunk");
                        return SessionEnd::SendFailed;
                    }
                }
                Some(Err(err)) => {
                    warn!(error = %err, "Container log stream failed");
                    send_close(sender, CLOSE_LOG_STREAM_FAILED, "Log stream failed").await;
                    return SessionEnd::OutputFailed;
                }
                None => {
                    send_close(sender, CLOSE_OUTPUT_ENDED, "Container output ended").await;
                    return SessionEnd::OutputEnded;
                }
            },

            client_item = receiver.next() => match client_item {
                Some(Ok(Message::Close(_))) | None => return SessionEnd::ClientClosed,
                Some(Ok(message)) => {
                    heartbeat.on_client_activity();
                    let Some(frame) = command_frame(&message) else { continue };
                    if frame.len() > MAX_CLIENT_MESSAGE_BYTES {
                        send_close(sender, CLOSE_MESSAGE_TOO_BIG, "Message too big").await;
                        return SessionEnd::MessageTooBig;
                    }
                    // Contents are deliberately not logged: console input can carry secrets.
                    let refusal = match parse_console_input(frame) {
                        Err(rejection) => Some(rejection.code()),
                        Ok(line) => match input.send_line(&line).await {
                            Ok(()) => None,
                            Err(InputFailure::Forbidden) => {
                                send_close(sender, CLOSE_PERMISSION_REVOKED, "Console permission revoked").await;
                                return SessionEnd::Forbidden;
                            }
                            Err(failure) => failure.code(),
                        },
                    };
                    if let Some(code) = refusal {
                        if let Err(err) = sender.send(input_error_frame(code)).await {
                            warn!(error = %err, "Could not deliver a console input error");
                            return SessionEnd::SendFailed;
                        }
                    }
                }
                Some(Err(err)) => {
                    debug!(error = %err, "Console client connection error");
                    return SessionEnd::ClientError;
                }
            },

            _ = ticker.tick() => match heartbeat.on_tick() {
                HeartbeatAction::SendPing => {
                    let ping = sender.send(Message::Ping(axum::body::Bytes::from_static(b"hb"))).await;
                    let frame = match ping {
                        Ok(()) => sender.send(Message::Text(HEARTBEAT_FRAME.into())).await,
                        Err(err) => Err(err),
                    };
                    if let Err(err) = frame {
                        warn!(error = %err, "Could not deliver a console heartbeat");
                        return SessionEnd::SendFailed;
                    }
                }
                // No close handshake: the peer is presumed dead and would never answer it.
                HeartbeatAction::Disconnect => return SessionEnd::HeartbeatTimeout,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ws::input::{MAX_CLIENT_MESSAGE_BYTES, MAX_CONSOLE_COMMAND_BYTES};
    use futures_util::stream::{iter, pending, unfold};
    use std::collections::VecDeque;
    use std::io;

    type LogItem = Result<LogOutput, bollard::errors::Error>;
    type ClientItem = Result<Message, axum::Error>;

    const LONG: Duration = Duration::from_secs(60);
    const SHORT: Duration = Duration::from_millis(10);

    /// Records delivered lines and answers with the queued results (an empty queue means success).
    #[derive(Default)]
    struct FakeInput {
        lines: Vec<Vec<u8>>,
        results: VecDeque<Result<(), InputFailure>>,
    }

    impl ConsoleInput for FakeInput {
        async fn send_line(&mut self, line: &[u8]) -> Result<(), InputFailure> {
            self.lines.push(line.to_vec());
            self.results.pop_front().unwrap_or(Ok(()))
        }
    }

    fn input_error_text(code: &str) -> String {
        format!(r#"{{"type":"input_error","code":"{code}"}}"#)
    }

    fn chunk(text: &'static str) -> LogOutput {
        LogOutput::StdOut {
            message: axum::body::Bytes::from_static(text.as_bytes()),
        }
    }

    fn assert_close(message: &Message, expected_code: u16, expected_reason: &str) {
        match message {
            Message::Close(Some(frame)) => {
                assert_eq!(frame.code, expected_code);
                assert_eq!(frame.reason.as_str(), expected_reason);
            }
            other => panic!("expected a close frame, got {other:?}"),
        }
    }

    async fn run<R, L>(
        receiver: R,
        logs: L,
        interval: Duration,
        max_missed: u32,
    ) -> (SessionEnd, Vec<Message>)
    where
        R: Stream<Item = ClientItem> + Unpin,
        L: Stream<Item = LogItem> + Unpin,
    {
        run_with_input(
            receiver,
            logs,
            interval,
            max_missed,
            &mut FakeInput::default(),
        )
        .await
    }

    async fn run_with_input<R, L>(
        mut receiver: R,
        mut logs: L,
        interval: Duration,
        max_missed: u32,
        input: &mut FakeInput,
    ) -> (SessionEnd, Vec<Message>)
    where
        R: Stream<Item = ClientItem> + Unpin,
        L: Stream<Item = LogItem> + Unpin,
    {
        let mut sent: Vec<Message> = Vec::new();
        let end = tokio::time::timeout(
            Duration::from_secs(5),
            run_console_session(
                &mut sent,
                &mut receiver,
                &mut logs,
                input,
                interval,
                max_missed,
            ),
        )
        .await
        .expect("the session must end on its own");
        (end, sent)
    }

    /// Runs a session whose client sends `frames` and then closes.
    async fn run_commands(
        frames: Vec<Message>,
        input: &mut FakeInput,
    ) -> (SessionEnd, Vec<Message>) {
        let client: Vec<ClientItem> = frames
            .into_iter()
            .chain([Message::Close(None)])
            .map(Ok)
            .collect();
        run_with_input(
            Box::pin(iter(client)),
            Box::pin(pending::<LogItem>()),
            LONG,
            2,
            input,
        )
        .await
    }

    #[test]
    fn heartbeat_disconnects_after_max_missed_pings() {
        let mut heartbeat = Heartbeat::new(2);
        assert_eq!(heartbeat.on_tick(), HeartbeatAction::SendPing);
        assert_eq!(heartbeat.on_tick(), HeartbeatAction::SendPing);
        assert_eq!(heartbeat.on_tick(), HeartbeatAction::Disconnect);
    }

    #[test]
    fn heartbeat_activity_resets_the_counter() {
        let mut heartbeat = Heartbeat::new(2);
        heartbeat.on_tick();
        heartbeat.on_tick();
        heartbeat.on_client_activity();
        assert_eq!(heartbeat.on_tick(), HeartbeatAction::SendPing);
        assert_eq!(heartbeat.on_tick(), HeartbeatAction::SendPing);
        assert_eq!(heartbeat.on_tick(), HeartbeatAction::Disconnect);
    }

    #[test]
    fn heartbeat_with_zero_allowance_disconnects_immediately() {
        let mut heartbeat = Heartbeat::new(0);
        for _ in 0..1000 {
            assert_eq!(heartbeat.on_tick(), HeartbeatAction::Disconnect);
        }
    }

    #[tokio::test]
    async fn logs_are_forwarded_as_binary_in_order() {
        let logs = Box::pin(iter(vec![
            Ok(chunk("a\n")),
            Ok(LogOutput::StdErr {
                message: axum::body::Bytes::from_static(b"b\n"),
            }),
        ]));
        let (_, sent) = run(Box::pin(pending::<ClientItem>()), logs, LONG, 2).await;
        assert!(matches!(sent.first(), Some(Message::Binary(b)) if b.as_ref() == b"a\n"));
        assert!(matches!(sent.get(1), Some(Message::Binary(b)) if b.as_ref() == b"b\n"));
    }

    /// Regression: the loop used to keep pinging forever after Docker ended the log stream.
    #[tokio::test]
    async fn end_of_logs_closes_with_output_ended_code() {
        let logs = Box::pin(iter(vec![Ok(chunk("a\n"))]));
        let (end, sent) = run(Box::pin(pending::<ClientItem>()), logs, LONG, 2).await;
        assert_eq!(end, SessionEnd::OutputEnded);
        assert_eq!(sent.len(), 2);
        assert_close(&sent[1], 4001, "Container output ended");
    }

    #[tokio::test]
    async fn stopped_container_with_no_output_ends_at_once() {
        let logs = Box::pin(iter(Vec::<LogItem>::new()));
        let (end, sent) = run(Box::pin(pending::<ClientItem>()), logs, LONG, 2).await;
        assert_eq!(end, SessionEnd::OutputEnded);
        assert_eq!(sent.len(), 1);
        assert_close(&sent[0], 4001, "Container output ended");
    }

    #[tokio::test]
    async fn log_error_closes_with_1011() {
        let logs = Box::pin(iter(vec![
            Ok(chunk("a\n")),
            Err(bollard::errors::Error::from(io::Error::other("boom"))),
        ]));
        let (end, sent) = run(Box::pin(pending::<ClientItem>()), logs, LONG, 2).await;
        assert_eq!(end, SessionEnd::OutputFailed);
        assert_eq!(sent.len(), 2);
        assert!(matches!(&sent[0], Message::Binary(_)));
        assert_close(&sent[1], 1011, "Log stream failed");
    }

    /// Regression: a client that vanished without a FIN used to keep the session open indefinitely.
    #[tokio::test]
    async fn unanswered_pings_end_the_session_without_a_close_frame() {
        let (end, sent) = run(
            Box::pin(pending::<ClientItem>()),
            Box::pin(pending::<LogItem>()),
            SHORT,
            2,
        )
        .await;
        assert_eq!(end, SessionEnd::HeartbeatTimeout);
        let pings = sent
            .iter()
            .filter(|m| matches!(m, Message::Ping(_)))
            .count();
        let heartbeats = sent
            .iter()
            .filter(|m| matches!(m, Message::Text(t) if t.as_str() == HEARTBEAT_FRAME))
            .count();
        assert!(pings >= 2, "pings: {pings}");
        assert!(heartbeats >= 2, "heartbeat frames: {heartbeats}");
        assert!(!sent.iter().any(|m| matches!(m, Message::Close(_))));
    }

    #[tokio::test]
    async fn pongs_keep_the_session_alive() {
        let pongs = unfold(0u32, |count| async move {
            tokio::time::sleep(SHORT).await;
            let item: ClientItem = if count < 10 {
                Ok(Message::Pong(axum::body::Bytes::new()))
            } else {
                Ok(Message::Close(None))
            };
            Some((item, count + 1))
        });
        let (end, _) = run(Box::pin(pongs), Box::pin(pending::<LogItem>()), SHORT, 2).await;
        assert_eq!(end, SessionEnd::ClientClosed);
    }

    #[tokio::test]
    async fn client_close_ends_the_session_quietly() {
        let (end, sent) = run(
            Box::pin(iter(vec![Ok(Message::Close(None))])),
            Box::pin(pending::<LogItem>()),
            LONG,
            2,
        )
        .await;
        assert_eq!(end, SessionEnd::ClientClosed);
        assert!(sent.is_empty());

        let (end, _) = run(
            Box::pin(iter(Vec::<ClientItem>::new())),
            Box::pin(pending::<LogItem>()),
            LONG,
            2,
        )
        .await;
        assert_eq!(end, SessionEnd::ClientClosed);

        let failing: Vec<ClientItem> = vec![Err(axum::Error::new(io::Error::other("x")))];
        let (end, _) = run(
            Box::pin(iter(failing)),
            Box::pin(pending::<LogItem>()),
            LONG,
            2,
        )
        .await;
        assert_eq!(end, SessionEnd::ClientError);
    }

    #[tokio::test]
    async fn text_command_reaches_stdin_and_is_not_echoed() {
        let mut input = FakeInput::default();
        let (end, sent) = run_commands(vec![Message::Text("op me".into())], &mut input).await;
        assert_eq!(end, SessionEnd::ClientClosed);
        assert_eq!(input.lines, vec![b"op me\n".to_vec()]);
        assert!(sent.is_empty(), "{sent:?}");
    }

    #[tokio::test]
    async fn binary_command_reaches_stdin() {
        let mut input = FakeInput::default();
        let frame = Message::Binary(axum::body::Bytes::from_static(b"list"));
        run_commands(vec![frame], &mut input).await;
        assert_eq!(input.lines, vec![b"list\n".to_vec()]);
    }

    #[tokio::test]
    async fn oversized_command_is_refused_without_touching_stdin() {
        let mut input = FakeInput::default();
        let frame = Message::Text("a".repeat(MAX_CONSOLE_COMMAND_BYTES + 1).into());
        let (end, sent) = run_commands(vec![frame], &mut input).await;
        assert_eq!(end, SessionEnd::ClientClosed);
        assert!(input.lines.is_empty());
        assert!(
            matches!(sent.as_slice(), [Message::Text(t)] if t.as_str() == input_error_text("too_long"))
        );
    }

    /// Regression: an oversized frame used to end the session without a close frame, so the client saw 1006.
    #[tokio::test]
    async fn oversized_text_frame_closes_with_1009() {
        let mut input = FakeInput::default();
        let frame = Message::Text("a".repeat(MAX_CLIENT_MESSAGE_BYTES + 1).into());
        let (end, sent) = run_commands(vec![frame], &mut input).await;
        assert_eq!(end, SessionEnd::MessageTooBig);
        assert!(input.lines.is_empty());
        assert_eq!(sent.len(), 1);
        assert_close(&sent[0], 1009, "Message too big");
    }

    #[tokio::test]
    async fn oversized_binary_frame_closes_with_1009() {
        let mut input = FakeInput::default();
        let frame = Message::Binary(vec![b'a'; MAX_CLIENT_MESSAGE_BYTES + 1].into());
        let (end, sent) = run_commands(vec![frame], &mut input).await;
        assert_eq!(end, SessionEnd::MessageTooBig);
        assert!(input.lines.is_empty());
        assert_close(&sent[0], 1009, "Message too big");
    }

    #[tokio::test]
    async fn frame_at_the_message_limit_is_refused_as_too_long_and_the_session_continues() {
        let mut input = FakeInput::default();
        let frame = Message::Text("a".repeat(MAX_CLIENT_MESSAGE_BYTES).into());
        let (end, sent) = run_commands(vec![frame], &mut input).await;
        assert_eq!(end, SessionEnd::ClientClosed);
        assert!(input.lines.is_empty());
        assert!(
            matches!(sent.as_slice(), [Message::Text(t)] if t.as_str() == input_error_text("too_long"))
        );
    }

    #[tokio::test]
    async fn oversized_frame_after_a_valid_command_still_delivers_the_command() {
        let mut input = FakeInput::default();
        let frames = vec![
            Message::Text("list".into()),
            Message::Text("a".repeat(MAX_CLIENT_MESSAGE_BYTES + 1).into()),
            Message::Text("never delivered".into()),
        ];
        let (end, sent) = run_commands(frames, &mut input).await;
        assert_eq!(end, SessionEnd::MessageTooBig);
        assert_eq!(input.lines, vec![b"list\n".to_vec()]);
        assert_eq!(sent.len(), 1);
        assert_close(&sent[0], 1009, "Message too big");
    }

    #[tokio::test]
    async fn control_characters_are_refused_without_touching_stdin() {
        let mut input = FakeInput::default();
        let frame = Message::Text("say \u{3}".into());
        let (_, sent) = run_commands(vec![frame], &mut input).await;
        assert!(input.lines.is_empty());
        assert!(
            matches!(sent.as_slice(), [Message::Text(t)] if t.as_str() == input_error_text("invalid_characters"))
        );
    }

    #[tokio::test]
    async fn not_enabled_is_reported_and_the_next_command_is_still_delivered() {
        let mut input = FakeInput::default();
        input.results.push_back(Err(InputFailure::NotEnabled));
        let frames = vec![Message::Text("one".into()), Message::Text("two".into())];
        let (end, sent) = run_commands(frames, &mut input).await;
        assert_eq!(end, SessionEnd::ClientClosed);
        assert_eq!(input.lines, vec![b"one\n".to_vec(), b"two\n".to_vec()]);
        assert!(
            matches!(sent.as_slice(), [Message::Text(t)] if t.as_str() == input_error_text("not_enabled"))
        );
    }

    #[tokio::test]
    async fn unavailable_stdin_is_reported_and_the_session_continues() {
        let mut input = FakeInput::default();
        input.results.push_back(Err(InputFailure::Unavailable));
        let frames = vec![Message::Text("one".into()), Message::Text("two".into())];
        let (end, sent) = run_commands(frames, &mut input).await;
        assert_eq!(end, SessionEnd::ClientClosed);
        assert_eq!(input.lines.len(), 2);
        assert!(
            matches!(sent.as_slice(), [Message::Text(t)] if t.as_str() == input_error_text("unavailable"))
        );
    }

    #[tokio::test]
    async fn revoked_permission_closes_with_4003() {
        let mut input = FakeInput::default();
        input.results.push_back(Err(InputFailure::Forbidden));
        let frames = vec![Message::Text("one".into()), Message::Text("two".into())];
        let (end, sent) = run_commands(frames, &mut input).await;
        assert_eq!(end, SessionEnd::Forbidden);
        assert_eq!(input.lines.len(), 1, "no command after the revocation");
        assert_eq!(sent.len(), 1);
        assert_close(&sent[0], 4003, "Console permission revoked");
    }

    #[tokio::test]
    async fn command_frames_keep_the_session_alive() {
        let commands = unfold(0u32, |count| async move {
            tokio::time::sleep(SHORT).await;
            let item: ClientItem = if count < 10 {
                Ok(Message::Text("list".into()))
            } else {
                Ok(Message::Close(None))
            };
            Some((item, count + 1))
        });
        let mut input = FakeInput::default();
        let (end, _) = run_with_input(
            Box::pin(commands),
            Box::pin(pending::<LogItem>()),
            SHORT,
            2,
            &mut input,
        )
        .await;
        assert_eq!(end, SessionEnd::ClientClosed);
        assert_eq!(input.lines.len(), 10);
    }

    #[tokio::test]
    async fn failed_sends_end_the_session() {
        let mut sink = Box::pin(futures_util::sink::unfold(
            (),
            |(), _message: Message| async { Err::<(), io::Error>(io::Error::other("closed")) },
        ));
        let mut receiver = Box::pin(pending::<ClientItem>());
        let mut logs = Box::pin(iter(vec![Ok(chunk("a\n"))]));
        let end = tokio::time::timeout(
            Duration::from_secs(5),
            run_console_session(
                &mut sink,
                &mut receiver,
                &mut logs,
                &mut FakeInput::default(),
                LONG,
                2,
            ),
        )
        .await
        .expect("the session must end on its own");
        assert_eq!(end, SessionEnd::SendFailed);
    }
}
