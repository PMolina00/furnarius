//! Docker liveness check of the public health endpoint: bounded in time and cached briefly, so neither a hung
//! Docker socket nor a flood of unauthenticated requests can tie up the daemon or the Docker API.
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::docker::DockerManager;

pub(crate) const HEALTH_CHECK_TIMEOUT: Duration = Duration::from_secs(2);
pub(crate) const HEALTH_CACHE_TTL: Duration = Duration::from_secs(5);

#[derive(Clone, Default)]
pub struct HealthCache {
    // tokio Mutex held across the Docker call on purpose: concurrent requests wait for the one in-flight check
    // instead of starting their own (single flight).
    last: Arc<tokio::sync::Mutex<Option<HealthSample>>>,
}

#[derive(Clone, Copy, Debug)]
struct HealthSample {
    checked_at: Instant,
    docker_reachable: bool,
}

impl HealthCache {
    /// Whether Docker answered a ping within `timeout`, reusing a result younger than `HEALTH_CACHE_TTL`.
    pub async fn docker_reachable(&self, docker: &DockerManager, timeout: Duration) -> bool {
        let mut last = self.last.lock().await;
        if let Some(reachable) = fresh_sample(*last, Instant::now()) {
            return reachable;
        }
        let docker_reachable = matches!(
            tokio::time::timeout(timeout, docker.ping()).await,
            Ok(Ok(()))
        );
        *last = Some(HealthSample {
            checked_at: Instant::now(),
            docker_reachable,
        });
        docker_reachable
    }
}

/// Cached value when it is still fresh. A clock that went backwards counts as stale.
fn fresh_sample(sample: Option<HealthSample>, now: Instant) -> Option<bool> {
    let sample = sample?;
    let age = now.checked_duration_since(sample.checked_at)?;
    (age < HEALTH_CACHE_TTL).then_some(sample.docker_reachable)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_aged(seconds: u64, now: Instant, docker_reachable: bool) -> Option<HealthSample> {
        now.checked_sub(Duration::from_secs(seconds))
            .map(|checked_at| HealthSample {
                checked_at,
                docker_reachable,
            })
    }

    #[test]
    fn samples_are_fresh_only_before_the_ttl() {
        let now = Instant::now() + Duration::from_secs(60);
        assert_eq!(fresh_sample(None, now), None);
        assert_eq!(fresh_sample(sample_aged(4, now, true), now), Some(true));
        assert_eq!(fresh_sample(sample_aged(4, now, false), now), Some(false));
        assert_eq!(fresh_sample(sample_aged(5, now, true), now), None);
        assert_eq!(fresh_sample(sample_aged(6, now, true), now), None);
    }

    #[test]
    fn a_sample_from_the_future_is_stale() {
        let now = Instant::now();
        let sample = HealthSample {
            checked_at: now + Duration::from_secs(1),
            docker_reachable: true,
        };
        assert_eq!(fresh_sample(Some(sample), now), None);
    }

    #[tokio::test]
    async fn a_hanging_docker_is_reported_unreachable_after_the_timeout() {
        let docker = DockerManager::hanging_for_tests().unwrap();
        let cache = HealthCache::default();
        let check = cache.docker_reachable(&docker, Duration::from_millis(50));
        let reachable = tokio::time::timeout(Duration::from_secs(5), check)
            .await
            .expect("the health check must be bounded by its own timeout");
        assert!(!reachable);
    }

    #[tokio::test]
    async fn a_fresh_result_is_reused_without_asking_docker_again() {
        let docker = DockerManager::hanging_for_tests().unwrap();
        let cache = HealthCache::default();
        assert!(
            !cache
                .docker_reachable(&docker, Duration::from_millis(50))
                .await
        );

        // A second real check would take the full 50 ms timeout, longer than this bound.
        let second = cache.docker_reachable(&docker, Duration::from_millis(50));
        let reachable = tokio::time::timeout(Duration::from_millis(20), second)
            .await
            .expect("the cached result must be returned immediately");
        assert!(!reachable);
    }

    #[tokio::test]
    async fn an_unreachable_docker_is_reported_unreachable() {
        let docker = DockerManager::unreachable_for_tests().unwrap();
        let reachable = HealthCache::default()
            .docker_reachable(&docker, Duration::from_secs(2))
            .await;
        assert!(!reachable);
    }
}
