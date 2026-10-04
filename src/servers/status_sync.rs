//! Keeps `servers.status` and `servers.exit_code` in line with Docker without polling: on every connection to
//! Docker it opens the events stream from a cursor taken *before* reconciling, inspects every server once, then
//! applies events as they arrive. Events replayed from the cursor are newer than or equal to the snapshot, so
//! applying them after it converges on the real state.

use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bollard::models::EventMessage;
use futures_util::{Stream, StreamExt};
use rand_core::{OsRng, RngCore};
use tracing::{info, warn};

use crate::db::DbPool;
use crate::docker::{is_unreachable, ContainerStatusInfo};
use crate::error::AppError;
use crate::server::AppState;
use crate::servers::status::{change_from_event, change_from_inspect, sync_retry_delay};
use crate::servers::store;

/// A connection that stayed up this long resets the reconnection backoff.
const STABLE_CONNECTION: Duration = Duration::from_secs(60);

/// Runs forever (spawned once at startup); never returns errors, only logs them. When Docker is unreachable it
/// keeps retrying with exponential backoff and jitter, so at most one warning per attempt reaches the log.
pub async fn run(state: Arc<AppState>) {
    let mut attempt: u32 = 0;
    loop {
        // One second of margin: Docker's `since` cursor has one-second resolution.
        let since = chrono::Utc::now().timestamp().saturating_sub(1);
        let connected_at = Instant::now();

        let reconciled = reconcile_all(
            &state.db,
            |container_id| {
                let docker = state.docker.clone();
                async move { docker.inspect_container(&container_id).await }
            },
            &now_rfc3339(),
        )
        .await;
        let docker_unreachable = match reconciled {
            Ok(changed) => {
                info!(changed, "Reconciled server status with Docker");
                false
            }
            Err(err) => {
                warn!(error = %err, "Could not reconcile server status with Docker");
                is_unreachable(&err)
            }
        };

        // With Docker down the events stream would only repeat the same failure, so go straight to the backoff.
        if !docker_unreachable {
            match follow_events(&state.db, state.docker.container_events(since)).await {
                EventsEnd::Ended => warn!("Docker events stream ended; reconnecting"),
                EventsEnd::Failed(err) => {
                    warn!(error = %err, "Docker events stream failed; reconnecting")
                }
            }
        }

        if connected_at.elapsed() >= STABLE_CONNECTION {
            attempt = 0;
        }
        let base = sync_retry_delay(attempt, 0);
        let quarter_ms = u64::try_from(base.as_millis()).unwrap_or(u64::MAX) / 4;
        tokio::time::sleep(sync_retry_delay(attempt, jitter_ms(quarter_ms))).await;
        attempt = attempt.saturating_add(1);
    }
}

/// Inspects every server's container and applies the implied status; returns how many rows changed.
/// A container that cannot be inspected (other than "not found") is left unchanged and logged, except when Docker
/// itself is unreachable: that error is returned at once instead of being repeated for every server.
pub(crate) async fn reconcile_all<F, Fut>(
    db: &DbPool,
    inspect: F,
    now: &str,
) -> Result<usize, AppError>
where
    F: Fn(String) -> Fut,
    Fut: Future<Output = Result<ContainerStatusInfo, AppError>>,
{
    let mut changed = 0;
    for container_id in store::container_ids(db).await? {
        let inspected = inspect(container_id.clone()).await;
        let Some(change) = change_from_inspect(&inspected) else {
            if let Err(err) = inspected {
                if is_unreachable(&err) {
                    return Err(err);
                }
                warn!(container = %container_id, error = %err, "Could not inspect container; keeping its stored status");
            }
            continue;
        };
        if store::apply_status_change(db, &container_id, change, now).await? {
            changed += 1;
        }
    }
    Ok(changed)
}

/// Why following the events stream stopped.
#[derive(Debug)]
pub(crate) enum EventsEnd {
    Ended,
    Failed(AppError),
}

/// Applies events until the stream ends or fails. DB errors on a single event are logged and skipped.
pub(crate) async fn follow_events<S>(db: &DbPool, events: S) -> EventsEnd
where
    S: Stream<Item = Result<EventMessage, bollard::errors::Error>>,
{
    let mut events = std::pin::pin!(events);
    while let Some(next) = events.next().await {
        let event = match next {
            Ok(event) => event,
            Err(err) => return EventsEnd::Failed(err.into()),
        };
        let Some((container_id, change)) = change_from_event(&event) else {
            continue;
        };
        match store::apply_status_change(db, &container_id, change, &now_rfc3339()).await {
            Ok(true) => {
                info!(container = %container_id, status = change.status.as_str(), "Server status updated from Docker")
            }
            Ok(false) => {}
            Err(err) => {
                warn!(container = %container_id, error = %err, "Could not store a server status change")
            }
        }
    }
    EventsEnd::Ended
}

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// Random jitter in milliseconds up to `bound`, from the OS RNG (0 if it fails, which only removes jitter).
fn jitter_ms(bound: u64) -> u64 {
    let mut bytes = [0u8; 8];
    if OsRng.try_fill_bytes(&mut bytes).is_err() {
        return 0;
    }
    u64::from_le_bytes(bytes) % bound.saturating_add(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::init_db;
    use crate::server::test_support::insert_server_row;
    use bollard::models::{EventActor, EventMessageTypeEnum};
    use futures_util::stream;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn event(action: &str, id: &str, exit_code: Option<&str>) -> EventMessage {
        EventMessage {
            typ: Some(EventMessageTypeEnum::CONTAINER),
            action: Some(action.to_owned()),
            actor: Some(EventActor {
                id: Some(id.to_owned()),
                attributes: exit_code
                    .map(|code| HashMap::from([("exitCode".to_owned(), code.to_owned())])),
            }),
            ..Default::default()
        }
    }

    fn info(status: &str, exit_code: Option<i64>) -> ContainerStatusInfo {
        ContainerStatusInfo {
            status: status.into(),
            exit_code,
        }
    }

    fn docker_error(status_code: u16) -> AppError {
        AppError::Docker(bollard::errors::Error::DockerResponseServerError {
            status_code,
            message: "boom".into(),
        })
    }

    async fn row(db: &DbPool, container_id: &str) -> (String, Option<i64>) {
        sqlx::query_as("SELECT status, exit_code FROM servers WHERE container_id = ?")
            .bind(container_id)
            .fetch_one(db)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn reconcile_corrects_stale_rows_and_leaves_uninspectable_ones() {
        let db = init_db("sqlite::memory:").await.unwrap();
        insert_server_row(&db, "u-1", Some("c-run"), "stopped").await;
        insert_server_row(&db, "u-2", Some("c-gone"), "running").await;
        insert_server_row(&db, "u-3", Some("c-err"), "running").await;

        let changed = reconcile_all(
            &db,
            |container_id| async move {
                match container_id.as_str() {
                    "c-run" => Ok(info("running", Some(0))),
                    "c-gone" => Err(docker_error(404)),
                    _ => Err(docker_error(500)),
                }
            },
            "now",
        )
        .await
        .unwrap();

        assert_eq!(changed, 2);
        assert_eq!(row(&db, "c-run").await, ("running".to_owned(), None));
        assert_eq!(row(&db, "c-gone").await, ("missing".to_owned(), None));
        assert_eq!(row(&db, "c-err").await, ("running".to_owned(), None));
    }

    // Regression: with Docker down, every server produced its own warning.
    #[tokio::test]
    async fn reconcile_stops_at_the_first_unreachable_docker_error() {
        let db = init_db("sqlite::memory:").await.unwrap();
        insert_server_row(&db, "u-1", Some("c-1"), "running").await;
        insert_server_row(&db, "u-2", Some("c-2"), "running").await;
        insert_server_row(&db, "u-3", Some("c-3"), "running").await;
        let calls = AtomicUsize::new(0);

        let result = reconcile_all(
            &db,
            |_| {
                calls.fetch_add(1, Ordering::SeqCst);
                async {
                    Err(AppError::Docker(bollard::errors::Error::from(
                        std::io::Error::other("connection refused"),
                    )))
                }
            },
            "now",
        )
        .await;

        assert!(matches!(result, Err(AppError::Docker(_))), "{result:?}");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        for container in ["c-1", "c-2", "c-3"] {
            assert_eq!(row(&db, container).await, ("running".to_owned(), None));
        }
    }

    #[tokio::test]
    async fn reconcile_without_servers_never_inspects() {
        let db = init_db("sqlite::memory:").await.unwrap();
        let calls = AtomicUsize::new(0);

        let changed = reconcile_all(
            &db,
            |_| {
                calls.fetch_add(1, Ordering::SeqCst);
                async { Ok(info("running", None)) }
            },
            "now",
        )
        .await
        .unwrap();

        assert_eq!(changed, 0);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn events_are_applied_in_order() {
        let db = init_db("sqlite::memory:").await.unwrap();
        insert_server_row(&db, "u-1", Some("c-1"), "running").await;
        let events = stream::iter([
            Ok(event("die", "c-1", Some("1"))),
            Ok(event("start", "c-1", None)),
            Ok(event("die", "c-1", Some("0"))),
        ]);

        let end = follow_events(&db, events).await;

        assert!(matches!(end, EventsEnd::Ended), "{end:?}");
        assert_eq!(row(&db, "c-1").await, ("stopped".to_owned(), Some(0)));
    }

    #[tokio::test]
    async fn unknown_containers_and_ignored_events_are_harmless() {
        let db = init_db("sqlite::memory:").await.unwrap();
        insert_server_row(&db, "u-1", Some("c-1"), "running").await;
        let events = stream::iter([
            Ok(event("die", "c-unknown", Some("1"))),
            Ok(event("exec_start: x", "c-1", None)),
        ]);

        let end = follow_events(&db, events).await;

        assert!(matches!(end, EventsEnd::Ended), "{end:?}");
        assert_eq!(row(&db, "c-1").await, ("running".to_owned(), None));
    }

    #[tokio::test]
    async fn a_failing_stream_reports_the_failure_after_applying_earlier_events() {
        let db = init_db("sqlite::memory:").await.unwrap();
        insert_server_row(&db, "u-1", Some("c-1"), "stopped").await;
        let broken = bollard::errors::Error::from(std::io::Error::other("connection reset"));
        let events = stream::iter([Ok(event("start", "c-1", None)), Err(broken)]);

        let end = follow_events(&db, events).await;

        assert!(
            matches!(end, EventsEnd::Failed(AppError::Docker(_))),
            "{end:?}"
        );
        assert_eq!(row(&db, "c-1").await, ("running".to_owned(), None));
    }

    #[test]
    fn jitter_stays_within_its_bound() {
        assert_eq!(jitter_ms(0), 0);
        assert!((0..100).all(|_| jitter_ms(250) <= 250));
    }
}
