use super::{ApiResult, ProjectPath, get_project};
use crate::{app_state::AppState, events::ProjectChangeKind};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use odezva_core::data::{
    field::Quantity,
    material_map::{MapError, MaterialMap, default_span, material_map},
    model::Model,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(model))
        .routes(routes!(update_model))
        .routes(routes!(map))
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

//--------------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct MapQuery {
    /// Start of the preview span, in the project's time unit; 0 by default.
    start: Option<f64>,
    /// End of the preview span, in the project's time unit; by default when
    /// the longest signal ends plus one transit of the domain at c.
    end: Option<f64>,
}

#[utoipa::path(
    get,
    path = "/{project_id}/model/map",
    params(ProjectPath, MapQuery),
    description = "Samples the last built model on a uniform grid over the domain: the material \
        at each point and its colour, at times over the preview span when a colour depends on \
        `$t`. Views draw it behind the geometry. 1D only for now.",
    responses(
        (status = OK, body = MaterialMap, description = "The sampled map"),
        (status = BAD_REQUEST, body = String, description = "The span is empty or not finite"),
        (status = NOT_FOUND, body = String, description = "Project is not open"),
        (status = CONFLICT, body = String, description = "The model was never built or its domain has no extent"),
        (status = UNPROCESSABLE_ENTITY, body = String, description = "The project is not 1D"),
    ),
)]
async fn map(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Query(MapQuery { start, end }): Query<MapQuery>,
) -> ApiResult<Json<MaterialMap>> {
    let project = get_project(&state, project_id).await?;
    let project = project.read().await;
    let span = match (start, end) {
        (None, None) => None,
        (start, end) => {
            let scale = project.units().si_factor(Quantity::Time);
            let default = project
                .model()
                .map(|model| default_span(&project, model))
                .unwrap_or((0.0, 0.0));
            Some((
                start.map_or(default.0, |start| start * scale),
                end.map_or(default.1, |end| end * scale),
            ))
        }
    };
    material_map(&project, span).map(Json).map_err(|error| {
        let status = match error {
            MapError::NoModel | MapError::NoExtent => StatusCode::CONFLICT,
            MapError::Dimension => StatusCode::UNPROCESSABLE_ENTITY,
            MapError::Span => StatusCode::BAD_REQUEST,
        };
        (status, error.to_string())
    })
}
