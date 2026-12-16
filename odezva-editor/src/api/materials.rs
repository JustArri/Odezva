use super::{ApiError, ApiResult, ProjectPath, get_project, project_error};
use crate::{app_state::AppState, events::ProjectChangeKind};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use odezva_core::{
    api_error::ErrorBody,
    data::{
        material::{MaterialId, MaterialInfo, MaterialInput, MaterialPatch},
        material_response::{MaterialResponse, ResponseQuery, material_response},
        project::{Project, ProjectId},
    },
};
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_materials, create_material))
        .routes(routes!(material, update_material, delete_material))
        .routes(routes!(response))
}

#[derive(Deserialize, IntoParams)]
struct MaterialPath {
    project_id: ProjectId,
    material_id: MaterialId,
}

fn publish(
    state: &AppState,
    project_id: ProjectId,
    project: &Project,
    updated: Vec<MaterialInfo>,
    deleted: Vec<MaterialId>,
) {
    state.publish(
        project_id,
        project,
        ProjectChangeKind::Materials { updated, deleted },
    );
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/materials",
    params(ProjectPath),
    responses(
        (status = OK, body = Vec<MaterialInfo>, description = "Materials in id order"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn list_materials(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<Vec<MaterialInfo>>> {
    let project = get_project(&state, project_id).await?;
    Ok(Json(project.read().await.materials()))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{project_id}/materials",
    params(ProjectPath),
    request_body = MaterialInput,
    description = "Creates a material. Bulk properties (`epsilon_r`, `mu_r`, `sigma`, `sigma_m`) \
        may use `$t $x $y $z`; dispersion terms must be constant.",
    responses(
        (status = CREATED, body = MaterialInfo, description = "Material created"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty or duplicate name, or a field uses a variable it may not use"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn create_material(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(input): Json<MaterialInput>,
) -> ApiResult<(StatusCode, Json<MaterialInfo>)> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let id = project.create_material(input).map_err(project_error)?;
    let info = project.material(id).expect("created material exists");
    publish(&state, project_id, &project, vec![info.clone()], Vec::new());
    Ok((StatusCode::CREATED, Json(info)))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/materials/{material_id}/response",
    operation_id = "material_response",
    params(MaterialPath, ResponseQuery),
    description = "The material's relative permittivity and permeability over frequency, as \
        solvers run them (e^{jωt}, ε = ε′ − jε″, conductivities included), from the project's \
        current definition. A loss tangent adds the model its Debye fit stands for and the \
        values it was given. Frequencies are in Hz.",
    responses(
        (status = OK, body = MaterialResponse, description = "The response"),
        (status = BAD_REQUEST, body = ErrorBody, description = "The range or the number of points is invalid"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or material not found"),
        (status = UNPROCESSABLE_ENTITY, body = ErrorBody, description = "The material is PEC"),
    ),
)]
async fn response(
    State(state): State<AppState>,
    Path(MaterialPath {
        project_id,
        material_id,
    }): Path<MaterialPath>,
    Query(query): Query<ResponseQuery>,
) -> ApiResult<Json<MaterialResponse>> {
    let project = get_project(&state, project_id).await?;
    let project = project.read().await;
    material_response(&project, material_id, &query)
        .map(Json)
        .map_err(|error| ApiError::new(error.code(), error.to_string()))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/materials/{material_id}",
    params(MaterialPath),
    responses(
        (status = OK, body = MaterialInfo, description = "The material"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or material not found"),
    ),
)]
async fn material(
    State(state): State<AppState>,
    Path(MaterialPath {
        project_id,
        material_id,
    }): Path<MaterialPath>,
) -> ApiResult<Json<MaterialInfo>> {
    let project = get_project(&state, project_id).await?;
    let info = project.read().await.material(material_id);
    info.map(Json)
        .ok_or_else(|| ApiError::not_found(format!("material {material_id} not found")))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    patch,
    path = "/{project_id}/materials/{material_id}",
    params(MaterialPath),
    request_body = MaterialPatch,
    description = "Changes the given fields. The update is atomic: if a field is rejected, nothing \
        changes. A new `kind` with the same fields updates them in place. Built-in materials \
        accept only `name` and `color`.",
    responses(
        (status = OK, body = MaterialInfo, description = "The updated material"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty or duplicate name, or a field uses a variable it may not use"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or material not found"),
        (status = CONFLICT, body = ErrorBody, description = "The material is built in and its kind cannot change"),
    ),
)]
async fn update_material(
    State(state): State<AppState>,
    Path(MaterialPath {
        project_id,
        material_id,
    }): Path<MaterialPath>,
    Json(patch): Json<MaterialPatch>,
) -> ApiResult<Json<MaterialInfo>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project
        .update_material(material_id, patch)
        .map_err(project_error)?;
    let info = project
        .material(material_id)
        .expect("updated material exists");
    publish(&state, project_id, &project, vec![info.clone()], Vec::new());
    Ok(Json(info))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    delete,
    path = "/{project_id}/materials/{material_id}",
    params(MaterialPath),
    responses(
        (status = NO_CONTENT, description = "Material deleted"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or material not found"),
        (status = CONFLICT, body = ErrorBody, description = "The material is built in or in use; the message lists its users"),
    ),
)]
async fn delete_material(
    State(state): State<AppState>,
    Path(MaterialPath {
        project_id,
        material_id,
    }): Path<MaterialPath>,
) -> ApiResult<StatusCode> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project
        .delete_material(material_id)
        .map_err(project_error)?;
    publish(&state, project_id, &project, Vec::new(), vec![material_id]);
    Ok(StatusCode::NO_CONTENT)
}
