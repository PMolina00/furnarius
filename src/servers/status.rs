//! Pure rules that turn Docker facts (events, inspect results) into changes of a server's stored status.

use std::time::Duration;

use bollard::models::{EventMessage, EventMessageTypeEnum};

use crate::docker::{is_not_found, ContainerStatusInfo};
use crate::error::AppError;

/// Server state as stored in `servers.status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerStatus {
    Created,
    Running,
    Restarting,
    Paused,
    Stopped,
    /// The container no longer exists in Docker (removed outside Hornero).
    Missing,
}

impl ServerStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            ServerStatus::Created => "created",
            ServerStatus::Running => "running",
            ServerStatus::Restarting => "restarting",
            ServerStatus::Paused => "paused",
            ServerStatus::Stopped => "stopped",
            ServerStatus::Missing => "missing",
        }
    }
}

/// How a status change treats the stored exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitCodeUpdate {
    Keep,
    Set(Option<i64>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusChange {
    pub status: ServerStatus,
    pub exit_code: ExitCodeUpdate,
}

/// Docker container events Hornero follows (anything else cannot change a server's status). `stop`, `kill` and
/// `restart` always come with a `die`/`start`, so following those alone avoids double writes.
pub const FOLLOWED_EVENTS: [&str; 5] = ["start", "die", "pause", "unpause", "destroy"];

/// Status change carried by a Docker event, with the id of the container it concerns.
pub fn change_from_event(event: &EventMessage) -> Option<(String, StatusChange)> {
    if event.typ != Some(EventMessageTypeEnum::CONTAINER) {
        return None;
    }
    let actor = event.actor.as_ref()?;
    let container_id = actor.id.as_deref().filter(|id| !id.is_empty())?;

    let change = match event.action.as_deref()? {
        "start" => clearing_exit_code(ServerStatus::Running),
        "die" => StatusChange {
            status: ServerStatus::Stopped,
            exit_code: ExitCodeUpdate::Set(
                actor
                    .attributes
                    .as_ref()
                    .and_then(|attributes| attributes.get("exitCode"))
                    .and_then(|code| code.parse::<i64>().ok()),
            ),
        },
        "pause" => keeping_exit_code(ServerStatus::Paused),
        "unpause" => keeping_exit_code(ServerStatus::Running),
        "destroy" => keeping_exit_code(ServerStatus::Missing),
        _ => return None,
    };
    Some((container_id.to_owned(), change))
}

/// Status change implied by inspecting a container (startup and reconnection reconciliation). `None` leaves the
/// row alone: the container state is unknown or Docker could not answer.
pub fn change_from_inspect(result: &Result<ContainerStatusInfo, AppError>) -> Option<StatusChange> {
    let info = match result {
        Ok(info) => info,
        Err(err) if is_not_found(err) => return Some(keeping_exit_code(ServerStatus::Missing)),
        Err(_) => return None,
    };

    let change = match info.status.as_str() {
        "running" => clearing_exit_code(ServerStatus::Running),
        "restarting" => StatusChange {
            status: ServerStatus::Restarting,
            exit_code: ExitCodeUpdate::Set(info.exit_code),
        },
        "paused" => keeping_exit_code(ServerStatus::Paused),
        "created" => clearing_exit_code(ServerStatus::Created),
        "exited" | "dead" => StatusChange {
            status: ServerStatus::Stopped,
            exit_code: ExitCodeUpdate::Set(info.exit_code),
        },
        "removing" => keeping_exit_code(ServerStatus::Missing),
        _ => return None,
    };
    Some(change)
}

fn keeping_exit_code(status: ServerStatus) -> StatusChange {
    StatusChange {
        status,
        exit_code: ExitCodeUpdate::Keep,
    }
}

/// A running (or never started) container has no meaningful last exit.
fn clearing_exit_code(status: ServerStatus) -> StatusChange {
    StatusChange {
        status,
        exit_code: ExitCodeUpdate::Set(None),
    }
}

const RETRY_BASE_MS: u64 = 1_000;
const RETRY_CAP_MS: u64 = 60_000;

/// Delay before reconnecting to the events stream: 1 s doubling per attempt up to 60 s, plus up to 25 % jitter.
/// Integer arithmetic only: float `Duration` helpers panic on non-finite values.
pub fn sync_retry_delay(attempt: u32, jitter_ms: u64) -> Duration {
    let base_ms = RETRY_BASE_MS
        .saturating_mul(2u64.checked_pow(attempt).unwrap_or(u64::MAX))
        .min(RETRY_CAP_MS);
    Duration::from_millis(base_ms.saturating_add(jitter_ms.min(base_ms / 4)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bollard::models::EventActor;
    use std::collections::HashMap;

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
            container_id: "c-1".into(),
            status: status.into(),
            running: status == "running",
            exit_code,
            started_at: None,
            finished_at: None,
        }
    }

    fn docker_error(status_code: u16) -> AppError {
        AppError::Docker(bollard::errors::Error::DockerResponseServerError {
            status_code,
            message: "boom".into(),
        })
    }

    fn change(status: ServerStatus, exit_code: ExitCodeUpdate) -> Option<StatusChange> {
        Some(StatusChange { status, exit_code })
    }

    fn from_event(event: &EventMessage) -> Option<StatusChange> {
        change_from_event(event).map(|(_, change)| change)
    }

    fn from_inspect(status: &str, exit_code: Option<i64>) -> Option<StatusChange> {
        change_from_inspect(&Ok(info(status, exit_code)))
    }

    #[test]
    fn status_strings_match_what_the_database_has_always_stored() {
        let expected = [
            (ServerStatus::Created, "created"),
            (ServerStatus::Running, "running"),
            (ServerStatus::Restarting, "restarting"),
            (ServerStatus::Paused, "paused"),
            (ServerStatus::Stopped, "stopped"),
            (ServerStatus::Missing, "missing"),
        ];
        for (status, text) in expected {
            assert_eq!(status.as_str(), text);
        }
    }

    #[test]
    fn start_pause_unpause_and_destroy_events_map_to_statuses() {
        assert_eq!(
            change_from_event(&event("start", "c-1", None)),
            Some((
                "c-1".to_owned(),
                StatusChange {
                    status: ServerStatus::Running,
                    exit_code: ExitCodeUpdate::Set(None)
                }
            ))
        );
        assert_eq!(
            from_event(&event("pause", "c-1", None)),
            change(ServerStatus::Paused, ExitCodeUpdate::Keep)
        );
        assert_eq!(
            from_event(&event("unpause", "c-1", None)),
            change(ServerStatus::Running, ExitCodeUpdate::Keep)
        );
        assert_eq!(
            from_event(&event("destroy", "c-1", None)),
            change(ServerStatus::Missing, ExitCodeUpdate::Keep)
        );
    }

    #[test]
    fn die_event_carries_the_exit_code_when_it_is_a_number() {
        for (attribute, expected) in [
            (Some("137"), Some(137)),
            (Some("0"), Some(0)),
            (None, None),
            (Some("abc"), None),
        ] {
            assert_eq!(
                from_event(&event("die", "c-1", attribute)),
                change(ServerStatus::Stopped, ExitCodeUpdate::Set(expected)),
                "exitCode attribute {attribute:?}"
            );
        }
    }

    #[test]
    fn events_that_cannot_change_a_status_are_ignored() {
        for action in ["stop", "kill", "restart", "exec_start: sh"] {
            assert_eq!(
                change_from_event(&event(action, "c-1", None)),
                None,
                "{action}"
            );
        }

        let mut no_action = event("start", "c-1", None);
        no_action.action = None;
        assert_eq!(change_from_event(&no_action), None);

        let mut image = event("start", "c-1", None);
        image.typ = Some(EventMessageTypeEnum::IMAGE);
        assert_eq!(change_from_event(&image), None);

        let mut no_actor = event("start", "c-1", None);
        no_actor.actor = None;
        assert_eq!(change_from_event(&no_actor), None);

        assert_eq!(change_from_event(&event("start", "", None)), None);
    }

    #[test]
    fn inspect_results_map_to_statuses_and_exit_codes() {
        use ExitCodeUpdate::{Keep, Set};
        let cases = [
            ("running", Some(0), ServerStatus::Running, Set(None)),
            (
                "restarting",
                Some(1),
                ServerStatus::Restarting,
                Set(Some(1)),
            ),
            ("paused", Some(0), ServerStatus::Paused, Keep),
            ("created", Some(0), ServerStatus::Created, Set(None)),
            ("exited", Some(143), ServerStatus::Stopped, Set(Some(143))),
            ("dead", Some(1), ServerStatus::Stopped, Set(Some(1))),
            ("removing", None, ServerStatus::Missing, Keep),
        ];
        for (docker_status, exit_code, status, update) in cases {
            assert_eq!(
                from_inspect(docker_status, exit_code),
                change(status, update),
                "{docker_status}"
            );
        }
        assert_eq!(from_inspect("empty", None), None);
        assert_eq!(from_inspect("unknown", None), None);
    }

    #[test]
    fn inspect_not_found_means_missing_and_other_errors_change_nothing() {
        assert_eq!(
            change_from_inspect(&Err(docker_error(404))),
            change(ServerStatus::Missing, ExitCodeUpdate::Keep)
        );
        assert_eq!(change_from_inspect(&Err(docker_error(500))), None);
        assert_eq!(
            change_from_inspect(&Err(AppError::Docker(
                bollard::errors::Error::RequestTimeoutError
            ))),
            None
        );
        assert_eq!(
            change_from_inspect(&Err(AppError::Internal("x".into()))),
            None
        );
    }

    #[test]
    fn retry_delay_doubles_up_to_the_cap_without_overflowing() {
        let delay = |attempt| sync_retry_delay(attempt, 0);
        assert_eq!(delay(0), Duration::from_secs(1));
        assert_eq!(delay(1), Duration::from_secs(2));
        assert_eq!(delay(5), Duration::from_secs(32));
        assert_eq!(delay(6), Duration::from_secs(60));
        assert_eq!(delay(u32::MAX), Duration::from_secs(60));
    }

    #[test]
    fn retry_jitter_is_capped_at_a_quarter_of_the_delay() {
        assert_eq!(sync_retry_delay(0, 10_000), Duration::from_millis(1_250));
        assert_eq!(sync_retry_delay(6, 5_000), Duration::from_millis(65_000));
        assert_eq!(sync_retry_delay(6, 100_000), Duration::from_millis(75_000));
    }
}
