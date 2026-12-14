use super::{ApiResult, ProjectPath, get_project, project_error};
use crate::{app_state::AppState, events::ProjectChangeKind};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use odezva_core::data::{
    geometry::one_d::{Layer, LayerInfo},
    project::{Project, ProjectId},
};
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_layers, add_layer, replace_layers))
        .routes(routes!(layer, set_layer, remove_layer))
}

#[derive(Deserialize, IntoParams)]
struct LayerPath {
    project_id: ProjectId,
    layer_id: usize,
}

fn publish_layers(state: &AppState, project_id: ProjectId, project: &Project) {
    state.publish(
        project_id,
        project,
        ProjectChangeKind::Layers {
            layers: project.layers(),
        },
    );
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/layers",
    params(ProjectPath),
    responses(
        (status = OK, body = Vec<LayerInfo>, description = "Layers in id order"),
        (status = NOT_FOUND, body = String, description = "Project is not open"),
    ),
)]
async fn list_layers(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<Vec<LayerInfo>>> {
    let project = get_project(&state, project_id).await?;
    Ok(Json(project.read().await.layers()))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{project_id}/layers",
    params(ProjectPath),
    request_body = Layer,
    responses(
        (status = CREATED, body = LayerInfo, description = "Layer added"),
        (status = BAD_REQUEST, body = String, description = "A bound uses $t, $x, $y or $z; layer bounds must be constant"),
        (status = NOT_FOUND, body = String, description = "Project is not open"),
    ),
)]
async fn add_layer(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(layer): Json<Layer>,
) -> ApiResult<(StatusCode, Json<LayerInfo>)> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let id = project.add_layer(layer).map_err(project_error)?;
    publish_layers(&state, project_id, &project);
    let info = project.layer(id).expect("added layer exists");
    Ok((StatusCode::CREATED, Json(info)))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    put,
    path = "/{project_id}/layers",
    params(ProjectPath),
    request_body = Vec<Layer>,
    description = "Replaces all layers. The new layers get ids 0, 1, … in request order.",
    responses(
        (status = OK, body = Vec<LayerInfo>, description = "The new layers"),
        (status = BAD_REQUEST, body = String, description = "A bound of any layer uses $t, $x, $y or $z; nothing changes"),
        (status = NOT_FOUND, body = String, description = "Project is not open"),
    ),
)]
async fn replace_layers(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(layers): Json<Vec<Layer>>,
) -> ApiResult<Json<Vec<LayerInfo>>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project.replace_layers(layers).map_err(project_error)?;
    publish_layers(&state, project_id, &project);
    Ok(Json(project.layers()))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/layers/{layer_id}",
    params(LayerPath),
    responses(
        (status = OK, body = LayerInfo, description = "The layer"),
        (status = NOT_FOUND, body = String, description = "Project is not open or layer not found"),
    ),
)]
async fn layer(
    State(state): State<AppState>,
    Path(LayerPath {
        project_id,
        layer_id,
    }): Path<LayerPath>,
) -> ApiResult<Json<LayerInfo>> {
    let project = get_project(&state, project_id).await?;
    let info = project.read().await.layer(layer_id);
    info.map(Json)
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("layer {layer_id} not found")))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    put,
    path = "/{project_id}/layers/{layer_id}",
    params(LayerPath),
    request_body = Layer,
    responses(
        (status = OK, body = LayerInfo, description = "Layer updated"),
        (status = BAD_REQUEST, body = String, description = "A bound uses $t, $x, $y or $z; layer bounds must be constant"),
        (status = NOT_FOUND, body = String, description = "Project is not open or layer not found"),
    ),
)]
async fn set_layer(
    State(state): State<AppState>,
    Path(LayerPath {
        project_id,
        layer_id,
    }): Path<LayerPath>,
    Json(layer): Json<Layer>,
) -> ApiResult<Json<LayerInfo>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let revision = project.revision();
    project.set_layer(layer_id, layer).map_err(project_error)?;
    if project.revision() != revision {
        publish_layers(&state, project_id, &project);
    }
    Ok(Json(project.layer(layer_id).expect("updated layer exists")))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    delete,
    path = "/{project_id}/layers/{layer_id}",
    params(LayerPath),
    responses(
        (status = NO_CONTENT, description = "Layer removed"),
        (status = NOT_FOUND, body = String, description = "Project is not open or layer not found"),
    ),
)]
async fn remove_layer(
    State(state): State<AppState>,
    Path(LayerPath {
        project_id,
        layer_id,
    }): Path<LayerPath>,
) -> ApiResult<StatusCode> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project.remove_layer(layer_id).map_err(project_error)?;
    publish_layers(&state, project_id, &project);
    Ok(StatusCode::NO_CONTENT)
}
