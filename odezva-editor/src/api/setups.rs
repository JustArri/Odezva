use super::{ApiResult, ProjectPath, get_project, project_error};
use crate::{app_state::AppState, events::ProjectChangeKind};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use odezva_core::{
    data::{
        model::ModelIssue,
        project::{Project, ProjectId},
        setup::{SetupId, SetupInfo, SetupInput, SetupPatch},
    },
    jobs::{JobSpec, SubmitError},
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_setups, create_setup))
        .routes(routes!(setup, update_setup, delete_setup))
        .routes(routes!(job_spec))
}

#[derive(Deserialize, IntoParams)]
struct SetupPath {
    project_id: ProjectId,
    setup_id: SetupId,
}

fn publish(
    state: &AppState,
    project_id: ProjectId,
    project: &Project,
    updated: Vec<SetupInfo>,
    deleted: Vec<SetupId>,
) {
    state.publish(
        project_id,
        project,
        ProjectChangeKind::Setups { updated, deleted },
    );
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/setups",
    params(ProjectPath),
    responses(
        (status = OK, body = Vec<SetupInfo>, description = "Setups in id order"),
        (status = NOT_FOUND, body = String, description = "Project is not open"),
    ),
)]
async fn list_setups(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<Vec<SetupInfo>>> {
    let project = get_project(&state, project_id).await?;
    Ok(Json(project.read().await.setups()))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{project_id}/setups",
    params(ProjectPath),
    request_body = SetupInput,
    description = "Creates a simulation setup: one solver's settings. Its fields must be \
        constant. The model checks it against the solver's capabilities (see /solvers).",
    responses(
        (status = CREATED, body = SetupInfo, description = "Setup created"),
        (status = BAD_REQUEST, body = String, description = "Empty or duplicate name, unknown excitation, or a field uses $t, $x, $y or $z"),
        (status = NOT_FOUND, body = String, description = "Project is not open"),
    ),
)]
async fn create_setup(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(input): Json<SetupInput>,
) -> ApiResult<(StatusCode, Json<SetupInfo>)> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let id = project.create_setup(input).map_err(project_error)?;
    let info = project.setup(id).expect("created setup exists");
    publish(&state, project_id, &project, vec![info.clone()], Vec::new());
    Ok((StatusCode::CREATED, Json(info)))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/setups/{setup_id}",
    params(SetupPath),
    responses(
        (status = OK, body = SetupInfo, description = "The setup"),
        (status = NOT_FOUND, body = String, description = "Project is not open or setup not found"),
    ),
)]
async fn setup(
    State(state): State<AppState>,
    Path(SetupPath {
        project_id,
        setup_id,
    }): Path<SetupPath>,
) -> ApiResult<Json<SetupInfo>> {
    let project = get_project(&state, project_id).await?;
    let info = project.read().await.setup(setup_id);
    info.map(Json)
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("setup {setup_id} not found")))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    patch,
    path = "/{project_id}/setups/{setup_id}",
    params(SetupPath),
    request_body = SetupPatch,
    description = "Changes the given fields. The update is atomic: if a field is rejected, nothing \
        changes.",
    responses(
        (status = OK, body = SetupInfo, description = "The updated setup"),
        (status = BAD_REQUEST, body = String, description = "Empty or duplicate name, unknown excitation, or a field uses $t, $x, $y or $z"),
        (status = NOT_FOUND, body = String, description = "Project is not open or setup not found"),
    ),
)]
async fn update_setup(
    State(state): State<AppState>,
    Path(SetupPath {
        project_id,
        setup_id,
    }): Path<SetupPath>,
    Json(patch): Json<SetupPatch>,
) -> ApiResult<Json<SetupInfo>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project
        .update_setup(setup_id, patch)
        .map_err(project_error)?;
    let info = project.setup(setup_id).expect("updated setup exists");
    publish(&state, project_id, &project, vec![info.clone()], Vec::new());
    Ok(Json(info))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    delete,
    path = "/{project_id}/setups/{setup_id}",
    params(SetupPath),
    responses(
        (status = NO_CONTENT, description = "Setup deleted"),
        (status = NOT_FOUND, body = String, description = "Project is not open or setup not found"),
    ),
)]
async fn delete_setup(
    State(state): State<AppState>,
    Path(SetupPath {
        project_id,
        setup_id,
    }): Path<SetupPath>,
) -> ApiResult<StatusCode> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project.delete_setup(setup_id).map_err(project_error)?;
    publish(&state, project_id, &project, Vec::new(), vec![setup_id]);
    Ok(StatusCode::NO_CONTENT)
}

//--------------------------------------------------------------------------------------------------

/// Why a setup cannot run, with the model issues to fix.
#[derive(Debug, Serialize, ToSchema)]
pub struct RunRejected {
    pub message: String,
    pub issues: Vec<ModelIssue>,
}

#[utoipa::path(
    get,
    path = "/{project_id}/setups/{setup_id}/job-spec",
    params(SetupPath),
    description = "A snapshot of the project as it is now for running the setup, to submit to \
        the job service's `POST /api/jobs`. The model is built from the current definition, \
        whether or not it is dirty. Rejected unless the model has no issues, in general or for \
        this setup.",
    responses(
        (status = OK, body = JobSpec, description = "The spec"),
        (status = NOT_FOUND, body = String, description = "Project is not open or setup not found"),
        (status = CONFLICT, body = RunRejected, description = "The setup cannot run; `issues` says why"),
    ),
)]
async fn job_spec(
    State(state): State<AppState>,
    Path(SetupPath {
        project_id,
        setup_id,
    }): Path<SetupPath>,
) -> Response {
    let project = match get_project(&state, project_id).await {
        Ok(project) => project,
        Err(error) => return error.into_response(),
    };
    let error = match JobSpec::new(&*project.read().await, setup_id, Some(project_id)) {
        Ok(spec) => return Json(spec).into_response(),
        Err(error) => error,
    };
    let message = error.to_string();
    match error {
        SubmitError::SetupNotFound(_) => (StatusCode::NOT_FOUND, message).into_response(),
        SubmitError::NotRunnable { issues } => {
            (StatusCode::CONFLICT, Json(RunRejected { message, issues })).into_response()
        }
        SubmitError::Snapshot(_) => (StatusCode::INTERNAL_SERVER_ERROR, message).into_response(),
    }
}
