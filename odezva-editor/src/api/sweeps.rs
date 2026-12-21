use super::{ApiError, ApiResult, ProjectPath, get_project, project_error};
use crate::{app_state::AppState, events::ProjectChangeKind};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use odezva_core::{
    api_error::{ErrorBody, ErrorCode},
    data::{
        project::{Project, ProjectId},
        sweep::{Sweep, SweepId, SweepInfo, SweepPatch},
    },
    jobs::{SubmitError, SweepSpec},
};
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_sweeps, create_sweep))
        .routes(routes!(sweep, update_sweep, delete_sweep))
        .routes(routes!(sweep_spec))
}

#[derive(Deserialize, IntoParams)]
struct SweepPath {
    project_id: ProjectId,
    sweep_id: SweepId,
}

fn publish(
    state: &AppState,
    project_id: ProjectId,
    project: &Project,
    updated: Vec<SweepInfo>,
    deleted: Vec<SweepId>,
) {
    state.publish(
        project_id,
        project,
        ProjectChangeKind::Sweeps { updated, deleted },
    );
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/sweeps",
    params(ProjectPath),
    responses(
        (status = OK, body = Vec<SweepInfo>, description = "Sweeps in id order"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn list_sweeps(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<Vec<SweepInfo>>> {
    let project = get_project(&state, project_id).await?;
    Ok(Json(project.read().await.sweeps()))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{project_id}/sweeps",
    params(ProjectPath),
    request_body = Sweep,
    description = "Creates a parameter sweep: a setup run once per point, each point giving the \
        swept parameters other values. A parameter's values are a `list` of expressions, or \
        `from` and `to` with a `count` (both ends included; `spacing: \"log\"` for equal \
        ratios) or a `step`. `combine` is `all` \
        (every combination, the first parameter changing slowest; the default) or `together` \
        (the n-th values together, lists of one length). At most 10000 points. A sweep \
        changes no model.",
    responses(
        (status = CREATED, body = SweepInfo, description = "Sweep created"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty or duplicate name, unknown setup or parameter, a parameter swept twice, or values that make no points"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn create_sweep(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(input): Json<Sweep>,
) -> ApiResult<(StatusCode, Json<SweepInfo>)> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let id = project.create_sweep(input).map_err(project_error)?;
    let info = project.sweep(id).expect("created sweep exists");
    publish(&state, project_id, &project, vec![info.clone()], Vec::new());
    Ok((StatusCode::CREATED, Json(info)))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/sweeps/{sweep_id}",
    params(SweepPath),
    responses(
        (status = OK, body = SweepInfo, description = "The sweep"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or sweep not found"),
    ),
)]
async fn sweep(
    State(state): State<AppState>,
    Path(SweepPath {
        project_id,
        sweep_id,
    }): Path<SweepPath>,
) -> ApiResult<Json<SweepInfo>> {
    let project = get_project(&state, project_id).await?;
    let info = project.read().await.sweep(sweep_id);
    info.map(Json)
        .ok_or_else(|| ApiError::not_found(format!("sweep {sweep_id} not found")))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    patch,
    path = "/{project_id}/sweeps/{sweep_id}",
    params(SweepPath),
    request_body = SweepPatch,
    description = "Changes the given fields. The update is atomic: if a field is rejected, nothing \
        changes.",
    responses(
        (status = OK, body = SweepInfo, description = "The updated sweep"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty or duplicate name, unknown setup or parameter, a parameter swept twice, or values that make no points"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or sweep not found"),
    ),
)]
async fn update_sweep(
    State(state): State<AppState>,
    Path(SweepPath {
        project_id,
        sweep_id,
    }): Path<SweepPath>,
    Json(patch): Json<SweepPatch>,
) -> ApiResult<Json<SweepInfo>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project
        .update_sweep(sweep_id, patch)
        .map_err(project_error)?;
    let info = project.sweep(sweep_id).expect("updated sweep exists");
    publish(&state, project_id, &project, vec![info.clone()], Vec::new());
    Ok(Json(info))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    delete,
    path = "/{project_id}/sweeps/{sweep_id}",
    params(SweepPath),
    responses(
        (status = NO_CONTENT, description = "Sweep deleted"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or sweep not found"),
    ),
)]
async fn delete_sweep(
    State(state): State<AppState>,
    Path(SweepPath {
        project_id,
        sweep_id,
    }): Path<SweepPath>,
) -> ApiResult<StatusCode> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project.delete_sweep(sweep_id).map_err(project_error)?;
    publish(&state, project_id, &project, Vec::new(), vec![sweep_id]);
    Ok(StatusCode::NO_CONTENT)
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/sweeps/{sweep_id}/sweep-spec",
    params(SweepPath),
    description = "A snapshot of the project as it is now for running the sweep, to submit to \
        the job service's `POST /api/jobs/sweep`: the setup's job spec and every point's \
        values. Rejected unless the setup can run as the project is; a point whose values \
        make the model invalid fails alone when it runs.",
    responses(
        (status = OK, body = SweepSpec, description = "The spec"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or sweep not found"),
        (status = CONFLICT, body = ErrorBody, description = "The setup cannot run; `issues` says why"),
    ),
)]
async fn sweep_spec(
    State(state): State<AppState>,
    Path(SweepPath {
        project_id,
        sweep_id,
    }): Path<SweepPath>,
) -> ApiResult<Json<SweepSpec>> {
    let project = get_project(&state, project_id).await?;
    let error = match SweepSpec::new(&*project.read().await, sweep_id, Some(project_id)) {
        Ok(spec) => return Ok(Json(spec)),
        Err(error) => error,
    };
    let message = error.to_string();
    Err(match error {
        SubmitError::SetupNotFound(_)
        | SubmitError::SweepNotFound(_)
        | SubmitError::OptimizationNotFound(_) => ApiError::not_found(message),
        SubmitError::NotRunnable { issues } => ApiError(ErrorBody {
            issues: Some(issues),
            ..ErrorBody::new(ErrorCode::NotRunnable, message)
        }),
        SubmitError::Snapshot(_) | SubmitError::Value { .. } => ApiError::internal(message),
        SubmitError::Goal { .. } => ApiError::new(ErrorCode::InvalidRequest, message),
    })
}
