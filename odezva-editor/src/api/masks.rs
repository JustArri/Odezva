use super::{ApiError, ApiResult, ProjectPath, get_project, project_error};
use crate::{app_state::AppState, events::ProjectChangeKind};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use odezva_core::{
    api_error::ErrorBody,
    data::{
        mask::{Mask, MaskId, MaskInfo, MaskPatch},
        project::{Project, ProjectId},
    },
};
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_masks, create_mask))
        .routes(routes!(mask, update_mask, delete_mask))
}

#[derive(Deserialize, IntoParams)]
struct MaskPath {
    project_id: ProjectId,
    mask_id: MaskId,
}

fn publish(
    state: &AppState,
    project_id: ProjectId,
    project: &Project,
    updated: Vec<MaskInfo>,
    deleted: Vec<MaskId>,
) {
    state.publish(
        project_id,
        project,
        ProjectChangeKind::Masks { updated, deleted },
    );
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/masks",
    params(ProjectPath),
    responses(
        (status = OK, body = Vec<MaskInfo>, description = "Masks in id order"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn list_masks(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<Vec<MaskInfo>>> {
    let project = get_project(&state, project_id).await?;
    Ok(Json(project.read().await.masks()))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{project_id}/masks",
    params(ProjectPath),
    request_body = Mask,
    description = "Creates a mask: a grid of cell states, `size` cells per direction (one to \
        three, at most 10000 cells), each from 0 to `levels - 1` (2 to 36; 2 by default). An \
        array whose `cells.mask` names it gives each copy its cell's state: `$m` in the \
        array's contents, and a copy in state 0 left out unless `cells.absent` is false. \
        `symmetry` ties cells together over the first two directions: `none`, `mirror-x`, \
        `mirror-y`, `mirror-xy`, `diagonal`, `c4` or `c4v` (the last three on a square grid). \
        `value` holds the free cells' states, one character each (`0`–`9`, then `a`–`z`), \
        `i` fastest, then `j`, then `k`, each tied set at its first cell. Its name must not be \
        a parameter's: sweeps and optimizations vary masks by name, the value as a string.",
    responses(
        (status = CREATED, body = MaskInfo, description = "Mask created"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty or duplicate name, a parameter's name, or a size, levels, symmetry or value the mask cannot have"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn create_mask(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(input): Json<Mask>,
) -> ApiResult<(StatusCode, Json<MaskInfo>)> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let id = project.create_mask(input).map_err(project_error)?;
    let info = project.mask(id).expect("created mask exists");
    publish(&state, project_id, &project, vec![info.clone()], Vec::new());
    Ok((StatusCode::CREATED, Json(info)))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/masks/{mask_id}",
    params(MaskPath),
    responses(
        (status = OK, body = MaskInfo, description = "The mask"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or mask not found"),
    ),
)]
async fn mask(
    State(state): State<AppState>,
    Path(MaskPath {
        project_id,
        mask_id,
    }): Path<MaskPath>,
) -> ApiResult<Json<MaskInfo>> {
    let project = get_project(&state, project_id).await?;
    let info = project.read().await.mask(mask_id);
    info.map(Json)
        .ok_or_else(|| ApiError::not_found(format!("mask {mask_id} not found")))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    patch,
    path = "/{project_id}/masks/{mask_id}",
    params(MaskPath),
    request_body = MaskPatch,
    description = "Changes the given fields, atomically. A new `size`, `levels` or `symmetry` \
        without a `value` keeps what states it can: cells that stay keep theirs (a tied set its \
        first cell's, states above the new levels the top one), new cells are in the top \
        state. A rename follows into the arrays, sweeps and optimizations that name the mask.",
    responses(
        (status = OK, body = MaskInfo, description = "The updated mask"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty or duplicate name, a parameter's name, or a size, levels, symmetry or value the mask cannot have"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or mask not found"),
    ),
)]
async fn update_mask(
    State(state): State<AppState>,
    Path(MaskPath {
        project_id,
        mask_id,
    }): Path<MaskPath>,
    Json(patch): Json<MaskPatch>,
) -> ApiResult<Json<MaskInfo>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project.update_mask(mask_id, patch).map_err(project_error)?;
    let info = project.mask(mask_id).expect("updated mask exists");
    publish(&state, project_id, &project, vec![info.clone()], Vec::new());
    Ok(Json(info))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    delete,
    path = "/{project_id}/masks/{mask_id}",
    params(MaskPath),
    responses(
        (status = NO_CONTENT, description = "Mask deleted"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or mask not found"),
        (status = CONFLICT, body = ErrorBody, description = "Arrays, sweeps or optimizations use it"),
    ),
)]
async fn delete_mask(
    State(state): State<AppState>,
    Path(MaskPath {
        project_id,
        mask_id,
    }): Path<MaskPath>,
) -> ApiResult<StatusCode> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project.delete_mask(mask_id).map_err(project_error)?;
    publish(&state, project_id, &project, Vec::new(), vec![mask_id]);
    Ok(StatusCode::NO_CONTENT)
}
