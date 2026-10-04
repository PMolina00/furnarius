use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::servers::ports::PublishedPort;

/// Database and API representation of a managed game server.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameServer {
    pub id: i64,
    pub uuid: String,
    pub name: String,
    pub template_id: String,
    pub container_id: Option<String>,
    pub status: String,
    /// Last exit code reported by Docker; `None` while running or before the first exit.
    pub exit_code: Option<i64>,
    /// Primary host port.
    pub port: u16,
    /// Every published port; empty for servers deployed before port mappings were stored.
    pub ports: Vec<PublishedPort>,
    pub memory_mb: u64,
    pub cpu_shares: u32,
    /// Values of variables the template marks `secret` (or does not declare) are `null` in API responses.
    pub environment: serde_json::Value,
    pub created_at: String,
    pub updated_at: String,
}

/// Request payload to deploy a new game server container.
#[derive(Debug, Deserialize)]
pub struct CreateServerRequest {
    pub name: String,
    pub template_id: String,
    pub port: Option<u16>,
    pub memory_mb: Option<u64>,
    pub cpu_shares: Option<u32>,
    pub environment: Option<HashMap<String, String>>,
}

/// Query of `DELETE /api/servers/{uuid}`. Unknown fields are rejected so a misspelled option can never silently
/// keep or drop world data.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeleteServerQuery {
    #[serde(default)]
    pub delete_data: bool,
}

/// Request payload to change the resource limits of a deployed server; omitted fields keep their stored value.
/// Unknown fields are rejected so a misspelled field cannot silently do nothing.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateResourcesRequest {
    pub memory_mb: Option<u64>,
    pub cpu_shares: Option<u32>,
}

/// Hard memory limit and CPU weight of a server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServerResources {
    pub memory_mb: u64,
    pub cpu_shares: u32,
}

/// Server view with real-time Docker operational metrics.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameServerDetailed {
    #[serde(flatten)]
    pub server: GameServer,
    pub docker_status: Option<String>,
    pub running: bool,
    pub is_emulated: bool,
    pub emulation_layer: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::extract::Query;
    use axum::http::Uri;

    fn delete_data_of(uri: &str) -> bool {
        let uri: Uri = uri.parse().unwrap();
        Query::<DeleteServerQuery>::try_from_uri(&uri)
            .unwrap()
            .0
            .delete_data
    }

    // Safety default: a delete without the opt-in must never remove the world data.
    #[test]
    fn world_data_is_kept_unless_the_query_asks_to_delete_it() {
        assert!(!delete_data_of("/api/servers/s-1"));
        assert!(!delete_data_of("/api/servers/s-1?"));
        assert!(!delete_data_of("/api/servers/s-1?delete_data=false"));
        assert!(delete_data_of("/api/servers/s-1?delete_data=true"));
    }
}
