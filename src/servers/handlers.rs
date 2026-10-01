use axum::extract::{Path, State};
use axum::Json;
use chrono::Utc;
use serde_json::json;
use sqlx::Row;
use std::collections::HashMap;
use std::sync::Arc;
use tracing::info;
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::AppError;
use crate::server::AppState;
use crate::servers::model::{CreateServerRequest, GameServer, GameServerDetailed};
use crate::templates::model::PortMapping;

/// Handler for POST /api/servers - Deploys a new game server container
pub async fn create_server_handler(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Json(payload): Json<CreateServerRequest>,
) -> Result<Json<GameServerDetailed>, AppError> {
    // 1. Resolve Game Template based on host CPU architecture
    let resolved = state
        .templates
        .resolve_for_host(&payload.template_id, state.arch)
        .await?;
    let template = &resolved.template;

    // 2. Determine container ports
    let default_port = template.ports.first().map(|p| p.port).unwrap_or(25565);
    let port = payload.port.unwrap_or(default_port);

    // 3. Determine resource limits (Rule 3.2: RAM limits and CPU shares)
    let memory_mb = payload
        .memory_mb
        .unwrap_or(template.resources.default_memory_mb);
    if memory_mb < template.resources.min_memory_mb {
        return Err(AppError::BadRequest(format!(
            "Specified RAM ({} MB) is below template minimum ({} MB)",
            memory_mb, template.resources.min_memory_mb
        )));
    }
    let cpu_shares = payload.cpu_shares.unwrap_or(template.resources.cpu_shares);

    // 4. Merge environment variables with defaults
    let mut env_map = HashMap::new();
    for (k, v) in &template.environment {
        env_map.insert(k.clone(), v.default.clone());
    }
    if let Some(user_env) = payload.environment {
        for (k, v) in user_env {
            env_map.insert(k, v);
        }
    }

    let server_uuid = Uuid::new_v4().to_string();
    let container_name = format!("hornero-{}", &server_uuid[..8]);

    // Construct port mappings for container creation
    let ports = vec![PortMapping {
        port,
        protocol: template
            .ports
            .first()
            .map(|p| p.protocol.clone())
            .unwrap_or_else(|| "udp".to_string()),
        description: "Primary Game Port".to_string(),
    }];

    // 5. Create container in Docker daemon (Rule 2.1: pure API, Rule 3.1 & 3.2: arch & limits)
    let deploy_config = crate::docker::ContainerDeployConfig {
        name: &container_name,
        image: &resolved.active_docker_image,
        ports: &ports,
        env_vars: &env_map,
        memory_mb,
        cpu_shares,
        is_emulated: resolved.is_emulated,
        tso_weakened: resolved.tso_weakened,
    };

    let container_id = state.docker.create_game_container(deploy_config).await?;

    let now = Utc::now().to_rfc3339();
    let env_json = serde_json::to_value(&env_map)
        .unwrap_or_else(|_| serde_json::Value::Object(serde_json::Map::new()));
    let env_str = env_json.to_string();

    // 6. Persist in SQLite
    let row_id: i64 = sqlx::query(
        r#"
        INSERT INTO servers (uuid, name, template_id, container_id, status, port, memory_mb, cpu_shares, environment, created_at, updated_at)
        VALUES (?, ?, ?, ?, 'created', ?, ?, ?, ?, ?, ?)
        RETURNING id
        "#,
    )
    .bind(&server_uuid)
    .bind(&payload.name)
    .bind(&payload.template_id)
    .bind(&container_id)
    .bind(port as i64)
    .bind(memory_mb as i64)
    .bind(cpu_shares as i64)
    .bind(&env_str)
    .bind(&now)
    .bind(&now)
    .fetch_one(&state.db)
    .await?
    .get("id");

    info!(uuid = %server_uuid, name = %payload.name, "Game server registered in database");

    let server = GameServer {
        id: row_id,
        uuid: server_uuid,
        name: payload.name,
        template_id: payload.template_id,
        container_id: Some(container_id),
        status: "created".to_string(),
        port,
        memory_mb,
        cpu_shares,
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
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<GameServerDetailed>>, AppError> {
    let rows = sqlx::query("SELECT id, uuid, name, template_id, container_id, status, port, memory_mb, cpu_shares, environment, created_at, updated_at FROM servers ORDER BY id DESC")
        .fetch_all(&state.db)
        .await?;

    let mut result = Vec::new();

    for r in rows {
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
            id: r.get("id"),
            uuid: r.get("uuid"),
            name: r.get("name"),
            template_id,
            container_id,
            status: r.get("status"),
            port: r.get::<i64, _>("port") as u16,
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
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Path(uuid): Path<String>,
) -> Result<Json<GameServerDetailed>, AppError> {
    let r = sqlx::query("SELECT id, uuid, name, template_id, container_id, status, port, memory_mb, cpu_shares, environment, created_at, updated_at FROM servers WHERE uuid = ?")
        .bind(&uuid)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Server with UUID '{uuid}' not found")))?;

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
        id: r.get("id"),
        uuid: r.get("uuid"),
        name: r.get("name"),
        template_id,
        container_id,
        status: r.get("status"),
        port: r.get::<i64, _>("port") as u16,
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
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Path(uuid): Path<String>,
) -> Result<Json<serde_json::Value>, AppError> {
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
    sqlx::query("UPDATE servers SET status = 'running', updated_at = ? WHERE uuid = ?")
        .bind(&now)
        .bind(&uuid)
        .execute(&state.db)
        .await?;

    Ok(Json(json!({ "success": true, "status": "running" })))
}

/// Handler for POST /api/servers/:uuid/stop
pub async fn stop_server_handler(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Path(uuid): Path<String>,
) -> Result<Json<serde_json::Value>, AppError> {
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
    sqlx::query("UPDATE servers SET status = 'stopped', updated_at = ? WHERE uuid = ?")
        .bind(&now)
        .bind(&uuid)
        .execute(&state.db)
        .await?;

    Ok(Json(json!({ "success": true, "status": "stopped" })))
}

/// Handler for POST /api/servers/:uuid/restart
pub async fn restart_server_handler(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Path(uuid): Path<String>,
) -> Result<Json<serde_json::Value>, AppError> {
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
    sqlx::query("UPDATE servers SET status = 'running', updated_at = ? WHERE uuid = ?")
        .bind(&now)
        .bind(&uuid)
        .execute(&state.db)
        .await?;

    Ok(Json(json!({ "success": true, "status": "running" })))
}

/// Handler for DELETE /api/servers/:uuid
pub async fn delete_server_handler(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Path(uuid): Path<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    let (container_id,): (Option<String>,) =
        sqlx::query_as("SELECT container_id FROM servers WHERE uuid = ?")
            .bind(&uuid)
            .fetch_optional(&state.db)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("Server '{uuid}' not found")))?;

    if let Some(cid) = container_id {
        let _ = state.docker.remove_container(&cid).await;
    }

    sqlx::query("DELETE FROM servers WHERE uuid = ?")
        .bind(&uuid)
        .execute(&state.db)
        .await?;

    info!(uuid = %uuid, "Server and container deleted successfully");
    Ok(Json(json!({ "success": true, "deleted": uuid })))
}
