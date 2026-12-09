//! Local control channel of the daemon: `furnarius stop` and `furnarius status` talk to the running process through a
//! Unix socket (Linux) or a named pipe (Windows) instead of killing it from the outside.
//!
//! Pipe names can be enumerated by any local user, so the endpoint alone is not the protection: every request must
//! carry the 256-bit token stored in a file only the owner can read (rules.md §3.2).
//!
//! Protocol: one line `<stop|status> <token>\n` (at most 256 bytes), answered with `ok <pid>\n` or `denied\n`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rand_core::{OsRng, RngCore};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::watch;
use tracing::{debug, warn};

use crate::auth::private_file::write_private_file;
use crate::auth::secret::encode_hex;
use crate::error::AppError;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as transport;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as transport;

/// Directory of the daemon's runtime files, relative to the working directory like the rest of `data/`.
pub const DATA_DIR: &str = "data";
pub const PID_FILE_NAME: &str = "furnarius.pid";
pub const CONTROL_FILE_NAME: &str = "furnarius.control";
#[cfg(unix)]
const SOCKET_FILE_NAME: &str = "furnarius.sock";

const TOKEN_BYTES: usize = 32;
const MAX_REQUEST_BYTES: usize = 256;
const MAX_REPLY_BYTES: usize = 64;
/// A client that does not finish its request line in this time is dropped, so idle connections cannot pile up.
const REQUEST_READ_TIMEOUT: Duration = Duration::from_secs(2);
/// How long a client waits for the daemon to answer.
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);
const ACCEPT_RETRY_DELAY: Duration = Duration::from_secs(1);

/// Path of `data/<name>` for the daemon's runtime files.
pub fn runtime_file(name: &str) -> PathBuf {
    Path::new(DATA_DIR).join(name)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlRequest {
    Stop,
    Status,
}

impl ControlRequest {
    fn as_str(self) -> &'static str {
        match self {
            ControlRequest::Stop => "stop",
            ControlRequest::Status => "status",
        }
    }

    fn parse(word: &str) -> Option<Self> {
        match word {
            "stop" => Some(ControlRequest::Stop),
            "status" => Some(ControlRequest::Status),
            _ => None,
        }
    }
}

/// Where the daemon listens and the secret a client must present. Not `Debug`: the token must never be logged.
#[derive(Clone, PartialEq, Eq)]
pub struct ControlCredentials {
    pub endpoint: String,
    pub token: String,
}

impl ControlCredentials {
    /// A fresh endpoint and token for a new daemon run.
    pub fn generate() -> Result<Self, AppError> {
        let mut token = [0u8; TOKEN_BYTES];
        // `try_fill_bytes` instead of `fill_bytes`, which panics if the OS RNG fails (rules.md §2.1).
        OsRng
            .try_fill_bytes(&mut token)
            .map_err(|err| AppError::Config(format!("Cannot generate the control token: {err}")))?;
        Ok(Self {
            endpoint: transport::new_endpoint()?,
            token: encode_hex(&token),
        })
    }

    /// Line 1 is the endpoint, line 2 the token.
    pub fn parse(contents: &str) -> Result<Self, AppError> {
        let mut lines = contents.lines();
        match (lines.next(), lines.next(), lines.next()) {
            (Some(endpoint), Some(token), None)
                if !endpoint.is_empty()
                    && token.len() == TOKEN_BYTES * 2
                    && token.bytes().all(|b| b.is_ascii_hexdigit()) =>
            {
                Ok(Self {
                    endpoint: endpoint.to_owned(),
                    token: token.to_owned(),
                })
            }
            _ => Err(AppError::Config(
                "The control file is malformed; delete it if no Furnarius daemon is running".into(),
            )),
        }
    }

    pub fn to_file_contents(&self) -> String {
        format!("{}\n{}\n", self.endpoint, self.token)
    }
}

/// Constant-time comparison, so response timing does not reveal how many leading characters of a guess matched.
pub fn token_matches(expected: &str, given: &str) -> bool {
    if expected.is_empty() {
        return false;
    }
    let given = given.as_bytes();
    // Only `expected`'s length drives the loop; a length mismatch is folded into the result.
    let mut difference = expected.len() ^ given.len();
    for (index, byte) in expected.bytes().enumerate() {
        let other = given.get(index).copied().unwrap_or(0);
        difference |= usize::from(byte ^ other);
    }
    difference == 0
}

/// Answers one client on `stream`. A valid `stop` sets the shutdown flag after the reply has been written.
/// Anything else (wrong token, unknown command, oversized or slow request) is answered with `denied` and ignored;
/// the token is never logged.
pub async fn serve_connection<S>(
    stream: &mut S,
    token: &str,
    pid: u32,
    shutdown: &watch::Sender<bool>,
) where
    S: AsyncRead + AsyncWrite + Unpin,
{
    serve_connection_with_timeout(stream, token, pid, shutdown, REQUEST_READ_TIMEOUT).await;
}

async fn serve_connection_with_timeout<S>(
    stream: &mut S,
    token: &str,
    pid: u32,
    shutdown: &watch::Sender<bool>,
    read_timeout: Duration,
) where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let request = read_request_line(stream, read_timeout)
        .await
        .and_then(|line| parse_request(&line, token));
    let reply = match request {
        Some(_) => format!("ok {pid}\n"),
        None => {
            warn!("Rejected a control request");
            "denied\n".to_owned()
        }
    };
    if let Err(err) = write_reply(stream, &reply).await {
        debug!(error = %err, "Could not answer a control request");
    }
    if request == Some(ControlRequest::Stop) {
        shutdown.send_replace(true);
    }
}

async fn write_reply<S: AsyncWrite + Unpin>(stream: &mut S, reply: &str) -> std::io::Result<()> {
    stream.write_all(reply.as_bytes()).await?;
    stream.flush().await
}

/// The request line, only when it arrived complete (ending in a newline) within the size and time limits.
async fn read_request_line<S: AsyncRead + Unpin>(
    stream: &mut S,
    read_timeout: Duration,
) -> Option<Vec<u8>> {
    let mut reader = BufReader::new(stream.take(MAX_REQUEST_BYTES as u64));
    let mut line = Vec::new();
    let read = tokio::time::timeout(read_timeout, reader.read_until(b'\n', &mut line)).await;
    match read {
        Ok(Ok(_)) if line.ends_with(b"\n") => Some(line),
        _ => None,
    }
}

/// The command of a well-formed request whose token matches.
fn parse_request(line: &[u8], token: &str) -> Option<ControlRequest> {
    let text = std::str::from_utf8(line).ok()?;
    let (command, given_token) = text.trim_end_matches(['\r', '\n']).split_once(' ')?;
    let request = ControlRequest::parse(command);
    // Evaluated for every request so an unknown command takes as long as a wrong token.
    let authorized = token_matches(token, given_token);
    request.filter(|_| authorized)
}

/// Listening side of the control channel.
pub struct ControlServer {
    listener: transport::Listener,
}

impl ControlServer {
    pub async fn bind(endpoint: &str) -> std::io::Result<Self> {
        Ok(Self {
            listener: transport::Listener::bind(endpoint).await?,
        })
    }

    /// Serves clients until the task is dropped with the runtime. Each client runs in its own task.
    pub async fn run(mut self, token: String, pid: u32, shutdown: Arc<watch::Sender<bool>>) {
        let token: Arc<str> = token.into();
        loop {
            let mut stream = match self.listener.accept().await {
                Ok(stream) => stream,
                Err(err) => {
                    warn!(error = %err, "Control channel could not accept a connection");
                    tokio::time::sleep(ACCEPT_RETRY_DELAY).await;
                    continue;
                }
            };
            let token = token.clone();
            let shutdown = shutdown.clone();
            tokio::spawn(async move {
                serve_connection(&mut stream, &token, pid, &shutdown).await;
                transport::finish(&mut stream).await;
            });
        }
    }
}

/// Sends `request` to the daemon of the current directory. `Ok(None)` means nobody answers: no control file or a
/// stale one. `Ok(Some(pid))` is the daemon's PID.
pub async fn send(request: ControlRequest) -> Result<Option<u32>, AppError> {
    let path = runtime_file(CONTROL_FILE_NAME);
    let contents = match tokio::fs::read_to_string(&path).await {
        Ok(contents) => contents,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    exchange(&ControlCredentials::parse(&contents)?, request).await
}

async fn exchange(
    credentials: &ControlCredentials,
    request: ControlRequest,
) -> Result<Option<u32>, AppError> {
    let mut stream = match transport::connect(&credentials.endpoint).await {
        Ok(stream) => stream,
        Err(err)
            if matches!(
                err.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Ok(None)
        }
        Err(err) => return Err(err.into()),
    };

    let line = format!("{} {}\n", request.as_str(), credentials.token);
    let answered = tokio::time::timeout(REPLY_TIMEOUT, async {
        write_reply(&mut stream, &line).await?;
        let mut reader = BufReader::new((&mut stream).take(MAX_REPLY_BYTES as u64));
        let mut reply = String::new();
        reader.read_line(&mut reply).await?;
        Ok::<String, std::io::Error>(reply)
    })
    .await
    .map_err(|_| AppError::Config("The Furnarius daemon did not answer in time".into()))?;

    let reply = match answered {
        Ok(reply) => reply,
        // The daemon closed the connection while shutting down: nobody is answering any more.
        Err(err) if is_disconnect(err.kind()) => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    if reply.is_empty() {
        return Ok(None);
    }

    match reply.trim_end().strip_prefix("ok ").map(str::parse::<u32>) {
        Some(Ok(pid)) => Ok(Some(pid)),
        _ => Err(AppError::Config(
            "The Furnarius daemon rejected the request (the control file does not belong to it)"
                .into(),
        )),
    }
}

/// Errors a daemon that is closing its end of the channel produces on the client side.
fn is_disconnect(kind: std::io::ErrorKind) -> bool {
    matches!(
        kind,
        std::io::ErrorKind::ConnectionReset
            | std::io::ErrorKind::ConnectionAborted
            | std::io::ErrorKind::BrokenPipe
            | std::io::ErrorKind::UnexpectedEof
    )
}

/// Publishes a running daemon: the control file (0600 on Unix) that clients read to find the endpoint and the
/// token, and then the PID file. The PID file comes last so it only exists once the daemon can be stopped.
///
/// Blocking: async callers run it inside `tokio::task::spawn_blocking`.
pub fn write_runtime_files(credentials: &ControlCredentials, pid: u32) -> std::io::Result<()> {
    write_private_file(
        &runtime_file(CONTROL_FILE_NAME),
        credentials.to_file_contents().as_bytes(),
    )?;
    std::fs::write(runtime_file(PID_FILE_NAME), pid.to_string())
}

fn runtime_file_names() -> Vec<&'static str> {
    #[cfg(unix)]
    return vec![PID_FILE_NAME, CONTROL_FILE_NAME, SOCKET_FILE_NAME];
    #[cfg(not(unix))]
    return vec![PID_FILE_NAME, CONTROL_FILE_NAME];
}

/// Async wrapper of [`remove_runtime_files_in`] for the `data/` directory of the current working directory.
pub async fn clear_runtime_files() -> Result<(), AppError> {
    tokio::task::spawn_blocking(|| remove_runtime_files_in(Path::new(DATA_DIR)))
        .await
        .map_err(|e| AppError::Internal(format!("Spawn blocking error: {e}")))?
        .map_err(AppError::from)
}

/// Removes the PID file, the control file and the socket of a daemon that is gone or is shutting down. Missing
/// files are fine; other errors are returned after trying all of them.
///
/// Blocking: async callers run it inside `tokio::task::spawn_blocking`.
pub fn remove_runtime_files_in(data_dir: &Path) -> std::io::Result<()> {
    let names = runtime_file_names();

    let mut first_error = None;
    for name in names {
        match std::fs::remove_file(data_dir.join(name)) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                first_error.get_or_insert(err);
            }
        }
    }
    first_error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::duplex;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    /// Runs `input` through `serve_connection` on an in-memory stream and returns the reply and the flag.
    async fn serve(input: &[u8], read_timeout: Duration) -> (String, bool) {
        let (mut client, mut server) = duplex(1024);
        let (shutdown, _receiver) = watch::channel(false);
        client.write_all(input).await.unwrap();
        serve_connection_with_timeout(&mut server, TOKEN, 4242, &shutdown, read_timeout).await;
        drop(server);
        let mut reply = String::new();
        client.read_to_string(&mut reply).await.unwrap();
        let stop_requested = *shutdown.borrow();
        (reply, stop_requested)
    }

    #[test]
    fn token_matches_requires_the_exact_token() {
        assert!(token_matches(TOKEN, TOKEN));
        let mut one_byte_off = TOKEN.to_owned();
        one_byte_off.replace_range(63..64, "0");
        assert!(!token_matches(TOKEN, &one_byte_off));
        assert!(!token_matches(TOKEN, &TOKEN[..63]));
        assert!(!token_matches(TOKEN, &format!("{TOKEN}0")));
        assert!(!token_matches(TOKEN, ""));
        assert!(!token_matches("", ""));
    }

    #[test]
    fn credentials_are_random_hex_and_roundtrip_through_the_file_format() {
        let first = ControlCredentials::generate().unwrap();
        let second = ControlCredentials::generate().unwrap();
        assert_eq!(first.token.len(), 64);
        assert!(first.token.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(first.token, second.token);

        let parsed = ControlCredentials::parse(&first.to_file_contents()).unwrap();
        assert!(parsed == first);

        for malformed in [
            "",
            "endpoint-only\n",
            &format!("\n{TOKEN}\n"),
            "endpoint\nshort\n",
            &format!("endpoint\n{TOKEN}\nextra\n"),
            &format!("endpoint\n{}\n", "z".repeat(64)),
        ] {
            assert!(
                matches!(
                    ControlCredentials::parse(malformed),
                    Err(AppError::Config(_))
                ),
                "{malformed:?}"
            );
        }
    }

    #[tokio::test]
    async fn status_with_the_right_token_answers_the_pid_and_keeps_running() {
        let (reply, stop_requested) = serve(
            format!("status {TOKEN}\n").as_bytes(),
            Duration::from_secs(5),
        )
        .await;
        assert_eq!(reply, "ok 4242\n");
        assert!(!stop_requested);
    }

    #[tokio::test]
    async fn stop_with_the_right_token_answers_and_requests_shutdown() {
        let (reply, stop_requested) =
            serve(format!("stop {TOKEN}\n").as_bytes(), Duration::from_secs(5)).await;
        assert_eq!(reply, "ok 4242\n");
        assert!(stop_requested);
    }

    #[tokio::test]
    async fn invalid_requests_are_denied_without_stopping() {
        let wrong_token = format!("stop {}\n", "f".repeat(64));
        let unknown_command = format!("restart {TOKEN}\n");
        let oversized = vec![b'a'; MAX_REQUEST_BYTES];
        let no_separator = b"stop\n".to_vec();
        for input in [
            wrong_token.as_bytes(),
            unknown_command.as_bytes(),
            oversized.as_slice(),
            no_separator.as_slice(),
            b"",
        ] {
            let (reply, stop_requested) = serve(input, Duration::from_millis(200)).await;
            assert_eq!(reply, "denied\n", "{input:?}");
            assert!(!stop_requested, "{input:?}");
        }
    }

    #[tokio::test]
    async fn a_silent_client_is_dropped_after_the_read_timeout() {
        let (_client, mut server) = duplex(1024);
        let (shutdown, _receiver) = watch::channel(false);

        let finished = tokio::time::timeout(
            Duration::from_secs(5),
            serve_connection_with_timeout(
                &mut server,
                TOKEN,
                1,
                &shutdown,
                Duration::from_millis(30),
            ),
        )
        .await;

        assert!(finished.is_ok(), "the connection must be released");
        assert!(!*shutdown.borrow());
    }

    #[test]
    fn cleanup_removes_pid_control_and_socket_files_and_ignores_missing_ones() {
        let dir = crate::server::test_support::TestDir::new();
        let names = runtime_file_names();
        for name in &names {
            std::fs::write(dir.path().join(name), "x").unwrap();
        }
        std::fs::write(dir.path().join("keep.txt"), "x").unwrap();

        remove_runtime_files_in(dir.path()).unwrap();
        for name in &names {
            assert!(!dir.path().join(name).exists(), "{name}");
        }
        assert!(dir.path().join("keep.txt").exists());

        remove_runtime_files_in(dir.path()).unwrap();
        remove_runtime_files_in(&dir.path().join("missing")).unwrap();
    }

    // Regression: a daemon that closed the connection without answering (shutting down) made `stop` fail with
    // "rejected the request".
    #[tokio::test]
    async fn a_connection_closed_without_an_answer_means_no_daemon() {
        let endpoint = transport::test_endpoint();
        let credentials = ControlCredentials {
            endpoint: endpoint.name().to_owned(),
            token: TOKEN.to_owned(),
        };
        let mut listener = transport::Listener::bind(&credentials.endpoint)
            .await
            .unwrap();
        let acceptor = tokio::spawn(async move {
            let stream = listener.accept().await;
            drop(stream);
        });

        let outcome = exchange(&credentials, ControlRequest::Stop).await;

        assert!(matches!(outcome, Ok(None)), "{outcome:?}");
        acceptor.await.unwrap();
    }

    #[tokio::test]
    async fn a_real_endpoint_answers_status_and_goes_silent_when_the_server_is_gone() {
        let endpoint = transport::test_endpoint();
        let credentials = ControlCredentials {
            endpoint: endpoint.name().to_owned(),
            token: TOKEN.to_owned(),
        };
        let server = ControlServer::bind(&credentials.endpoint).await.unwrap();
        let (shutdown, _receiver) = watch::channel(false);
        let task = tokio::spawn(server.run(TOKEN.to_owned(), 77, Arc::new(shutdown)));

        let answered = exchange(&credentials, ControlRequest::Status)
            .await
            .unwrap();
        assert_eq!(answered, Some(77));

        let wrong = ControlCredentials {
            token: "f".repeat(64),
            ..credentials.clone()
        };
        assert!(matches!(
            exchange(&wrong, ControlRequest::Stop).await,
            Err(AppError::Config(_))
        ));

        task.abort();
        let _ = task.await;
        assert_eq!(
            exchange(&credentials, ControlRequest::Status)
                .await
                .unwrap(),
            None
        );
    }
}
