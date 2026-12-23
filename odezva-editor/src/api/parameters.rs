use super::{ApiError, ApiResult, ProjectPath, get_project, project_error};
use crate::{app_state::AppState, events::ProjectChangeKind};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use odezva_core::{
    api_error::ErrorBody,
    data::project::{
        InlinedExpression, ParameterChanges, ParameterInfo, ParameterUpdate, ProjectId,
    },
    expressions::ParameterId,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_parameters, create_parameter))
        .routes(routes!(parameter, update_parameter, delete_parameter))
}

/// How to delete a parameter that fields use.
#[derive(Debug, Default, Deserialize, IntoParams)]
struct DeleteQuery {
    /// Put the parameter's value in place of every use, so the fields and
    /// parameters that use it keep their values; without it, deleting a
    /// used parameter is refused with `used_by_fields`.
    #[serde(default)]
    inline: bool,
}

#[derive(Deserialize, IntoParams)]
struct ParameterPath {
    project_id: ProjectId,
    parameter_id: ParameterId,
}

#[derive(Debug, Deserialize, ToSchema)]
struct CreateParameter {
    name: String,
    #[serde(default)]
    description: String,
    expression: String,
    /// The `inlined` list its deletion returned: the expressions that held
    /// its value get its name back, so the deletion is undone.
    #[serde(default)]
    restore: Vec<InlinedExpression>,
}

#[derive(Debug, Serialize, ToSchema)]
struct ParameterCreated {
    parameter: ParameterInfo,
    /// Every parameter the creation affected, including the new one.
    changes: ParameterChanges,
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/parameters",
    params(ProjectPath),
    responses(
        (status = OK, body = Vec<ParameterInfo>, description = "Parameters in id order"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn list_parameters(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<Vec<ParameterInfo>>> {
    let project = get_project(&state, project_id).await?;
    Ok(Json(project.read().await.parameters()))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{project_id}/parameters",
    params(ProjectPath),
    request_body = CreateParameter,
    description = "Creates a parameter. An invalid expression is accepted and reported in the parameter's value, so it can be fixed later.",
    responses(
        (status = CREATED, body = ParameterCreated, description = "Parameter created"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Invalid, reserved or duplicate name"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn create_parameter(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(request): Json<CreateParameter>,
) -> ApiResult<(StatusCode, Json<ParameterCreated>)> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let (id, mut changes) = project
        .create_parameter(request.name, request.description, request.expression)
        .map_err(project_error)?;
    if !request.restore.is_empty() {
        let restored = project
            .restore_inlined(&request.restore)
            .map_err(project_error)?;
        changes.updated.extend(restored.updated);
    }
    let parameter = project
        .parameter_info(id)
        .expect("created parameter exists");

    state.publish(
        project_id,
        &project,
        ProjectChangeKind::Parameters {
            changes: changes.clone(),
        },
    );
    Ok((
        StatusCode::CREATED,
        Json(ParameterCreated { parameter, changes }),
    ))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/parameters/{parameter_id}",
    params(ParameterPath),
    responses(
        (status = OK, body = ParameterInfo, description = "The parameter"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or parameter not found"),
    ),
)]
async fn parameter(
    State(state): State<AppState>,
    Path(ParameterPath {
        project_id,
        parameter_id,
    }): Path<ParameterPath>,
) -> ApiResult<Json<ParameterInfo>> {
    let project = get_project(&state, project_id).await?;
    let info = project.read().await.parameter_info(parameter_id);
    info.map(Json)
        .ok_or_else(|| ApiError::not_found(format!("parameter {parameter_id} not found")))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    patch,
    path = "/{project_id}/parameters/{parameter_id}",
    params(ParameterPath),
    request_body = ParameterUpdate,
    description = "Changes the given fields. The update is atomic: if a field is rejected, nothing changes. \
        Renaming also rewrites references to the parameter in other expressions.",
    responses(
        (status = OK, body = ParameterChanges, description = "Every parameter the update affected"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Invalid, reserved or duplicate name"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or parameter not found"),
    ),
)]
async fn update_parameter(
    State(state): State<AppState>,
    Path(ParameterPath {
        project_id,
        parameter_id,
    }): Path<ParameterPath>,
    Json(update): Json<ParameterUpdate>,
) -> ApiResult<Json<ParameterChanges>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let renamed = update.name.is_some();
    let changes = project
        .update_parameter(parameter_id, update)
        .map_err(project_error)?;
    // Sweeps and optimizations name their parameters, and follow a rename.
    if renamed
        && let Some(name) = changes
            .updated
            .iter()
            .find(|info| info.id == parameter_id)
            .map(|info| info.name.clone())
    {
        let updated: Vec<_> = project
            .sweeps()
            .into_iter()
            .filter(|info| {
                info.sweep
                    .parameters
                    .iter()
                    .any(|swept| swept.parameter == name)
            })
            .collect();
        if !updated.is_empty() {
            state.publish(
                project_id,
                &project,
                ProjectChangeKind::Sweeps {
                    updated,
                    deleted: Vec::new(),
                },
            );
        }
        let updated: Vec<_> = project
            .optimizations()
            .into_iter()
            .filter(|info| {
                info.optimization
                    .parameters
                    .iter()
                    .any(|varied| varied.parameter == name)
            })
            .collect();
        if !updated.is_empty() {
            state.publish(
                project_id,
                &project,
                ProjectChangeKind::Optimizations {
                    updated,
                    deleted: Vec::new(),
                },
            );
        }
    }

    if !changes.updated.is_empty() {
        state.publish(
            project_id,
            &project,
            ProjectChangeKind::Parameters {
                changes: changes.clone(),
            },
        );
    }
    Ok(Json(changes))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    delete,
    path = "/{project_id}/parameters/{parameter_id}",
    params(ParameterPath, DeleteQuery),
    description = "Deletes the parameter. One that fields or other parameters use is deleted only with `inline`, which puts its value in their place; one a sweep or optimization uses is not deleted.",
    responses(
        (status = OK, body = ParameterChanges, description = "The deleted parameter and the parameters that depended on it"),
        (status = CONFLICT, body = ErrorBody, description = "`used_by_fields`: fields or parameters use it, listed in the message; `in_use`: a sweep or optimization uses it"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or parameter not found"),
    ),
)]
async fn delete_parameter(
    State(state): State<AppState>,
    Path(ParameterPath {
        project_id,
        parameter_id,
    }): Path<ParameterPath>,
    Query(DeleteQuery { inline }): Query<DeleteQuery>,
) -> ApiResult<Json<ParameterChanges>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let changes = project
        .delete_parameter(parameter_id, inline)
        .map_err(project_error)?;

    state.publish(
        project_id,
        &project,
        ProjectChangeKind::Parameters {
            changes: changes.clone(),
        },
    );
    Ok(Json(changes))
}
