use axum::extract::{Path, State};
use axum::Json;
use serde_json::json;
use std::sync::Arc;

use crate::auth::{AuthUser, Permission};
use crate::error::AppError;
use crate::server::AppState;
use crate::templates::model::{GameTemplate, ResolvedTemplateView};

/// Handler for GET /api/templates
pub async fn list_templates_handler(
    AuthUser(user): AuthUser,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<GameTemplate>>, AppError> {
    user.require(Permission::ViewTemplates)?;

    let templates = state.templates.list().await;
    Ok(Json(templates))
}

/// Handler for GET /api/templates/:id
pub async fn get_template_handler(
    AuthUser(user): AuthUser,
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<ResolvedTemplateView>, AppError> {
    user.require(Permission::ViewTemplates)?;

    let resolved = state.templates.resolve_for_host(&id, state.arch).await?;
    Ok(Json(resolved))
}

/// Handler for POST /api/templates/reload (Protected by AuthUser)
pub async fn reload_templates_handler(
    AuthUser(user): AuthUser,
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, AppError> {
    user.require(Permission::ReloadTemplates)?;

    state.templates.reload().await?;
    let count = state.templates.list().await.len();
    Ok(Json(json!({
        "success": true,
        "reloaded_templates_count": count
    })))
}
