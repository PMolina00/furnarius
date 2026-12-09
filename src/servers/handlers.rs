use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::Json;
use chrono::Utc;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use tracing::{info, warn};
use uuid::Uuid;

use crate::auth::{AuthUser, Permission};
use crate::docker::{ContainerLiveState, DockerManager};
use crate::error::{AppError, AppJson};
use crate::server::AppState;
use crate::servers::lifecycle::{
    persist_or_discard, remove_container_if_present, update_then_persist, world_data_deleted,
};
use crate::servers::model::{
    CreateServerRequest, DeleteServerQuery, GameServer, GameServerDetailed, ServerResources,
    UpdateResourcesRequest,
};
use crate::servers::secrets::mask_secret_environment;
use crate::servers::status::ServerStatus;
use crate::servers::{ports, store, validation};
use crate::templates::model::{GameTemplate, StopTimeout};

/// Handler for POST /api/servers - Deploys a new game server container
pub async fn create_server_handler(
    AuthUser(user): AuthUser,
    State(state): State<Arc<AppState>>,
    AppJson(payload): AppJson<CreateServerRequest>,
) -> Result<Json<GameServerDetailed>, AppError> {
    user.require(Permission::CreateServer)?;

    // 1. Resolve Game Template based on host CPU architecture
    let resolved = state
        .templates
        .resolve_for_host(&payload.template_id, state.arch)
        .await?;
    let template = &resolved.template;

    // 2. Map the requested host port onto every port the template declares and reject host ports used by
    //    another server. Done before the Docker `info()` call below so an unusable port never reaches Docker.
    let port_plan = ports::plan_port_bindings(payload.port, template)?;
    store::ensure_host_ports_available(&state.db, &port_plan.bindings).await?;

    // 3. Validate and bound every input before any container-mutating Docker call
    //    (Rule 3.3; the memory ceiling comes from the Docker host's RAM, Rule 2.5)
    let host_memory_bytes = state.docker.host_memory_bytes().await?;
    let validated = validation::validate_create_request(&payload, template, host_memory_bytes)?;

    let server_uuid_value = Uuid::new_v4();
    let server_uuid = server_uuid_value.to_string();
    let container_name = container_name_for(&server_uuid_value);

    // 4. Create container in Docker daemon (Rule 2.1: pure API, Rule 3.1 & 3.2: arch & limits)
    let deploy_config = crate::docker::ContainerDeployConfig {
        name: &container_name,
        image: &resolved.active_docker_image,
        ports: &port_plan.bindings,
        env_vars: &validated.environment,
        memory_mb: validated.memory_mb,
        cpu_shares: validated.cpu_shares,
        is_emulated: resolved.is_emulated,
        tso_weakened: resolved.tso_weakened,
        hardening: crate::docker::ContainerHardening::for_template(template),
        stop_timeout: template.stop_timeout_secs,
    };

    let container_id = state.docker.create_game_container(deploy_config).await?;

    let now = Utc::now().to_rfc3339();
    let env_json = serde_json::to_value(&validated.environment)
        .unwrap_or_else(|_| serde_json::Value::Object(serde_json::Map::new()));
    let env_str = env_json.to_string();

    // 5. Persist the server and its port mappings in SQLite. If saving fails (for example a concurrent deploy
    //    claimed one of the host ports inside the transaction), the container created above is removed so it
    //    cannot hold the ports.
    let row_id = persist_or_discard(
        &container_id,
        store::insert_server(
            &state.db,
            &store::NewServer {
                uuid: &server_uuid,
                name: &validated.name,
                template_id: &payload.template_id,
                container_id: &container_id,
                port: port_plan.primary_host_port,
                memory_mb: validated.memory_mb,
                cpu_shares: validated.cpu_shares,
                environment: &env_str,
                created_at: &now,
            },
            &port_plan.bindings,
        ),
        // The container never started, so its volumes are empty and would only leak on every failed deploy.
        || state.docker.remove_container(&container_id, true),
    )
    .await?;

    info!(uuid = %server_uuid, name = %validated.name, "Game server registered in database");

    let server = GameServer {
        id: row_id,
        uuid: server_uuid,
        name: validated.name,
        template_id: payload.template_id,
        container_id: Some(container_id),
        status: ServerStatus::Created.as_str().to_string(),
        exit_code: None,
        port: port_plan.primary_host_port,
        ports: port_plan.bindings,
        memory_mb: validated.memory_mb,
        cpu_shares: validated.cpu_shares,
        environment: env_json,
        created_at: now.clone(),
        updated_at: now,
    };

    Ok(Json(created_server_response(
        server,
        template,
        resolved.is_emulated,
        resolved.emulation_layer,
    )))
}

/// Response of a deployment. The stored row keeps the real environment values; only this response is masked.
fn created_server_response(
    mut server: GameServer,
    template: &GameTemplate,
    is_emulated: bool,
    emulation_layer: Option<String>,
) -> GameServerDetailed {
    server.environment = mask_secret_environment(server.environment, Some(template));
    GameServerDetailed {
        server,
        docker_status: Some("created".to_string()),
        running: false,
        is_emulated,
        emulation_layer,
    }
}

/// Handler for GET /api/servers - List all servers with live operational status
pub async fn list_servers_handler(
    AuthUser(user): AuthUser,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<GameServerDetailed>>, AppError> {
    user.require(Permission::ViewServers)?;

    let servers = store::list_servers(&state.db).await?;
    let container_ids: Vec<String> = servers
        .iter()
        .filter_map(|server| server.container_id.clone())
        .collect();
    let live = live_states(&state.docker, &container_ids).await;

    let mut result = Vec::with_capacity(servers.len());
    for server in servers {
        result.push(detailed_view(&state, server, &live).await);
    }
    Ok(Json(result))
}

/// Handler for GET /api/servers/:uuid - Get specific server details
pub async fn get_server_handler(
    AuthUser(user): AuthUser,
    State(state): State<Arc<AppState>>,
    Path(uuid): Path<String>,
) -> Result<Json<GameServerDetailed>, AppError> {
    user.require(Permission::ViewServers)?;

    let server = find_existing_server(&state, &uuid).await?;
    Ok(Json(live_detailed_view(&state, server).await))
}

/// Handler for PATCH /api/servers/:uuid - Changes the memory and CPU limits of a deployed server
pub async fn update_server_resources_handler(
    AuthUser(user): AuthUser,
    State(state): State<Arc<AppState>>,
    Path(uuid): Path<String>,
    AppJson(payload): AppJson<UpdateResourcesRequest>,
) -> Result<Json<GameServerDetailed>, AppError> {
    // Resizing is bounded exactly like deploying, so it needs the same permission.
    user.require(Permission::CreateServer)?;

    let server = find_existing_server(&state, &uuid).await?;
    let container_id = store::require_container_id(&state.db, &uuid).await?;

    // Without the template the bounds are unknown; refusing is safer than guessing.
    let template = state
        .templates
        .get(&server.template_id)
        .await
        .ok_or_else(|| {
            AppError::Conflict(format!(
                "Template '{}' is not loaded; resources cannot be validated",
                server.template_id
            ))
        })?;

    let host_memory_bytes = match payload.memory_mb {
        Some(_) => Some(state.docker.host_memory_bytes().await?),
        None => None,
    };
    let previous = ServerResources {
        memory_mb: server.memory_mb,
        cpu_shares: server.cpu_shares,
    };
    let desired =
        validation::validate_resource_update(&payload, &template, previous, host_memory_bytes)?;

    update_then_persist(
        &container_id,
        previous,
        desired,
        |resources| {
            state
                .docker
                .update_container_resources(&container_id, resources)
        },
        || async {
            store::update_resources(&state.db, &uuid, desired, &Utc::now().to_rfc3339()).await
        },
    )
    .await?;

    info!(uuid = %uuid, memory_mb = desired.memory_mb, cpu_shares = desired.cpu_shares, "Server resources updated");

    let updated = find_existing_server(&state, &uuid).await?;
    Ok(Json(live_detailed_view(&state, updated).await))
}

async fn find_existing_server(state: &AppState, uuid: &str) -> Result<GameServer, AppError> {
    store::find_server(&state.db, uuid)
        .await?
        .ok_or_else(|| store::server_not_found(uuid))
}

/// Detailed view of one server with the live state of its container.
async fn live_detailed_view(state: &AppState, server: GameServer) -> GameServerDetailed {
    let container_ids: Vec<String> = server.container_id.iter().cloned().collect();
    let live = live_states(&state.docker, &container_ids).await;
    detailed_view(state, server, &live).await
}

/// Handler for POST /api/servers/:uuid/start
pub async fn start_server_handler(
    AuthUser(user): AuthUser,
    State(state): State<Arc<AppState>>,
    Path(uuid): Path<String>,
) -> Result<Json<Value>, AppError> {
    user.require(Permission::OperateServer)?;
    apply_power_action(&state, &uuid, PowerAction::Start).await
}

/// Handler for POST /api/servers/:uuid/stop
pub async fn stop_server_handler(
    AuthUser(user): AuthUser,
    State(state): State<Arc<AppState>>,
    Path(uuid): Path<String>,
) -> Result<Json<Value>, AppError> {
    user.require(Permission::OperateServer)?;
    apply_power_action(&state, &uuid, PowerAction::Stop).await
}

/// Handler for POST /api/servers/:uuid/restart
pub async fn restart_server_handler(
    AuthUser(user): AuthUser,
    State(state): State<Arc<AppState>>,
    Path(uuid): Path<String>,
) -> Result<Json<Value>, AppError> {
    user.require(Permission::OperateServer)?;
    apply_power_action(&state, &uuid, PowerAction::Restart).await
}

/// Handler for DELETE /api/servers/:uuid?delete_data=<bool> - Removes the server; its anonymous volumes (the
/// world) are only removed when `delete_data` is true.
pub async fn delete_server_handler(
    AuthUser(user): AuthUser,
    State(state): State<Arc<AppState>>,
    Path(uuid): Path<String>,
    query: Result<Query<DeleteServerQuery>, QueryRejection>,
) -> Result<Json<Value>, AppError> {
    user.require(Permission::DeleteServer)?;
    // Parsed after the permission check so non-admins learn nothing from a 400; the raw rejection is not echoed.
    let Query(DeleteServerQuery { delete_data }) =
        query.map_err(|_| AppError::BadRequest("delete_data must be true or false".into()))?;

    let removal = match store::container_id_of(&state.db, &uuid).await? {
        // The row (and with it the port reservation) is only dropped once the container no longer holds the ports.
        Some(container_id) => {
            Some(remove_container_if_present(&state.docker, &container_id, delete_data).await?)
        }
        None => None,
    };

    store::delete_server(&state.db, &uuid).await?;

    let data_deleted = world_data_deleted(delete_data, removal);
    info!(uuid = %uuid, data_deleted, "Server and container deleted successfully");
    Ok(Json(
        json!({ "success": true, "deleted": uuid, "data_deleted": data_deleted }),
    ))
}

#[derive(Clone, Copy)]
enum PowerAction {
    Start,
    Stop,
    Restart,
}

impl PowerAction {
    /// Status recorded right after Docker accepts the action; Docker events correct it if the game then fails.
    fn resulting_status(self) -> ServerStatus {
        match self {
            PowerAction::Start | PowerAction::Restart => ServerStatus::Running,
            PowerAction::Stop => ServerStatus::Stopped,
        }
    }
}

/// Grace period of the server's template. Stopping must never be blocked by a template that was removed or
/// failed to load after the server was created, so that case falls back to the default.
fn stop_timeout_for(template: Option<&GameTemplate>) -> StopTimeout {
    match template {
        Some(template) => template.stop_timeout_secs,
        None => {
            warn!("Template of the server is not loaded; stopping with the default grace period");
            StopTimeout::default()
        }
    }
}

async fn apply_power_action(
    state: &AppState,
    uuid: &str,
    action: PowerAction,
) -> Result<Json<Value>, AppError> {
    let server = find_existing_server(state, uuid).await?;
    let container_id = server
        .container_id
        .ok_or_else(|| AppError::BadRequest("Server has no allocated container".into()))?;
    match action {
        PowerAction::Start => state.docker.start_container(&container_id).await?,
        PowerAction::Stop => {
            let template = state.templates.get(&server.template_id).await;
            state
                .docker
                .stop_container(&container_id, stop_timeout_for(template.as_ref()))
                .await?
        }
        PowerAction::Restart => {
            let template = state.templates.get(&server.template_id).await;
            state
                .docker
                .restart_container(&container_id, stop_timeout_for(template.as_ref()))
                .await?
        }
    }

    let status = action.resulting_status();
    store::set_status(&state.db, uuid, status, &Utc::now().to_rfc3339()).await?;
    Ok(Json(json!({ "success": true, "status": status.as_str() })))
}

/// Live state for the given containers. A Docker failure must not break the list: the servers are still shown,
/// without live state.
async fn live_states(
    docker: &DockerManager,
    container_ids: &[String],
) -> HashMap<String, ContainerLiveState> {
    match docker.container_states(container_ids).await {
        Ok(states) => states,
        Err(err) => {
            warn!(error = %err, "Could not read container states from Docker");
            HashMap::new()
        }
    }
}

async fn detailed_view(
    state: &AppState,
    mut server: GameServer,
    live: &HashMap<String, ContainerLiveState>,
) -> GameServerDetailed {
    let container_live = server
        .container_id
        .as_ref()
        .and_then(|container_id| live.get(container_id));
    let docker_status = container_live.map(|state| state.status.clone());
    let running = container_live.is_some_and(|state| state.running);

    let template = state.templates.get(&server.template_id).await;
    server.environment = mask_secret_environment(server.environment, template.as_ref());

    let resolved = state
        .templates
        .resolve_for_host(&server.template_id, state.arch)
        .await
        .ok();
    GameServerDetailed {
        server,
        docker_status,
        running,
        is_emulated: resolved
            .as_ref()
            .is_some_and(|resolved| resolved.is_emulated),
        emulation_layer: resolved.and_then(|resolved| resolved.emulation_layer),
    }
}

/// Docker container name: `furnarius-` plus the first 8 hex digits of the server uuid.
pub(crate) fn container_name_for(uuid: &Uuid) -> String {
    format!("furnarius-{:08x}", uuid.as_fields().0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn unmasked_server(environment: Value) -> GameServer {
        GameServer {
            id: 1,
            uuid: "u-1".into(),
            name: "n".into(),
            template_id: "valheim".into(),
            container_id: Some("c-1".into()),
            status: ServerStatus::Created.as_str().to_string(),
            exit_code: None,
            port: 2456,
            ports: Vec::new(),
            memory_mb: 4096,
            cpu_shares: 1024,
            environment,
            created_at: "t".into(),
            updated_at: "t".into(),
        }
    }

    fn valheim() -> GameTemplate {
        GameTemplate::from_yaml(include_str!("../../templates/valheim.yaml")).unwrap()
    }

    // Regression: the deploy response used to echo the password the user just typed.
    #[test]
    fn deploy_response_hides_secret_and_undeclared_environment_values() {
        let server = unmasked_server(json!({
            "SERVER_NAME": "x", "SERVER_PASS": "hunter22", "LEGACY_TOKEN": "abc"
        }));

        let response = created_server_response(server, &valheim(), false, None);

        assert_eq!(
            response.server.environment,
            json!({"SERVER_NAME": "x", "SERVER_PASS": null, "LEGACY_TOKEN": null})
        );
        assert_eq!(response.docker_status.as_deref(), Some("created"));
        assert!(!response.running);
    }

    // Regression: the name used to be built by slicing the uuid string.
    #[test]
    fn container_name_is_furnarius_plus_the_first_eight_characters_of_the_uuid() {
        let fixed = Uuid::parse_str("0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d").unwrap();
        let uuids = std::iter::once(fixed).chain((0..100).map(|_| Uuid::new_v4()));

        for uuid in uuids {
            let hyphenated = uuid.to_string();
            assert_eq!(
                container_name_for(&uuid),
                format!("furnarius-{}", &hyphenated[..8])
            );
        }
    }

    #[test]
    fn power_actions_record_the_status_they_lead_to() {
        assert_eq!(PowerAction::Start.resulting_status(), ServerStatus::Running);
        assert_eq!(
            PowerAction::Restart.resulting_status(),
            ServerStatus::Running
        );
        assert_eq!(PowerAction::Stop.resulting_status(), ServerStatus::Stopped);
    }

    #[test]
    fn stop_timeout_comes_from_the_template_and_defaults_when_it_is_missing() {
        assert_eq!(stop_timeout_for(None), StopTimeout::default());
        assert_eq!(stop_timeout_for(None).get(), 15);

        let valheim =
            GameTemplate::from_yaml(include_str!("../../templates/valheim.yaml")).unwrap();
        assert_eq!(stop_timeout_for(Some(&valheim)).get(), 120);
    }
}
