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
        excitation::{ExcitationId, ExcitationInfo, ExcitationInput, ExcitationPatch},
        project::{Project, ProjectId},
        setup::Switchable,
    },
};
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_excitations, create_excitation))
        .routes(routes!(excitation, update_excitation, delete_excitation))
}

#[derive(Deserialize, IntoParams)]
struct ExcitationPath {
    project_id: ProjectId,
    excitation_id: ExcitationId,
}

pub(super) fn publish(
    state: &AppState,
    project_id: ProjectId,
    project: &Project,
    updated: Vec<ExcitationInfo>,
    deleted: Vec<ExcitationId>,
) {
    state.publish(
        project_id,
        project,
        ProjectChangeKind::Excitations { updated, deleted },
    );
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/excitations",
    params(ProjectPath),
    responses(
        (status = OK, body = Vec<ExcitationInfo>, description = "Excitations in id order"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn list_excitations(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<Vec<ExcitationInfo>>> {
    let project = get_project(&state, project_id).await?;
    Ok(Json(project.read().await.excitations()))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{project_id}/excitations",
    params(ProjectPath),
    request_body = ExcitationInput,
    description = "Creates an excitation, driven by the built-in Gaussian signal unless `signal` \
        is given. Its fields must be constant.",
    responses(
        (status = CREATED, body = ExcitationInfo, description = "Excitation created"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty or duplicate name, unknown signal, or a field uses $t, $x, $y or $z"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn create_excitation(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(input): Json<ExcitationInput>,
) -> ApiResult<(StatusCode, Json<ExcitationInfo>)> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let id = project.create_excitation(input).map_err(project_error)?;
    let info = project.excitation(id).expect("created excitation exists");
    publish(&state, project_id, &project, vec![info.clone()], Vec::new());
    Ok((StatusCode::CREATED, Json(info)))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/excitations/{excitation_id}",
    params(ExcitationPath),
    responses(
        (status = OK, body = ExcitationInfo, description = "The excitation"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or excitation not found"),
    ),
)]
async fn excitation(
    State(state): State<AppState>,
    Path(ExcitationPath {
        project_id,
        excitation_id,
    }): Path<ExcitationPath>,
) -> ApiResult<Json<ExcitationInfo>> {
    let project = get_project(&state, project_id).await?;
    let info = project.read().await.excitation(excitation_id);
    info.map(Json)
        .ok_or_else(|| ApiError::not_found(format!("excitation {excitation_id} not found")))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    patch,
    path = "/{project_id}/excitations/{excitation_id}",
    params(ExcitationPath),
    request_body = ExcitationPatch,
    description = "Changes the given fields. The update is atomic: if a field is rejected, nothing \
        changes.",
    responses(
        (status = OK, body = ExcitationInfo, description = "The updated excitation"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty or duplicate name, unknown signal, or a field uses $t, $x, $y or $z"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or excitation not found"),
    ),
)]
async fn update_excitation(
    State(state): State<AppState>,
    Path(ExcitationPath {
        project_id,
        excitation_id,
    }): Path<ExcitationPath>,
    Json(patch): Json<ExcitationPatch>,
) -> ApiResult<Json<ExcitationInfo>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project
        .update_excitation(excitation_id, patch)
        .map_err(project_error)?;
    let info = project
        .excitation(excitation_id)
        .expect("updated excitation exists");
    publish(&state, project_id, &project, vec![info.clone()], Vec::new());
    Ok(Json(info))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    delete,
    path = "/{project_id}/excitations/{excitation_id}",
    params(ExcitationPath),
    description = "Deletes an excitation. Rejected while an S-parameters output or a setup lists it.",
    responses(
        (status = NO_CONTENT, description = "Excitation deleted"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or excitation not found"),
        (status = CONFLICT, body = ErrorBody, description = "An output or setup lists the excitation; the message names them"),
    ),
)]
async fn delete_excitation(
    State(state): State<AppState>,
    Path(ExcitationPath {
        project_id,
        excitation_id,
    }): Path<ExcitationPath>,
) -> ApiResult<StatusCode> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let touched = leaving_out(&project, |entity| {
        entity == Switchable::Excitation(excitation_id)
    });
    project
        .delete_excitation(excitation_id)
        .map_err(project_error)?;
    publish(
        &state,
        project_id,
        &project,
        Vec::new(),
        vec![excitation_id],
    );
    publish_touched(&state, project_id, &project, touched);
    Ok(StatusCode::NO_CONTENT)
}
