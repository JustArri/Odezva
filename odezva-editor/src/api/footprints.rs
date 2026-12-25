use super::{ApiResult, ProjectPath, get_project, project_error};
use crate::{app_state::AppState, events::ProjectChangeKind};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use odezva_core::{
    api_error::ErrorBody,
    data::{
        footprints::{FootprintInfo, FootprintInput},
        project::{Project, ProjectId},
    },
};
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_footprints, set_footprint))
        .routes(routes!(delete_footprint))
}

#[derive(Deserialize, IntoParams)]
struct FootprintPath {
    project_id: ProjectId,
    /// The name the file gives its footprint, as `SOT-23`.
    name: String,
}

/// Publishes the footprints, and the geometry their parts draw from.
fn publish(state: &AppState, project_id: ProjectId, project: &Project) {
    state.publish(
        project_id,
        project,
        ProjectChangeKind::Footprints {
            footprints: project.footprints(),
        },
    );
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/footprints",
    params(ProjectPath),
    responses(
        (status = OK, body = Vec<FootprintInfo>, description = "The project's footprint files by name, each with the parts using it"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn list_footprints(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<Vec<FootprintInfo>>> {
    let project = get_project(&state, project_id).await?;
    Ok(Json(project.read().await.footprints()))
}

#[utoipa::path(
    post,
    path = "/{project_id}/footprints",
    params(ProjectPath),
    request_body = FootprintInput,
    description = "Reads a KiCad footprint file (`.kicad_mod`) and keeps it under the name its \
        footprint gives (`SOT-23`; a library's prefix before a colon is dropped), replacing a file \
        of that name, so every drawn board's part of that package changes. A part's \
        `footprint.package` then names it as it names a chip size, and `pads` maps its pad \
        numbers to nets. Only pads are read: `smd` pads are copper on their layer, `thru_hole` \
        pads copper on each layer they list (`*.Cu` all of them) with a plated barrel through \
        the board; unplated holes, pads without a number, drawings and 3D models are left out, \
        and `notes` says so. `F.Cu` is the part's own side and `B.Cu` the other; a part on the \
        bottom is mirrored in x. The chip sizes' names are taken.",
    responses(
        (status = CREATED, body = FootprintInfo, description = "The footprint kept"),
        (status = BAD_REQUEST, body = ErrorBody, description = "The file is no footprint, has no numbered pad with copper, or names a chip size"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn set_footprint(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(input): Json<FootprintInput>,
) -> ApiResult<(StatusCode, Json<FootprintInfo>)> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let info = project.set_footprint(input).map_err(project_error)?;
    publish(&state, project_id, &project);
    Ok((StatusCode::CREATED, Json(info)))
}

#[utoipa::path(
    delete,
    path = "/{project_id}/footprints/{name}",
    params(FootprintPath),
    description = "Removes a footprint file; refused while a part's package names it.",
    responses(
        (status = NO_CONTENT, description = "Footprint removed"),
        (status = CONFLICT, body = ErrorBody, description = "Parts use it; `users` lists them"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or it has no footprint of that name"),
    ),
)]
async fn delete_footprint(
    State(state): State<AppState>,
    Path(FootprintPath { project_id, name }): Path<FootprintPath>,
) -> ApiResult<StatusCode> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project.delete_footprint(&name).map_err(project_error)?;
    publish(&state, project_id, &project);
    Ok(StatusCode::NO_CONTENT)
}
