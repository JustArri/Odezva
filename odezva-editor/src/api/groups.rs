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
        group::{GroupId, GroupInfo, GroupInput, GroupPatch},
        project::{Project, ProjectId},
    },
};
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_groups, create_group))
        .routes(routes!(group, update_group, delete_group))
}

#[derive(Deserialize, IntoParams)]
struct GroupPath {
    project_id: ProjectId,
    group_id: GroupId,
}

fn publish(
    state: &AppState,
    project_id: ProjectId,
    project: &Project,
    updated: Vec<GroupInfo>,
    deleted: Vec<GroupId>,
) {
    state.publish(
        project_id,
        project,
        ProjectChangeKind::Groups { updated, deleted },
    );
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/groups",
    params(ProjectPath),
    responses(
        (status = OK, body = Vec<GroupInfo>, description = "Groups in id order"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn list_groups(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<Vec<GroupInfo>>> {
    let project = get_project(&state, project_id).await?;
    Ok(Json(project.read().await.groups()))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{project_id}/groups",
    params(ProjectPath),
    request_body = GroupInput,
    description = "Creates a group of the geometry tree. Its transform applies to the objects and groups in it, after their own.",
    responses(
        (status = CREATED, body = GroupInfo, description = "Group created"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty or duplicate name, unknown parent or one inside the group, or a transform field uses $t, $x, $y or $z"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn create_group(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(input): Json<GroupInput>,
) -> ApiResult<(StatusCode, Json<GroupInfo>)> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let id = project.create_group(input).map_err(project_error)?;
    let info = project.group(id).expect("created group exists");
    publish(&state, project_id, &project, vec![info.clone()], Vec::new());
    Ok((StatusCode::CREATED, Json(info)))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/groups/{group_id}",
    params(GroupPath),
    responses(
        (status = OK, body = GroupInfo, description = "The group"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or group not found"),
    ),
)]
async fn group(
    State(state): State<AppState>,
    Path(GroupPath {
        project_id,
        group_id,
    }): Path<GroupPath>,
) -> ApiResult<Json<GroupInfo>> {
    let project = get_project(&state, project_id).await?;
    let info = project.read().await.group(group_id);
    info.map(Json)
        .ok_or_else(|| ApiError::not_found(format!("group {group_id} not found")))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    patch,
    path = "/{project_id}/groups/{group_id}",
    params(GroupPath),
    request_body = GroupPatch,
    description = "Changes the given fields. The update is atomic: if a field is rejected, nothing changes.",
    responses(
        (status = OK, body = GroupInfo, description = "The updated group"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty or duplicate name, unknown parent or one inside the group, or a transform field uses $t, $x, $y or $z"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or group not found"),
    ),
)]
async fn update_group(
    State(state): State<AppState>,
    Path(GroupPath {
        project_id,
        group_id,
    }): Path<GroupPath>,
    Json(patch): Json<GroupPatch>,
) -> ApiResult<Json<GroupInfo>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project
        .update_group(group_id, patch)
        .map_err(project_error)?;
    let info = project.group(group_id).expect("updated object exists");
    publish(&state, project_id, &project, vec![info.clone()], Vec::new());
    Ok(Json(info))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    delete,
    path = "/{project_id}/groups/{group_id}",
    params(GroupPath),
    responses(
        (status = NO_CONTENT, description = "Group deleted"),
        (status = CONFLICT, body = ErrorBody, description = "The group is not empty"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or group not found"),
    ),
)]
async fn delete_group(
    State(state): State<AppState>,
    Path(GroupPath {
        project_id,
        group_id,
    }): Path<GroupPath>,
) -> ApiResult<StatusCode> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project.delete_group(group_id).map_err(project_error)?;
    publish(&state, project_id, &project, Vec::new(), vec![group_id]);
    Ok(StatusCode::NO_CONTENT)
}
