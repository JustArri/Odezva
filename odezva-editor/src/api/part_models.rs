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
        element::ElementInfo,
        part_model::{PartModelInfo, PartModelInput, PartModelPatch, PartStateInput},
        project::{Project, ProjectId},
    },
};
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_part_models))
        .routes(routes!(
            set_part_model,
            update_part_model,
            delete_part_model
        ))
        .routes(routes!(set_part_state, delete_part_state))
}

#[derive(Deserialize, IntoParams)]
struct PartStatePath {
    project_id: ProjectId,
    /// The maker's part number.
    part_number: String,
    /// The state's name, as `RF1`.
    state: String,
}

#[derive(Deserialize, IntoParams)]
struct PartModelPath {
    project_id: ProjectId,
    /// The maker's part number.
    part_number: String,
}

/// Publishes the part models, and the elements a board's multipin parts
/// gained, changed or lost since `before`.
fn publish(state: &AppState, project_id: ProjectId, project: &Project, before: Vec<ElementInfo>) {
    state.publish(
        project_id,
        project,
        ProjectChangeKind::PartModels {
            part_models: project.part_models(),
        },
    );
    let after = project.elements();
    let updated: Vec<ElementInfo> = after
        .iter()
        .filter(|element| !before.contains(element))
        .cloned()
        .collect();
    let deleted: Vec<_> = before
        .iter()
        .filter(|element| !after.iter().any(|now| now.id == element.id))
        .map(|element| element.id)
        .collect();
    if !updated.is_empty() || !deleted.is_empty() {
        super::elements::publish(state, project_id, project, updated, deleted);
    }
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
    description = "Keeps a maker's Touchstone file or SPICE diode model as the part number's \
        model, replacing the one it had, its states with it: Touchstone version 1 or 2.0, 1 to \
        8 ports (a version 1 file's by its extension, `.s3p`), S, Y or Z in any format and \
        frequency unit; a SPICE file by its `.model` line. `content` is the file's text; the \
        project keeps what it reads and `file_name`. Every element whose `model` is the part \
        number runs as it, in place of its circuit: a one-port as its impedance, a two-port \
        measured with the part in series (S21 ≈ 1 − S11) or in shunt (S21 ≈ 1 + S11) as the \
        impedance between the part's pads, fitted as a Touchstone block. A network for a \
        board's part of more than two pads takes `pads`, the pad of each port in the file's \
        order, and `reference`, the pad they are measured against (absent, the part's pad on \
        a GND net): each such part then gets a multiport element, a path from each port's pad \
        to the reference.",
    responses(
        (status = OK, body = PartModelInfo, description = "The part model"),
        (status = BAD_REQUEST, body = ErrorBody, description = "An empty part number, a file that doesn't read (more than eight ports, G or H parameters, fewer than two frequencies or frequencies that don't increase), or pads that don't fit its ports"),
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
    let before = project.elements();
    let info = project
        .set_part_model(&part_number, input)
        .map_err(project_error)?;
    publish(&state, project_id, &project, before);
    Ok(Json(info))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    patch,
    path = "/{project_id}/part-models/{part_number}",
    params(PartModelPath),
    request_body = PartModelPatch,
    description = "Changes the model's `pads` and `reference` pad, its files kept; a board's \
        multipin parts of the part number are placed again.",
    responses(
        (status = OK, body = PartModelInfo, description = "The part model"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Pads that don't fit its ports"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or it has no model of that part number"),
    ),
)]
async fn update_part_model(
    State(state): State<AppState>,
    Path(PartModelPath {
        project_id,
        part_number,
    }): Path<PartModelPath>,
    Json(patch): Json<PartModelPatch>,
) -> ApiResult<Json<PartModelInfo>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let before = project.elements();
    let info = project
        .update_part_model(&part_number, patch)
        .map_err(project_error)?;
    publish(&state, project_id, &project, before);
    Ok(Json(info))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    put,
    path = "/{project_id}/part-models/{part_number}/states/{state}",
    params(PartStatePath),
    request_body = PartStateInput,
    description = "Keeps a Touchstone file as a named state of the part number's model, as an \
        RF switch's file per path: replaces the state of that name or adds it last, and makes \
        the model when there is none. Every state has the first's ports and shares the \
        model's pads. An element picks its state by `state`; one without, or naming a state \
        the model lacks, runs the first, with a warning. A model of one file, without states, \
        is refused: delete it first.",
    responses(
        (status = OK, body = PartModelInfo, description = "The part model"),
        (status = BAD_REQUEST, body = ErrorBody, description = "An empty name, a file that doesn't read, ports unlike the first state's, or a model of one file"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn set_part_state(
    State(state): State<AppState>,
    Path(PartStatePath {
        project_id,
        part_number,
        state: name,
    }): Path<PartStatePath>,
    Json(input): Json<PartStateInput>,
) -> ApiResult<Json<PartModelInfo>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let before = project.elements();
    let info = project
        .set_part_state((&part_number, &name), input)
        .map_err(project_error)?;
    publish(&state, project_id, &project, before);
    Ok(Json(info))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    delete,
    path = "/{project_id}/part-models/{part_number}/states/{state}",
    params(PartStatePath),
    description = "Removes a named state; the next becomes the first, and the last removes the \
        model.",
    responses(
        (status = NO_CONTENT, description = "State removed"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open, or it has no model of that part number or no such state"),
    ),
)]
async fn delete_part_state(
    State(state): State<AppState>,
    Path(PartStatePath {
        project_id,
        part_number,
        state: name,
    }): Path<PartStatePath>,
) -> ApiResult<StatusCode> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let before = project.elements();
    project
        .delete_part_state(&part_number, &name)
        .map_err(project_error)?;
    publish(&state, project_id, &project, before);
    Ok(StatusCode::NO_CONTENT)
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    delete,
    path = "/{project_id}/part-models/{part_number}",
    params(PartModelPath),
    description = "Removes the part number's model, its states with it: elements that name it \
        run as their circuits, the ideal values, and a board's multipin parts lose theirs.",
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
    let before = project.elements();
    project
        .delete_part_model(&part_number)
        .map_err(project_error)?;
    publish(&state, project_id, &project, before);
    Ok(StatusCode::NO_CONTENT)
}
