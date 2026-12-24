use super::{ApiResult, ProjectPath, get_project, project_error};
use crate::app_state::AppState;
use axum::{
    Json,
    extract::{Path, State},
};
use odezva_core::{
    api_error::ErrorBody,
    data::part_model::{BlockRead, BlockReadInput},
};
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(read_block))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{project_id}/touchstone-blocks/read",
    params(ProjectPath),
    request_body = BlockReadInput,
    description = "Reads a Touchstone file as a block for an element, fits it with its \
        passivity enforced, and changes nothing in the project: version 1 or 2.0, 1 to 8 \
        ports, S, Y or Z, a full mixed-mode file turned into its single-ended ports, S of \
        ports with different `[Reference]` impedances renormalized to the first's. \
        `circuit` is ready for an element's `circuit`, its ports named by the file's \
        `! Port k: name` comments, which a job's Touchstone export writes. `terminals` keeps \
        some of the file's ports, from 1, in the block's order, the others left matched. \
        `notes` say what the reading changed and what may mislead: a renormalization, \
        ports left out, a higher mode kept as a lumped port, a run that ended before its \
        energy decayed, a fit over its error limit. A 1D or 2D project takes one-port \
        blocks only.",
    responses(
        (status = OK, body = BlockRead, description = "The block and its fit"),
        (status = BAD_REQUEST, body = ErrorBody, description = "A file that doesn't read, terminals the file lacks, no passive fit, or more than one port in a 1D or 2D project"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn read_block(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(input): Json<BlockReadInput>,
) -> ApiResult<Json<BlockRead>> {
    let project = get_project(&state, project_id).await?;
    let read = project
        .read()
        .await
        .read_block(&input)
        .map_err(project_error)?;
    Ok(Json(read))
}
