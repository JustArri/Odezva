use super::{ApiResult, ProjectPath, get_project, project_error};
use crate::{app_state::AppState, events::ProjectChangeKind};
use axum::{
    Json,
    extract::{Path, State},
};
use odezva_core::{
    api_error::ErrorBody,
    data::domain::{DomainInfo, DomainPatch},
};
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(domain, update_domain))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/domain",
    params(ProjectPath),
    responses(
        (status = OK, body = DomainInfo, description = "The computational domain"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn domain(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<DomainInfo>> {
    let project = get_project(&state, project_id).await?;
    Ok(Json(project.read().await.domain()))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    patch,
    path = "/{project_id}/domain",
    params(ProjectPath),
    request_body = DomainPatch,
    description = "Changes the background material, padding or boundaries. The update is atomic: \
        if a field is rejected, nothing changes. The dimension is fixed at creation.",
    responses(
        (status = OK, body = DomainInfo, description = "The updated domain"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Unknown material, or padding uses $t, $x, $y or $z"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn update_domain(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(patch): Json<DomainPatch>,
) -> ApiResult<Json<DomainInfo>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project.update_domain(patch).map_err(project_error)?;
    let domain = project.domain();
    state.publish(
        project_id,
        &project,
        ProjectChangeKind::Domain {
            domain: domain.clone(),
        },
    );
    Ok(Json(domain))
}
