use super::{
    ApiError, ApiResult, ProjectPath, get_project, project_error,
    setups::{leaving_out, publish_touched},
};
use crate::{app_state::AppState, events::ProjectChangeKind};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use odezva_core::{
    api_error::ErrorBody,
    data::{
        output::{OutputId, OutputInfo, OutputInput, OutputPatch},
        project::{Project, ProjectId},
        setup::Switchable,
    },
};
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_outputs, create_output))
        .routes(routes!(output, update_output, delete_output))
}

#[derive(Deserialize, IntoParams)]
struct OutputPath {
    project_id: ProjectId,
    output_id: OutputId,
}

pub(super) fn publish(
    state: &AppState,
    project_id: ProjectId,
    project: &Project,
    updated: Vec<OutputInfo>,
    deleted: Vec<OutputId>,
) {
    state.publish(
        project_id,
        project,
        ProjectChangeKind::Outputs { updated, deleted },
    );
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/outputs",
    params(ProjectPath),
    responses(
        (status = OK, body = Vec<OutputInfo>, description = "Outputs in id order"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn list_outputs(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<Vec<OutputInfo>>> {
    let project = get_project(&state, project_id).await?;
    Ok(Json(project.read().await.outputs()))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{project_id}/outputs",
    params(ProjectPath),
    request_body = OutputInput,
    description = "Creates an output: a field probe, a field monitor or S-parameters. Its fields \
        must be constant.",
    responses(
        (status = CREATED, body = OutputInfo, description = "Output created"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty or duplicate name, unknown excitation, or a field uses $t, $x, $y or $z"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn create_output(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(input): Json<OutputInput>,
) -> ApiResult<(StatusCode, Json<OutputInfo>)> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let id = project.create_output(input).map_err(project_error)?;
    let info = project.output(id).expect("created output exists");
    publish(&state, project_id, &project, vec![info.clone()], Vec::new());
    Ok((StatusCode::CREATED, Json(info)))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/outputs/{output_id}",
    params(OutputPath),
    responses(
        (status = OK, body = OutputInfo, description = "The output"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or output not found"),
    ),
)]
async fn output(
    State(state): State<AppState>,
    Path(OutputPath {
        project_id,
        output_id,
    }): Path<OutputPath>,
) -> ApiResult<Json<OutputInfo>> {
    let project = get_project(&state, project_id).await?;
    let info = project.read().await.output(output_id);
    info.map(Json)
        .ok_or_else(|| ApiError::not_found(format!("output {output_id} not found")))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    patch,
    path = "/{project_id}/outputs/{output_id}",
    params(OutputPath),
    request_body = OutputPatch,
    description = "Changes the given fields. The update is atomic: if a field is rejected, nothing \
        changes.",
    responses(
        (status = OK, body = OutputInfo, description = "The updated output"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty or duplicate name, unknown excitation, or a field uses $t, $x, $y or $z"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or output not found"),
    ),
)]
async fn update_output(
    State(state): State<AppState>,
    Path(OutputPath {
        project_id,
        output_id,
    }): Path<OutputPath>,
    Json(patch): Json<OutputPatch>,
) -> ApiResult<Json<OutputInfo>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project
        .update_output(output_id, patch)
        .map_err(project_error)?;
    let info = project.output(output_id).expect("updated output exists");
    publish(&state, project_id, &project, vec![info.clone()], Vec::new());
    Ok(Json(info))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    delete,
    path = "/{project_id}/outputs/{output_id}",
    params(OutputPath),
    responses(
        (status = NO_CONTENT, description = "Output deleted"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or output not found"),
    ),
)]
async fn delete_output(
    State(state): State<AppState>,
    Path(OutputPath {
        project_id,
        output_id,
    }): Path<OutputPath>,
) -> ApiResult<StatusCode> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let touched = leaving_out(&project, |entity| entity == Switchable::Output(output_id));
    project.delete_output(output_id).map_err(project_error)?;
    publish(&state, project_id, &project, Vec::new(), vec![output_id]);
    publish_touched(&state, project_id, &project, touched);
    Ok(StatusCode::NO_CONTENT)
}
