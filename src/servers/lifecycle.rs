//! Keeping Docker containers and database rows consistent when one side of an operation fails.

use std::future::Future;
use tracing::{error, info, warn};

use crate::docker::{is_not_found, DockerManager};
use crate::error::AppError;

/// Runs `persist`; when it fails, runs `discard` (removal of the container created for this server) and returns
/// the original error. A failed cleanup is logged, never returned instead of the cause: the caller needs the
/// actionable error (e.g. a port conflict), not a secondary failure.
pub(crate) async fn persist_or_discard<T, P, D, DFut>(
    container: &str,
    persist: P,
    discard: D,
) -> Result<T, AppError>
where
    P: Future<Output = Result<T, AppError>>,
    D: FnOnce() -> DFut,
    DFut: Future<Output = Result<(), AppError>>,
{
    let persist_error = match persist.await {
        Ok(value) => return Ok(value),
        Err(err) => err,
    };

    warn!(container = %container, error = %persist_error, "Saving the server failed; removing the container created for it");
    if let Err(cleanup_error) = container_removal_outcome(discard().await, container) {
        error!(container = %container, error = %cleanup_error, "Could not remove the container created for a server that was not saved; remove it manually");
    }
    Err(persist_error)
}

/// A container that is already gone counts as removed; any other failure is kept.
pub(crate) fn container_removal_outcome(
    result: Result<(), AppError>,
    container_id: &str,
) -> Result<(), AppError> {
    match result {
        Err(err) if is_not_found(&err) => {
            info!(container = %container_id, "Container was already gone");
            Ok(())
        }
        other => other,
    }
}

/// Removes the server's container; an already missing container counts as removed.
pub(crate) async fn remove_container_if_present(
    docker: &DockerManager,
    container_id: &str,
) -> Result<(), AppError> {
    container_removal_outcome(docker.remove_container(container_id).await, container_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    fn docker_error(status_code: u16) -> AppError {
        AppError::Docker(bollard::errors::Error::DockerResponseServerError {
            status_code,
            message: "detail".into(),
        })
    }

    async fn run_persist_or_discard(
        persist: Result<u32, AppError>,
        discard: Result<(), AppError>,
    ) -> (Result<u32, AppError>, usize) {
        let discards = Arc::new(AtomicUsize::new(0));
        let counter = discards.clone();
        let result = persist_or_discard("c-1", async { persist }, || async move {
            counter.fetch_add(1, Ordering::SeqCst);
            discard
        })
        .await;
        (result, discards.load(Ordering::SeqCst))
    }

    #[tokio::test]
    async fn successful_persist_keeps_the_container() {
        let (result, discards) = run_persist_or_discard(Ok(7), Ok(())).await;
        assert!(matches!(result, Ok(7)));
        assert_eq!(discards, 0);
    }

    // Regression: a failed save used to leave the container behind holding the host ports.
    #[tokio::test]
    async fn failed_persist_discards_the_container_and_returns_the_cause() {
        let (result, discards) =
            run_persist_or_discard(Err(AppError::Conflict("x".into())), Ok(())).await;
        assert!(matches!(result, Err(AppError::Conflict(ref m)) if m == "x"));
        assert_eq!(discards, 1);
    }

    #[tokio::test]
    async fn failed_cleanup_never_masks_the_original_error() {
        let (result, discards) = run_persist_or_discard(
            Err(AppError::Conflict("x".into())),
            Err(AppError::Internal("y".into())),
        )
        .await;
        assert!(matches!(result, Err(AppError::Conflict(ref m)) if m == "x"));
        assert_eq!(discards, 1);
    }

    #[test]
    fn removal_outcome_treats_a_missing_container_as_removed() {
        assert!(container_removal_outcome(Ok(()), "c-1").is_ok());
        assert!(container_removal_outcome(Err(docker_error(404)), "c-1").is_ok());
    }

    // Regression: every removal error used to be ignored before the row was deleted.
    #[test]
    fn removal_outcome_keeps_other_errors() {
        for err in [
            docker_error(409),
            docker_error(500),
            AppError::Docker(std::io::Error::other("engine down").into()),
        ] {
            assert!(matches!(
                container_removal_outcome(Err(err), "c-1"),
                Err(AppError::Docker(_))
            ));
        }
    }
}
