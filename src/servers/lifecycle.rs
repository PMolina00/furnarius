//! Keeping Docker containers and database rows consistent when one side of an operation fails.

use std::future::Future;
use tracing::{error, info, warn};

use crate::docker::{is_not_found, DockerManager};
use crate::error::AppError;
use crate::servers::model::ServerResources;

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

/// Applies new limits to the container and then stores them. Docker goes first so the stored values never claim
/// limits no container enforces; if storing fails, the container is put back to its previous limits and the
/// storage error is returned (a failed rollback is only logged, it must not hide the cause). A container that no
/// longer exists is a conflict: nothing can enforce the limits and the stored row stays as it was.
pub(crate) async fn update_then_persist<U, UFut, P, PFut>(
    container: &str,
    previous: ServerResources,
    desired: ServerResources,
    update: U,
    persist: P,
) -> Result<(), AppError>
where
    U: Fn(ServerResources) -> UFut,
    UFut: Future<Output = Result<(), AppError>>,
    P: FnOnce() -> PFut,
    PFut: Future<Output = Result<(), AppError>>,
{
    if let Err(err) = update(desired).await {
        return Err(if is_not_found(&err) {
            AppError::Conflict(
                "The server's container no longer exists in Docker; redeploy the server".into(),
            )
        } else {
            err
        });
    }

    let persist_error = match persist().await {
        Ok(()) => return Ok(()),
        Err(err) => err,
    };

    warn!(container = %container, error = %persist_error, "Saving the new resources failed; restoring the previous limits");
    if let Err(rollback_error) = update(previous).await {
        error!(container = %container, error = %rollback_error, "Could not restore the previous container limits; the container and the stored values differ until the next resource update");
    }
    Err(persist_error)
}

/// What happened to a container the caller asked to remove.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ContainerRemoval {
    Removed,
    /// Docker no longer knew the container, so nothing (including its volumes) could be removed through it.
    AlreadyGone,
}

/// A container that is already gone counts as removed; any other failure is kept.
pub(crate) fn container_removal_outcome(
    result: Result<(), AppError>,
    container_id: &str,
) -> Result<ContainerRemoval, AppError> {
    match result {
        Ok(()) => Ok(ContainerRemoval::Removed),
        Err(err) if is_not_found(&err) => {
            info!(container = %container_id, "Container was already gone");
            Ok(ContainerRemoval::AlreadyGone)
        }
        Err(err) => Err(err),
    }
}

/// Removes the server's container; an already missing container counts as removed.
pub(crate) async fn remove_container_if_present(
    docker: &DockerManager,
    container_id: &str,
    delete_volumes: bool,
) -> Result<ContainerRemoval, AppError> {
    container_removal_outcome(
        docker.remove_container(container_id, delete_volumes).await,
        container_id,
    )
}

/// World data is only reported as deleted when it was asked for and this very request removed the container;
/// a container that was already gone leaves its volumes behind.
pub(crate) fn world_data_deleted(requested: bool, removal: Option<ContainerRemoval>) -> bool {
    requested && removal == Some(ContainerRemoval::Removed)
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

    type UpdateCalls = Arc<std::sync::Mutex<Vec<ServerResources>>>;

    const PREVIOUS: ServerResources = ServerResources {
        memory_mb: 2048,
        cpu_shares: 1024,
    };
    const DESIRED: ServerResources = ServerResources {
        memory_mb: 4096,
        cpu_shares: 512,
    };

    /// Runs `update_then_persist` with scripted outcomes: the first update call returns `first_update`, the next
    /// one (the rollback) returns `rollback`. Returns the result, the resources of every update call and how many
    /// times `persist` ran.
    async fn run_update_then_persist(
        first_update: Result<(), AppError>,
        persist: Result<(), AppError>,
        rollback: Result<(), AppError>,
    ) -> (Result<(), AppError>, Vec<ServerResources>, usize) {
        let calls: UpdateCalls = Arc::default();
        let outcomes = Arc::new(std::sync::Mutex::new(vec![rollback, first_update]));
        let persists = Arc::new(AtomicUsize::new(0));
        let persist_counter = persists.clone();
        let recorded = calls.clone();

        let result = update_then_persist(
            "c-1",
            PREVIOUS,
            DESIRED,
            move |resources| {
                recorded.lock().unwrap().push(resources);
                let outcome = outcomes.lock().unwrap().pop().unwrap_or(Ok(()));
                async move { outcome }
            },
            || async move {
                persist_counter.fetch_add(1, Ordering::SeqCst);
                persist
            },
        )
        .await;

        let calls = calls.lock().unwrap().clone();
        (result, calls, persists.load(Ordering::SeqCst))
    }

    #[tokio::test]
    async fn successful_update_and_persist_apply_the_desired_resources_once() {
        let (result, calls, persists) = run_update_then_persist(Ok(()), Ok(()), Ok(())).await;
        assert!(result.is_ok());
        assert_eq!(calls, [DESIRED]);
        assert_eq!(persists, 1);
    }

    #[tokio::test]
    async fn docker_failure_is_returned_and_nothing_is_persisted() {
        let (result, calls, persists) =
            run_update_then_persist(Err(docker_error(500)), Ok(()), Ok(())).await;
        assert!(matches!(result, Err(AppError::Docker(_))));
        assert_eq!(calls, [DESIRED]);
        assert_eq!(persists, 0);
    }

    #[tokio::test]
    async fn missing_container_is_a_conflict_and_nothing_is_persisted() {
        let (result, calls, persists) =
            run_update_then_persist(Err(docker_error(404)), Ok(()), Ok(())).await;
        assert!(matches!(result, Err(AppError::Conflict(_))), "{result:?}");
        assert_eq!(calls, [DESIRED]);
        assert_eq!(persists, 0);
    }

    // Regression guard: a failed save must not leave the container with limits the database does not know.
    #[tokio::test]
    async fn failed_persist_restores_the_previous_limits_and_returns_the_cause() {
        let (result, calls, persists) =
            run_update_then_persist(Ok(()), Err(AppError::Conflict("db".into())), Ok(())).await;
        assert!(matches!(result, Err(AppError::Conflict(ref m)) if m == "db"));
        assert_eq!(calls, [DESIRED, PREVIOUS]);
        assert_eq!(persists, 1);
    }

    #[tokio::test]
    async fn failed_rollback_never_masks_the_persist_error() {
        let (result, calls, _) = run_update_then_persist(
            Ok(()),
            Err(AppError::Conflict("db".into())),
            Err(docker_error(500)),
        )
        .await;
        assert!(matches!(result, Err(AppError::Conflict(ref m)) if m == "db"));
        assert_eq!(calls, [DESIRED, PREVIOUS]);
    }

    #[test]
    fn removal_outcome_treats_a_missing_container_as_removed() {
        assert!(matches!(
            container_removal_outcome(Ok(()), "c-1"),
            Ok(ContainerRemoval::Removed)
        ));
        assert!(matches!(
            container_removal_outcome(Err(docker_error(404)), "c-1"),
            Ok(ContainerRemoval::AlreadyGone)
        ));
    }

    #[test]
    fn world_data_is_deleted_only_when_requested_and_the_container_was_removed() {
        use ContainerRemoval::{AlreadyGone, Removed};
        assert!(world_data_deleted(true, Some(Removed)));
        assert!(!world_data_deleted(true, Some(AlreadyGone)));
        assert!(!world_data_deleted(true, None));
        assert!(!world_data_deleted(false, Some(Removed)));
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
