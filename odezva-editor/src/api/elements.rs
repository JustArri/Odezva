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
        element::{ElementId, ElementInfo, ElementInput, ElementPatch},
        project::{Project, ProjectId},
        setup::Switchable,
    },
};
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_elements, create_element))
        .routes(routes!(element, update_element, delete_element))
}

#[derive(Deserialize, IntoParams)]
struct ElementPath {
    project_id: ProjectId,
    element_id: ElementId,
}

pub(super) fn publish(
    state: &AppState,
    project_id: ProjectId,
    project: &Project,
    updated: Vec<ElementInfo>,
    deleted: Vec<ElementId>,
) {
    state.publish(
        project_id,
        project,
        ProjectChangeKind::Elements { updated, deleted },
    );
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/elements",
    params(ProjectPath),
    responses(
        (status = OK, body = Vec<ElementInfo>, description = "Elements in id order"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn list_elements(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<Vec<ElementInfo>>> {
    let project = get_project(&state, project_id).await?;
    Ok(Json(project.read().await.elements()))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{project_id}/elements",
    params(ProjectPath),
    request_body = ElementInput,
    description = "Creates a lumped element: an RLC circuit at `position`, a sheet across the \
        domain in 1D. Its values may use $t; its position must be constant.",
    responses(
        (status = CREATED, body = ElementInfo, description = "Element created"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty or duplicate name, a circuit without values, a position in the wrong axes, or a field uses a variable it may not use"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn create_element(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(input): Json<ElementInput>,
) -> ApiResult<(StatusCode, Json<ElementInfo>)> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let id = project.create_element(input).map_err(project_error)?;
    let info = project.element(id).expect("created element exists");
    publish(&state, project_id, &project, vec![info.clone()], Vec::new());
    Ok((StatusCode::CREATED, Json(info)))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/elements/{element_id}",
    params(ElementPath),
    responses(
        (status = OK, body = ElementInfo, description = "The element"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or element not found"),
    ),
)]
async fn element(
    State(state): State<AppState>,
    Path(ElementPath {
        project_id,
        element_id,
    }): Path<ElementPath>,
) -> ApiResult<Json<ElementInfo>> {
    let project = get_project(&state, project_id).await?;
    let info = project.read().await.element(element_id);
    info.map(Json)
        .ok_or_else(|| ApiError::not_found(format!("element {element_id} not found")))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    patch,
    path = "/{project_id}/elements/{element_id}",
    params(ElementPath),
    request_body = ElementPatch,
    description = "Changes the given fields. The update is atomic: if a field is rejected, nothing \
        changes.",
    responses(
        (status = OK, body = ElementInfo, description = "The updated element"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty or duplicate name, a circuit without values, a position in the wrong axes, or a field uses a variable it may not use"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or element not found"),
    ),
)]
async fn update_element(
    State(state): State<AppState>,
    Path(ElementPath {
        project_id,
        element_id,
    }): Path<ElementPath>,
    Json(patch): Json<ElementPatch>,
) -> ApiResult<Json<ElementInfo>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project
        .update_element(element_id, patch)
        .map_err(project_error)?;
    let info = project.element(element_id).expect("updated element exists");
    publish(&state, project_id, &project, vec![info.clone()], Vec::new());
    Ok(Json(info))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    delete,
    path = "/{project_id}/elements/{element_id}",
    params(ElementPath),
    description = "Deletes a lumped element.",
    responses(
        (status = NO_CONTENT, description = "Element deleted"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or element not found"),
    ),
)]
async fn delete_element(
    State(state): State<AppState>,
    Path(ElementPath {
        project_id,
        element_id,
    }): Path<ElementPath>,
) -> ApiResult<StatusCode> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let touched = leaving_out(&project, |entity| entity == Switchable::Element(element_id));
    project.delete_element(element_id).map_err(project_error)?;
    publish(&state, project_id, &project, Vec::new(), vec![element_id]);
    publish_touched(&state, project_id, &project, touched);
    Ok(StatusCode::NO_CONTENT)
}
