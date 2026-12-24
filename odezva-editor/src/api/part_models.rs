use super::{ApiResult, ProjectPath, get_project, project_error};
use crate::{app_state::AppState, events::ProjectChangeKind};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use odezva_core::{
    api_error::ErrorBody,
    data::{
        part_model::{PartModelInfo, PartModelInput},
        project::{Project, ProjectId},
    },
};
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_part_models))
        .routes(routes!(set_part_model, delete_part_model))
}

#[derive(Deserialize, IntoParams)]
struct PartModelPath {
    project_id: ProjectId,
    /// The maker's part number.
    part_number: String,
}

fn publish(state: &AppState, project_id: ProjectId, project: &Project) {
    state.publish(
        project_id,
        project,
        ProjectChangeKind::PartModels {
            part_models: project.part_models(),
        },
    );
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/part-models",
    params(ProjectPath),
    responses(
        (status = OK, body = Vec<PartModelInfo>, description = "Part models by part number, each with the elements that name it"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn list_part_models(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<Vec<PartModelInfo>>> {
    let project = get_project(&state, project_id).await?;
    Ok(Json(project.read().await.part_models()))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    put,
    path = "/{project_id}/part-models/{part_number}",
    params(PartModelPath),
    request_body = PartModelInput,
    description = "Keeps a maker's Touchstone file as the part number's model, replacing the \
        one it had: version 1 or 2.0, one or two ports, S, Y or Z in any format and frequency \
        unit. `content` is the file's text; the project keeps the network read from it and \
        `file_name`. Every element whose `model` is the part number runs as it, in place of \
        its circuit: a one-port as its impedance, a two-port measured with the part in series \
        (S21 ≈ 1 − S11) or in shunt (S21 ≈ 1 + S11) as the impedance between the part's pads, \
        fitted as a Touchstone block. A two-port that is neither, within 0.05, is kept but not \
        used: `problem` says why.",
    responses(
        (status = OK, body = PartModelInfo, description = "The part model"),
        (status = BAD_REQUEST, body = ErrorBody, description = "An empty part number, or a file that doesn't read: more than two ports, G or H parameters, fewer than two frequencies or frequencies that don't increase"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn set_part_model(
    State(state): State<AppState>,
    Path(PartModelPath {
        project_id,
        part_number,
    }): Path<PartModelPath>,
    Json(input): Json<PartModelInput>,
) -> ApiResult<Json<PartModelInfo>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let info = project
        .set_part_model(&part_number, input)
        .map_err(project_error)?;
    publish(&state, project_id, &project);
    Ok(Json(info))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    delete,
    path = "/{project_id}/part-models/{part_number}",
    params(PartModelPath),
    description = "Removes the part number's model: elements that name it run as their \
        circuits, the ideal values.",
    responses(
        (status = NO_CONTENT, description = "Part model removed"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or it has no model of that part number"),
    ),
)]
async fn delete_part_model(
    State(state): State<AppState>,
    Path(PartModelPath {
        project_id,
        part_number,
    }): Path<PartModelPath>,
) -> ApiResult<StatusCode> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project
        .delete_part_model(&part_number)
        .map_err(project_error)?;
    publish(&state, project_id, &project);
    Ok(StatusCode::NO_CONTENT)
}
