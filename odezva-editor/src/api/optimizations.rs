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
        optimization::{Optimization, OptimizationId, OptimizationInfo, OptimizationPatch},
        project::{Project, ProjectId},
    },
    jobs::{SubmitError, study::StudySpec},
};
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_optimizations, create_optimization))
        .routes(routes!(
            optimization,
            update_optimization,
            delete_optimization
        ))
        .routes(routes!(study_spec))
}

#[derive(Deserialize, IntoParams)]
struct OptimizationPath {
    project_id: ProjectId,
    optimization_id: OptimizationId,
}

fn publish(
    state: &AppState,
    project_id: ProjectId,
    project: &Project,
    updated: Vec<OptimizationInfo>,
    deleted: Vec<OptimizationId>,
) {
    state.publish(
        project_id,
        project,
        ProjectChangeKind::Optimizations { updated, deleted },
    );
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/optimizations",
    params(ProjectPath),
    responses(
        (status = OK, body = Vec<OptimizationInfo>, description = "Optimizations in id order"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn list_optimizations(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<Vec<OptimizationInfo>>> {
    let project = get_project(&state, project_id).await?;
    Ok(Json(project.read().await.optimizations()))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{project_id}/optimizations",
    params(ProjectPath),
    request_body = Optimization,
    description = "Creates an optimization: the setup run at points chosen within the \
        `parameters`' bounds (`min`, `max`, `start` by default their middle), each scored by \
        the `goals` (frequencies in the project's unit), the points' cost to lower. `drive` is \
        `auto` (the `algorithm` alone, the default), `assisted` (each batch waits for approval \
        on the study and may be changed) or `external` (the client chooses the points and may \
        tell costs of its own). `algorithm` is `nelder_mead` (the default) or `cma_es`, whose \
        population is `batch`. It stops at `budget` points (default 100) or when its search \
        has shrunk below `tolerance` (a fraction of the bounds, default 0.001). With no goals, \
        the client tells every point's cost. An optimization changes no model.",
    responses(
        (status = CREATED, body = OptimizationInfo, description = "Optimization created"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty or duplicate name, unknown setup or parameter, a parameter varied twice, bounds, budget, batch or tolerance not valid, or a weight below 0"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn create_optimization(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(input): Json<Optimization>,
) -> ApiResult<(StatusCode, Json<OptimizationInfo>)> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let id = project.create_optimization(input).map_err(project_error)?;
    let info = project
        .optimization(id)
        .expect("created optimization exists");
    publish(&state, project_id, &project, vec![info.clone()], Vec::new());
    Ok((StatusCode::CREATED, Json(info)))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/optimizations/{optimization_id}",
    params(OptimizationPath),
    responses(
        (status = OK, body = OptimizationInfo, description = "The optimization"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or optimization not found"),
    ),
)]
async fn optimization(
    State(state): State<AppState>,
    Path(OptimizationPath {
        project_id,
        optimization_id,
    }): Path<OptimizationPath>,
) -> ApiResult<Json<OptimizationInfo>> {
    let project = get_project(&state, project_id).await?;
    let info = project.read().await.optimization(optimization_id);
    info.map(Json)
        .ok_or_else(|| ApiError::not_found(format!("optimization {optimization_id} not found")))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    patch,
    path = "/{project_id}/optimizations/{optimization_id}",
    params(OptimizationPath),
    request_body = OptimizationPatch,
    description = "Changes the given fields. The update is atomic: if a field is rejected, nothing \
        changes.",
    responses(
        (status = OK, body = OptimizationInfo, description = "The updated optimization"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty or duplicate name, unknown setup or parameter, a parameter varied twice, bounds, budget, batch or tolerance not valid, or a weight below 0"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or optimization not found"),
    ),
)]
async fn update_optimization(
    State(state): State<AppState>,
    Path(OptimizationPath {
        project_id,
        optimization_id,
    }): Path<OptimizationPath>,
    Json(patch): Json<OptimizationPatch>,
) -> ApiResult<Json<OptimizationInfo>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project
        .update_optimization(optimization_id, patch)
        .map_err(project_error)?;
    let info = project
        .optimization(optimization_id)
        .expect("updated optimization exists");
    publish(&state, project_id, &project, vec![info.clone()], Vec::new());
    Ok(Json(info))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    delete,
    path = "/{project_id}/optimizations/{optimization_id}",
    params(OptimizationPath),
    responses(
        (status = NO_CONTENT, description = "Optimization deleted"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or optimization not found"),
    ),
)]
async fn delete_optimization(
    State(state): State<AppState>,
    Path(OptimizationPath {
        project_id,
        optimization_id,
    }): Path<OptimizationPath>,
) -> ApiResult<StatusCode> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project
        .delete_optimization(optimization_id)
        .map_err(project_error)?;
    publish(
        &state,
        project_id,
        &project,
        Vec::new(),
        vec![optimization_id],
    );
    Ok(StatusCode::NO_CONTENT)
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/optimizations/{optimization_id}/study-spec",
    params(OptimizationPath),
    description = "A snapshot of the project as it is now for running the optimization, to \
        submit to the job service's `POST /api/jobs/study`: the setup's job spec, the goals \
        with their frequencies in Hz, the budget and, unless the client drives, the search. \
        Rejected unless the setup can run as the project is.",
    responses(
        (status = OK, body = StudySpec, description = "The spec"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or optimization not found"),
        (status = CONFLICT, body = ErrorBody, description = "The setup cannot run; `issues` says why"),
    ),
)]
async fn study_spec(
    State(state): State<AppState>,
    Path(OptimizationPath {
        project_id,
        optimization_id,
    }): Path<OptimizationPath>,
) -> ApiResult<Json<StudySpec>> {
    let project = get_project(&state, project_id).await?;
    let error = match StudySpec::new(&*project.read().await, optimization_id, Some(project_id)) {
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
