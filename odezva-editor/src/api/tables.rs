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
        project::{Project, ProjectId},
        table::{TableInfo, TableInput, TablePatch},
    },
    expressions::TableId,
};
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_tables, create_table))
        .routes(routes!(table, update_table, delete_table))
}

#[derive(Deserialize, IntoParams)]
struct TablePath {
    project_id: ProjectId,
    table_id: TableId,
}

fn publish(
    state: &AppState,
    project_id: ProjectId,
    project: &Project,
    updated: Vec<TableInfo>,
    deleted: Vec<TableId>,
) {
    state.publish(
        project_id,
        project,
        ProjectChangeKind::Tables { updated, deleted },
    );
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/tables",
    params(ProjectPath),
    responses(
        (status = OK, body = Vec<TableInfo>, description = "Tables in id order"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn list_tables(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<Vec<TableInfo>>> {
    let project = get_project(&state, project_id).await?;
    Ok(Json(project.read().await.tables()))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{project_id}/tables",
    params(ProjectPath),
    request_body = TableInput,
    description = "Creates a table: named `columns` (identifiers, 1 to 16) and 2 to 10000 \
        `rows` of one expression per column. A cell may name parameters, never a variable, so \
        the table is constant. Expressions read two columns at a time: `interp(x, t.key, \
        t.value)` joins the rows by straight lines, `spline(x, t.key, t.value)` by a \
        Catmull-Rom cubic through every row. The key column must be strictly rising or \
        falling; outside its range the expression has the error `outside_table`. The name is \
        shared with parameters and masks. A plain number may be sent as a cell.",
    responses(
        (status = CREATED, body = TableInfo, description = "Table created"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty, invalid or taken name, or columns or rows the table cannot have"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn create_table(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(input): Json<TableInput>,
) -> ApiResult<(StatusCode, Json<TableInfo>)> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let id = project.create_table(input).map_err(project_error)?;
    let info = project.table(id).expect("created table exists");
    publish(&state, project_id, &project, vec![info.clone()], Vec::new());
    Ok((StatusCode::CREATED, Json(info)))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/tables/{table_id}",
    params(TablePath),
    responses(
        (status = OK, body = TableInfo, description = "The table"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or table not found"),
    ),
)]
async fn table(
    State(state): State<AppState>,
    Path(TablePath {
        project_id,
        table_id,
    }): Path<TablePath>,
) -> ApiResult<Json<TableInfo>> {
    let project = get_project(&state, project_id).await?;
    let info = project.read().await.table(table_id);
    info.map(Json)
        .ok_or_else(|| ApiError::not_found(format!("table {table_id} not found")))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    patch,
    path = "/{project_id}/tables/{table_id}",
    params(TablePath),
    request_body = TablePatch,
    description = "Changes the given fields, atomically. `columns` with as many names as \
        before and no `rows` renames columns in place, in the expressions that read them \
        too; another count needs `rows`. New `rows` replace every cell. A rename of the \
        table follows into the expressions that read it.",
    responses(
        (status = OK, body = TableInfo, description = "The updated table"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty, invalid or taken name, or columns or rows the table cannot have"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or table not found"),
    ),
)]
async fn update_table(
    State(state): State<AppState>,
    Path(TablePath {
        project_id,
        table_id,
    }): Path<TablePath>,
    Json(patch): Json<TablePatch>,
) -> ApiResult<Json<TableInfo>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project
        .update_table(table_id, patch)
        .map_err(project_error)?;
    let info = project.table(table_id).expect("updated table exists");
    publish(&state, project_id, &project, vec![info.clone()], Vec::new());
    Ok(Json(info))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    delete,
    path = "/{project_id}/tables/{table_id}",
    params(TablePath),
    responses(
        (status = NO_CONTENT, description = "Table deleted"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or table not found"),
        (status = CONFLICT, body = ErrorBody, description = "Expressions read it: `used_by_fields`, with `users`"),
    ),
)]
async fn delete_table(
    State(state): State<AppState>,
    Path(TablePath {
        project_id,
        table_id,
    }): Path<TablePath>,
) -> ApiResult<StatusCode> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project.delete_table(table_id).map_err(project_error)?;
    publish(&state, project_id, &project, Vec::new(), vec![table_id]);
    Ok(StatusCode::NO_CONTENT)
}
