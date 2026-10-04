//! Unix socket transport of the control channel (no protocol logic here).

use std::os::unix::fs::PermissionsExt;
use tokio::net::{UnixListener, UnixStream};

use super::{runtime_file, SOCKET_FILE_NAME};
use crate::error::AppError;

pub(super) fn new_endpoint() -> Result<String, AppError> {
    Ok(runtime_file(SOCKET_FILE_NAME)
        .to_string_lossy()
        .into_owned())
}

pub(super) struct Listener {
    inner: UnixListener,
}

impl Listener {
    /// The file-system calls run in `spawn_blocking`; the std listener is then handed to tokio.
    pub(super) async fn bind(endpoint: &str) -> std::io::Result<Self> {
        let path = endpoint.to_owned();
        let std_listener = tokio::task::spawn_blocking(move || {
            // A socket file left by a crashed daemon would make `bind` fail with "address in use"; the caller
            // has already checked that no daemon answers on it.
            match std::fs::remove_file(&path) {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(err),
            }
            let listener = std::os::unix::net::UnixListener::bind(&path)?;
            // Owner only. The token is what actually authenticates, so the short window before this call is
            // harmless.
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
            listener.set_nonblocking(true)?;
            Ok(listener)
        })
        .await
        .map_err(std::io::Error::other)??;
        Ok(Self {
            inner: UnixListener::from_std(std_listener)?,
        })
    }

    pub(super) async fn accept(&mut self) -> std::io::Result<UnixStream> {
        let (stream, _address) = self.inner.accept().await?;
        Ok(stream)
    }
}

pub(super) async fn connect(endpoint: &str) -> std::io::Result<UnixStream> {
    UnixStream::connect(endpoint).await
}

/// Nothing to wait for: closing a Unix socket delivers the buffered reply.
pub(super) async fn finish(_stream: &mut UnixStream) {}

#[cfg(test)]
pub(super) struct TestEndpoint {
    name: String,
    _dir: crate::server::test_support::TestDir,
}

#[cfg(test)]
impl TestEndpoint {
    pub(super) fn name(&self) -> &str {
        &self.name
    }
}

#[cfg(test)]
pub(super) fn test_endpoint() -> TestEndpoint {
    let dir = crate::server::test_support::TestDir::new();
    let name = dir.path().join("test.sock").to_string_lossy().into_owned();
    TestEndpoint { name, _dir: dir }
}
