use super::{ApiResult, ProjectPath, get_project};
use crate::{app_state::AppState, events::ProjectChangeKind};
use axum::{
    Json,
    extract::{Path, State},
};
use odezva_core::data::model::Model;
use serde::Serialize;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(model))
        .routes(routes!(update_model))
}

#[derive(Debug, Serialize, ToSchema)]
struct ModelState {
    /// Whether edits are not yet reflected in `model`.
    dirty: bool,
    /// The last built model; `None` until the first update.
    model: Option<Model>,
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/model",
    params(ProjectPath),
    responses(
        (status = OK, body = ModelState, description = "The last built model and whether it is outdated"),
        (status = NOT_FOUND, body = String, description = "Project is not open"),
    ),
)]
async fn model(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<ModelState>> {
    let project = get_project(&state, project_id).await?;
    let project = project.read().await;
    Ok(Json(ModelState {
        dirty: project.is_dirty(),
        model: project.model().cloned(),
    }))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{project_id}/model/update",
    params(ProjectPath),
    description = "Rebuilds the model from the current definition and clears the dirty flag. \
        Problems such as overlapping objects or unevaluable fields are reported in the model's `issues`.",
    responses(
        (status = OK, body = Model, description = "The rebuilt model"),
        (status = NOT_FOUND, body = String, description = "Project is not open"),
    ),
)]
async fn update_model(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<Model>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let model = project.update_model().clone();
    state.publish(
        project_id,
        &project,
        ProjectChangeKind::Model {
            model: model.clone(),
        },
    );
    Ok(Json(model))
}
