//! Live container state for the server list, read with one Docker call for many containers.

use std::collections::HashMap;

use bollard::models::{ContainerSummary, ContainerSummaryStateEnum};
use bollard::query_parameters::ListContainersOptions;

use super::DockerManager;
use crate::error::AppError;

/// What Docker currently reports for one container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerLiveState {
    /// Lowercased Docker state (`running`, `exited`, ...).
    pub status: String,
    pub running: bool,
}

impl DockerManager {
    /// Live state of the given containers, keyed by full container id. Containers Docker does not know are absent
    /// from the map.
    pub async fn container_states(
        &self,
        container_ids: &[String],
    ) -> Result<HashMap<String, ContainerLiveState>, AppError> {
        if container_ids.is_empty() {
            return Ok(HashMap::new());
        }

        let options = ListContainersOptions {
            all: true,
            filters: Some(HashMap::from([("id".to_owned(), container_ids.to_vec())])),
            ..Default::default()
        };
        let summaries = self.client()?.list_containers(Some(options)).await?;
        Ok(live_states_from_summaries(summaries))
    }
}

/// States by container id. The `id` filter matches prefixes, so callers look results up by exact id.
pub(crate) fn live_states_from_summaries(
    summaries: Vec<ContainerSummary>,
) -> HashMap<String, ContainerLiveState> {
    summaries
        .into_iter()
        .filter_map(|summary| {
            let id = summary.id?;
            let status = match summary.state {
                None => "unknown".to_owned(),
                Some(ContainerSummaryStateEnum::EMPTY) => "empty".to_owned(),
                Some(state) => state.to_string(),
            };
            // Docker reports `State.Running` as true while a container is paused or restarting too.
            let running = matches!(status.as_str(), "running" | "paused" | "restarting");
            Some((id, ContainerLiveState { status, running }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(id: Option<&str>, state: Option<&str>) -> ContainerSummary {
        ContainerSummary {
            id: id.map(str::to_owned),
            state: state.map(|state| state.parse().expect("known Docker state")),
            ..Default::default()
        }
    }

    #[test]
    fn running_paused_and_restarting_are_running_and_the_rest_are_not() {
        let summaries = [
            "running",
            "paused",
            "restarting",
            "exited",
            "created",
            "dead",
        ]
        .iter()
        .map(|state| summary(Some(state), Some(state)))
        .collect();

        let states = live_states_from_summaries(summaries);

        for state in ["running", "paused", "restarting"] {
            assert!(states[state].running, "{state}");
        }
        for state in ["exited", "created", "dead"] {
            assert!(!states[state].running, "{state}");
        }
        assert_eq!(states["paused"].status, "paused");
    }

    #[test]
    fn status_uses_dockers_lowercase_name() {
        let states = live_states_from_summaries(vec![summary(Some("c-1"), Some("running"))]);

        assert_eq!(
            states["c-1"],
            ContainerLiveState {
                status: "running".to_owned(),
                running: true
            }
        );
    }

    #[test]
    fn missing_and_empty_states_keep_the_names_inspect_used() {
        let states = live_states_from_summaries(vec![
            summary(Some("none"), None),
            summary(Some("blank"), Some("")),
            summary(None, Some("running")),
        ]);

        assert_eq!(states.len(), 2);
        assert_eq!(states["none"].status, "unknown");
        assert_eq!(states["blank"].status, "empty");
        assert!(!states["none"].running && !states["blank"].running);
    }

    #[tokio::test]
    async fn no_container_ids_means_no_docker_call() {
        let docker = DockerManager::unreachable_for_tests().unwrap();

        let states = docker.container_states(&[]).await;

        assert!(
            matches!(states, Ok(ref map) if map.is_empty()),
            "{states:?}"
        );
    }
}
