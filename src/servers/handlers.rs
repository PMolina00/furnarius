use axum::extract::{Path, State};
use axum::Json;
use chrono::Utc;
use serde_json::json;
use sqlx::Row;
use std::sync::Arc;
use tracing::info;
use uuid::Uuid;

use crate::auth::{AuthUser, Permission};
use crate::error::AppError;
use crate::server::AppState;
use crate::servers::lifecycle::{persist_or_discard, remove_container_if_present};
use crate::servers::model::{CreateServerRequest, GameServer, GameServerDetailed};
use crate::servers::status::ServerStatus;
use crate::servers::{ports, store, validation};

/// Handler for POST /api/servers - Deploys a new game server container
pub async fn create_server_handler(
    AuthUser(user): AuthUser,
    State(state): State<Arc<AppState>>,
    Json(payload): Json<CreateServerRequest>,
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

    let server_uuid = Uuid::new_v4().to_string();
    let container_name = format!("hornero-{}", &server_uuid[..8]);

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
        || state.docker.remove_container(&container_id),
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

    Ok(Json(GameServerDetailed {
        server,
        docker_status: Some("created".to_string()),
        running: false,
        is_emulated: resolved.is_emulated,
        emulation_layer: resolved.emulation_layer,
    }))
}

/// Handler for GET /api/servers - List all servers with live operational status
pub async fn list_servers_handler(
    AuthUser(user): AuthUser,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<GameServerDetailed>>, AppError> {
    user.require(Permission::ViewServers)?;

    let rows = sqlx::query("SELECT id, uuid, name, template_id, container_id, status, exit_code, port, memory_mb, cpu_shares, environment, created_at, updated_at FROM servers ORDER BY id DESC")
        .fetch_all(&state.db)
        .await?;

    let mut result = Vec::new();

    for r in rows {
        let id: i64 = r.get("id");
        let ports = store::load_published_ports(&state.db, id).await?;
        let container_id: Option<String> = r.get("container_id");
        let env_str: String = r.get("environment");
        let env_val = serde_json::from_str(&env_str).unwrap_or(serde_json::Value::Null);

        let mut docker_status = None;
        let mut is_running = false;

        if let Some(ref cid) = container_id {
            if let Ok(info) = state.docker.inspect_container(cid).await {
                docker_status = Some(info.status.clone());
                is_running = info.running;
            }
        }

        let template_id: String = r.get("template_id");
        let resolved = state
            .templates
            .resolve_for_host(&template_id, state.arch)
            .await
            .ok();

        let server = GameServer {
            id,
            uuid: r.get("uuid"),
            name: r.get("name"),
            template_id,
            container_id,
            status: r.get("status"),
            exit_code: r.get("exit_code"),
            port: r.get::<i64, _>("port") as u16,
            ports,
            memory_mb: r.get::<i64, _>("memory_mb") as u64,
            cpu_shares: r.get::<i64, _>("cpu_shares") as u32,
            environment: env_val,
            created_at: r.get("created_at"),
            updated_at: r.get("updated_at"),
        };

        result.push(GameServerDetailed {
            server,
            docker_status,
            running: is_running,
            is_emulated: resolved.as_ref().map(|r| r.is_emulated).unwrap_or(false),
            emulation_layer: resolved.and_then(|r| r.emulation_layer),
        });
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

    let r = sqlx::query("SELECT id, uuid, name, template_id, container_id, status, exit_code, port, memory_mb, cpu_shares, environment, created_at, updated_at FROM servers WHERE uuid = ?")
        .bind(&uuid)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Server with UUID '{uuid}' not found")))?;

    let id: i64 = r.get("id");
    let ports = store::load_published_ports(&state.db, id).await?;
    let container_id: Option<String> = r.get("container_id");
    let env_str: String = r.get("environment");
    let env_val = serde_json::from_str(&env_str).unwrap_or(serde_json::Value::Null);

    let mut docker_status = None;
    let mut is_running = false;

    if let Some(ref cid) = container_id {
        if let Ok(info) = state.docker.inspect_container(cid).await {
            docker_status = Some(info.status.clone());
            is_running = info.running;
        }
    }

    let template_id: String = r.get("template_id");
    let resolved = state
        .templates
        .resolve_for_host(&template_id, state.arch)
        .await
        .ok();

    let server = GameServer {
        id,
        uuid: r.get("uuid"),
        name: r.get("name"),
        template_id,
        container_id,
        status: r.get("status"),
        exit_code: r.get("exit_code"),
        port: r.get::<i64, _>("port") as u16,
        ports,
        memory_mb: r.get::<i64, _>("memory_mb") as u64,
        cpu_shares: r.get::<i64, _>("cpu_shares") as u32,
        environment: env_val,
        created_at: r.get("created_at"),
        updated_at: r.get("updated_at"),
    };

    Ok(Json(GameServerDetailed {
        server,
        docker_status,
        running: is_running,
        is_emulated: resolved.as_ref().map(|r| r.is_emulated).unwrap_or(false),
        emulation_layer: resolved.and_then(|r| r.emulation_layer),
    }))
}

/// Handler for POST /api/servers/:uuid/start
pub async fn start_server_handler(
    AuthUser(user): AuthUser,
    State(state): State<Arc<AppState>>,
    Path(uuid): Path<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    user.require(Permission::OperateServer)?;

    let (container_id,): (Option<String>,) =
        sqlx::query_as("SELECT container_id FROM servers WHERE uuid = ?")
            .bind(&uuid)
            .fetch_optional(&state.db)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("Server '{uuid}' not found")))?;

    let cid = container_id
        .ok_or_else(|| AppError::BadRequest("No container associated with server".into()))?;
    state.docker.start_container(&cid).await?;

    let now = Utc::now().to_rfc3339();
    sqlx::query("UPDATE servers SET status = ?, updated_at = ? WHERE uuid = ?")
        .bind(ServerStatus::Running.as_str())
        .bind(&now)
        .bind(&uuid)
        .execute(&state.db)
        .await?;

    Ok(Json(json!({ "success": true, "status": "running" })))
}

/// Handler for POST /api/servers/:uuid/stop
pub async fn stop_server_handler(
    AuthUser(user): AuthUser,
    State(state): State<Arc<AppState>>,
    Path(uuid): Path<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    user.require(Permission::OperateServer)?;

    let (container_id,): (Option<String>,) =
        sqlx::query_as("SELECT container_id FROM servers WHERE uuid = ?")
            .bind(&uuid)
            .fetch_optional(&state.db)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("Server '{uuid}' not found")))?;

    let cid = container_id
        .ok_or_else(|| AppError::BadRequest("No container associated with server".into()))?;
    state.docker.stop_container(&cid, 15).await?;

    let now = Utc::now().to_rfc3339();
    sqlx::query("UPDATE servers SET status = ?, updated_at = ? WHERE uuid = ?")
        .bind(ServerStatus::Stopped.as_str())
        .bind(&now)
        .bind(&uuid)
        .execute(&state.db)
        .await?;

    Ok(Json(json!({ "success": true, "status": "stopped" })))
}

/// Handler for POST /api/servers/:uuid/restart
pub async fn restart_server_handler(
    AuthUser(user): AuthUser,
    State(state): State<Arc<AppState>>,
    Path(uuid): Path<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    user.require(Permission::OperateServer)?;

    let (container_id,): (Option<String>,) =
        sqlx::query_as("SELECT container_id FROM servers WHERE uuid = ?")
            .bind(&uuid)
            .fetch_optional(&state.db)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("Server '{uuid}' not found")))?;

    let cid = container_id
        .ok_or_else(|| AppError::BadRequest("No container associated with server".into()))?;
    state.docker.restart_container(&cid, 15).await?;

    let now = Utc::now().to_rfc3339();
    sqlx::query("UPDATE servers SET status = ?, updated_at = ? WHERE uuid = ?")
        .bind(ServerStatus::Running.as_str())
        .bind(&now)
        .bind(&uuid)
        .execute(&state.db)
        .await?;

    Ok(Json(json!({ "success": true, "status": "running" })))
}

/// Handler for DELETE /api/servers/:uuid
pub async fn delete_server_handler(
    AuthUser(user): AuthUser,
    State(state): State<Arc<AppState>>,
    Path(uuid): Path<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    user.require(Permission::DeleteServer)?;

    let (container_id,): (Option<String>,) =
        sqlx::query_as("SELECT container_id FROM servers WHERE uuid = ?")
            .bind(&uuid)
            .fetch_optional(&state.db)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("Server '{uuid}' not found")))?;

    if let Some(cid) = container_id {
        // The row (and with it the port reservation) is only dropped once the container no longer holds the ports.
        remove_container_if_present(&state.docker, &cid).await?;
    }

    sqlx::query("DELETE FROM servers WHERE uuid = ?")
        .bind(&uuid)
        .execute(&state.db)
        .await?;

    info!(uuid = %uuid, "Server and container deleted successfully");
    Ok(Json(json!({ "success": true, "deleted": uuid })))
}
