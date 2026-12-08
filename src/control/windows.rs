//! Windows named pipe transport of the control channel (no protocol logic here).

use rand_core::{OsRng, RngCore};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};

use crate::auth::secret::encode_hex;
use crate::error::AppError;

/// `ERROR_PIPE_BUSY`: every instance of the pipe is serving another client; the next instance appears shortly.
const ERROR_PIPE_BUSY: i32 = 231;
const BUSY_RETRIES: u32 = 10;
const BUSY_RETRY_DELAY: Duration = Duration::from_millis(50);
/// How long the server waits for the client to take the reply before closing the pipe.
const CLIENT_CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

/// Pipe names are enumerable by any local user, so the name is random only to avoid collisions between
/// daemons; the control token is what authenticates.
pub(super) fn new_endpoint() -> Result<String, AppError> {
    let mut random = [0u8; 16];
    OsRng
        .try_fill_bytes(&mut random)
        .map_err(|err| AppError::Config(format!("Cannot generate the control endpoint: {err}")))?;
    Ok(format!(r"\\.\pipe\furnarius-{}", encode_hex(&random)))
}

pub(super) struct Listener {
    name: String,
    next: NamedPipeServer,
}

impl Listener {
    pub(super) async fn bind(endpoint: &str) -> std::io::Result<Self> {
        let next = ServerOptions::new()
            .first_pipe_instance(true)
            .reject_remote_clients(true)
            .create(endpoint)?;
        Ok(Self {
            name: endpoint.to_owned(),
            next,
        })
    }

    /// Waits for a client, then immediately creates the next instance so that the pipe never disappears between
    /// two clients.
    pub(super) async fn accept(&mut self) -> std::io::Result<NamedPipeServer> {
        self.next.connect().await?;
        let following = ServerOptions::new()
            .reject_remote_clients(true)
            .create(&self.name)?;
        Ok(std::mem::replace(&mut self.next, following))
    }
}

pub(super) async fn connect(endpoint: &str) -> std::io::Result<NamedPipeClient> {
    let mut attempts = 0;
    loop {
        match ClientOptions::new().open(endpoint) {
            Err(err) if err.raw_os_error() == Some(ERROR_PIPE_BUSY) && attempts < BUSY_RETRIES => {
                attempts += 1;
                tokio::time::sleep(BUSY_RETRY_DELAY).await;
            }
            other => return other,
        }
    }
}

/// Closing a pipe server handle discards what the client has not read yet, so wait for the client to hang up
/// (it does so right after reading the reply) before the handle is dropped.
pub(super) async fn finish(stream: &mut NamedPipeServer) {
    let mut buffer = [0u8; 1];
    let _ = tokio::time::timeout(CLIENT_CLOSE_TIMEOUT, stream.read(&mut buffer)).await;
}

#[cfg(test)]
pub(super) struct TestEndpoint {
    name: String,
}

#[cfg(test)]
impl TestEndpoint {
    pub(super) fn name(&self) -> &str {
        &self.name
    }
}

#[cfg(test)]
pub(super) fn test_endpoint() -> TestEndpoint {
    TestEndpoint {
        name: format!(r"\\.\pipe\furnarius-test-{}", uuid::Uuid::new_v4().simple()),
    }
}
