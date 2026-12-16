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
        group::GroupId,
        object::{ObjectId, ObjectInfo, ObjectInput, ObjectPatch},
        project::{Project, ProjectId},
        setup::Switchable,
    },
};
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_geometry, create_object, replace_geometry))
        .routes(routes!(object, update_object, delete_object))
}

#[derive(Deserialize, IntoParams)]
struct ObjectPath {
    project_id: ProjectId,
    object_id: ObjectId,
}

/// Publishes the whole tree: any edit can move its siblings' indexes, and
/// siblings are objects and groups alike.
pub(super) fn publish_tree(
    state: &AppState,
    project_id: ProjectId,
    project: &Project,
    deleted_objects: Vec<ObjectId>,
    deleted_groups: Vec<GroupId>,
) {
    state.publish(
        project_id,
        project,
        ProjectChangeKind::Geometry {
            updated: project.geometry(),
            deleted: deleted_objects,
        },
    );
    state.publish(
        project_id,
        project,
        ProjectChangeKind::Groups {
            updated: project.groups(),
            deleted: deleted_groups,
        },
    );
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/geometry",
    params(ProjectPath),
    responses(
        (status = OK, body = Vec<ObjectInfo>, description = "Objects in id order"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn list_geometry(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<Vec<ObjectInfo>>> {
    let project = get_project(&state, project_id).await?;
    Ok(Json(project.read().await.geometry()))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{project_id}/geometry",
    params(ProjectPath),
    request_body = ObjectInput,
    description = "Creates an object. Shape fields are lengths in the project's unit and must be constant.",
    responses(
        (status = CREATED, body = ObjectInfo, description = "Object created"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty or duplicate name, unknown material, or a shape field uses $t, $x, $y or $z"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn create_object(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(input): Json<ObjectInput>,
) -> ApiResult<(StatusCode, Json<ObjectInfo>)> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let id = project.create_object(input).map_err(project_error)?;
    let info = project.object(id).expect("created object exists");
    publish_tree(&state, project_id, &project, Vec::new(), Vec::new());
    Ok((StatusCode::CREATED, Json(info)))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    put,
    path = "/{project_id}/geometry",
    params(ProjectPath),
    request_body = Vec<ObjectInput>,
    description = "Replaces all objects. The new objects get ids 0, 1, … in request order. \
        Nothing changes if any object is rejected.",
    responses(
        (status = OK, body = Vec<ObjectInfo>, description = "The new objects"),
        (status = BAD_REQUEST, body = ErrorBody, description = "An object is rejected; nothing changes"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn replace_geometry(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(inputs): Json<Vec<ObjectInput>>,
) -> ApiResult<Json<Vec<ObjectInfo>>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let old = project.object_ids();
    let touched = leaving_out(&project, |entity| matches!(entity, Switchable::Object(_)));
    project.replace_geometry(inputs).map_err(project_error)?;
    let objects = project.geometry();
    let deleted = old
        .into_iter()
        .filter(|id| objects.iter().all(|object| object.id != *id))
        .collect();
    publish_tree(&state, project_id, &project, deleted, Vec::new());
    publish_touched(&state, project_id, &project, touched);
    Ok(Json(objects))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/geometry/{object_id}",
    params(ObjectPath),
    responses(
        (status = OK, body = ObjectInfo, description = "The object"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or object not found"),
    ),
)]
async fn object(
    State(state): State<AppState>,
    Path(ObjectPath {
        project_id,
        object_id,
    }): Path<ObjectPath>,
) -> ApiResult<Json<ObjectInfo>> {
    let project = get_project(&state, project_id).await?;
    let info = project.read().await.object(object_id);
    info.map(Json)
        .ok_or_else(|| ApiError::not_found(format!("object {object_id} not found")))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    patch,
    path = "/{project_id}/geometry/{object_id}",
    params(ObjectPath),
    request_body = ObjectPatch,
    description = "Changes the given fields. The update is atomic: if a field is rejected, nothing changes.",
    responses(
        (status = OK, body = ObjectInfo, description = "The updated object"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty or duplicate name, unknown material, or a shape field uses $t, $x, $y or $z"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or object not found"),
    ),
)]
async fn update_object(
    State(state): State<AppState>,
    Path(ObjectPath {
        project_id,
        object_id,
    }): Path<ObjectPath>,
    Json(patch): Json<ObjectPatch>,
) -> ApiResult<Json<ObjectInfo>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project
        .update_object(object_id, patch)
        .map_err(project_error)?;
    let info = project.object(object_id).expect("updated object exists");
    publish_tree(&state, project_id, &project, Vec::new(), Vec::new());
    Ok(Json(info))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    delete,
    path = "/{project_id}/geometry/{object_id}",
    params(ObjectPath),
    responses(
        (status = NO_CONTENT, description = "Object deleted"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or object not found"),
    ),
)]
async fn delete_object(
    State(state): State<AppState>,
    Path(ObjectPath {
        project_id,
        object_id,
    }): Path<ObjectPath>,
) -> ApiResult<StatusCode> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let touched = leaving_out(&project, |entity| entity == Switchable::Object(object_id));
    project.delete_object(object_id).map_err(project_error)?;
    publish_tree(&state, project_id, &project, vec![object_id], Vec::new());
    publish_touched(&state, project_id, &project, touched);
    Ok(StatusCode::NO_CONTENT)
}
