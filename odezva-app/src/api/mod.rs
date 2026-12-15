use crate::{app_state::AppState, events::Notification};
use axum::{
    extract::State,
    http::StatusCode,
    response::sse::{Event, KeepAlive, Sse},
};
use futures_util::{Stream, StreamExt, stream};
use odezva_core::data::{
    capability::SolverInfo,
    project::{Project, ProjectError, ProjectId},
};
use serde::Deserialize;
use std::{convert::Infallible, sync::Arc};
use tokio::sync::{RwLock, broadcast::error::RecvError};
use utoipa::{IntoParams, OpenApi};
use utoipa_axum::{router::OpenApiRouter, routes};
use utoipa_scalar::{Scalar, Servable};

mod domain;
mod excitations;
mod jobs;
mod materials;
mod model;
mod objects;
mod outputs;
mod parameters;
pub mod projects;
mod setups;
mod signals;

const VERSION: &str = env!("APP_VERSION");

pub type ApiError = (StatusCode, String);
pub type ApiResult<T> = Result<T, ApiError>;

/// The whole HTTP router: the API, its OpenAPI document at
/// `/api/openapi.json`, interactive docs at `/api/docs`, and the front end
/// for every other path.
pub fn router() -> axum::Router<AppState> {
    let (router, openapi) = api_router().split_for_parts();
    let openapi_json = openapi.clone();

    router
        .route(
            "/api/openapi.json",
            axum::routing::get(move || async move { axum::Json(openapi_json) }),
        )
        .merge(Scalar::with_url("/api/docs", openapi))
        .fallback(crate::frontend::serve)
}

pub fn api_router() -> OpenApiRouter<AppState> {
    #[derive(OpenApi)]
    #[openapi(info(title = "Odezva API"), components(schemas(Notification)))]
    struct Api;

    let api = OpenApiRouter::new()
        .routes(routes!(health))
        .routes(routes!(version))
        .routes(routes!(solvers))
        .routes(routes!(events))
        .nest("/saved-projects", projects::saved_router())
        .nest(
            "/projects",
            projects::router()
                .merge(parameters::router())
                .merge(materials::router())
                .merge(domain::router())
                .merge(objects::router())
                .merge(signals::router())
                .merge(excitations::router())
                .merge(outputs::router())
                .merge(setups::router())
                .merge(model::router())
                .merge(jobs::project_router()),
        )
        .nest("/jobs", jobs::router());

    let mut router = OpenApiRouter::with_openapi(Api::openapi()).nest("/api", api);
    router.get_openapi_mut().info.version = VERSION.to_owned();
    router
}

#[derive(Deserialize, IntoParams)]
pub struct ProjectPath {
    pub project_id: ProjectId,
}

pub async fn get_project(state: &AppState, id: ProjectId) -> ApiResult<Arc<RwLock<Project>>> {
    state
        .projects
        .get(id)
        .await
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("project {id} is not open")))
}

pub fn project_error(error: ProjectError) -> ApiError {
    use odezva_core::expressions::engine::EngineError;

    let status = match &error {
        ProjectError::ParameterNotFound(_)
        | ProjectError::MaterialNotFound(_)
        | ProjectError::ObjectNotFound(_)
        | ProjectError::SignalNotFound(_)
        | ProjectError::ExcitationNotFound(_)
        | ProjectError::OutputNotFound(_)
        | ProjectError::SetupNotFound(_)
        | ProjectError::Engine(
            EngineError::InvalidParameterId | EngineError::InvalidExpressionId,
        ) => StatusCode::NOT_FOUND,
        ProjectError::InUse { .. } | ProjectError::Builtin { .. } => StatusCode::CONFLICT,
        _ => StatusCode::BAD_REQUEST,
    };
    (status, error.to_string())
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/health",
    responses((status = OK, body = String, description = "Server is up")),
)]
async fn health() -> &'static str {
    "ok"
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/solvers",
    description = "Every solver kind with what it supports. The model reports what a setup's \
        solver does not support as `unsupported` issues in `setup_issues`.",
    responses((status = OK, body = Vec<SolverInfo>, description = "Solver kinds")),
)]
async fn solvers() -> axum::Json<Vec<SolverInfo>> {
    axum::Json(SolverInfo::all())
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/version",
    responses((status = OK, body = String, content_type = "application/json", description = "Application version")),
)]
async fn version() -> axum::Json<&'static str> {
    axum::Json(VERSION)
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/events",
    description = "Server-sent events. Each event's data is a JSON [Notification](#/components/schemas/Notification). \
        Events are not replayed; a client that falls behind is disconnected and should refetch what it shows.",
    responses(
        (status = OK, body = String, content_type = "text/event-stream", description = "Stream of JSON Notification events"),
    )
)]
async fn events(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let receiver = state.notifications.subscribe();

    let stream = stream::unfold(receiver, |mut receiver| async move {
        loop {
            match receiver.recv().await {
                Ok(notification) => match serde_json::to_string(notification.as_ref()) {
                    Ok(json) => return Some((Ok(Event::default().data(json)), receiver)),
                    Err(error) => {
                        tracing::error!(?error, "failed to serialize notification");
                    }
                },
                Err(RecvError::Lagged(count)) => {
                    tracing::warn!(count, "event stream receiver lagged; disconnecting");
                    return None;
                }
                Err(RecvError::Closed) => return None,
            }
        }
    });

    // A first comment makes proxies that hold headers until the body starts
    // (Vite's dev proxy does) open the stream at once, not at the first
    // keep-alive.
    let opened = stream::once(async { Ok(Event::default().comment("connected")) });

    Sse::new(
        opened
            .chain(stream)
            .take_until(state.stop.cancelled_owned()),
    )
    .keep_alive(KeepAlive::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openapi_names_units_as_they_are_serialized() {
        let openapi = serde_json::to_value(api_router().into_openapi()).unwrap();
        let schemas = &openapi["components"]["schemas"];
        assert_eq!(
            schemas["LengthUnit"]["enum"],
            serde_json::json!(["m", "cm", "mm", "um", "nm"])
        );
        assert_eq!(
            schemas["TimeUnit"]["enum"],
            serde_json::json!(["s", "ms", "us", "ns", "ps", "fs"])
        );
    }

    #[test]
    fn openapi_describes_every_route_and_the_notification_schema() {
        let openapi = serde_json::to_value(api_router().into_openapi()).unwrap();
        let paths = openapi["paths"].as_object().unwrap();

        for path in [
            "/api/health",
            "/api/events",
            "/api/projects",
            "/api/projects/{project_id}",
            "/api/projects/{project_id}/parameters/{parameter_id}",
            "/api/projects/{project_id}/materials/{material_id}",
            "/api/projects/{project_id}/objects/{object_id}",
            "/api/projects/{project_id}/domain",
            "/api/projects/{project_id}/signals/{signal_id}",
            "/api/projects/{project_id}/excitations/{excitation_id}",
            "/api/projects/{project_id}/outputs/{output_id}",
            "/api/projects/{project_id}/setups/{setup_id}",
            "/api/solvers",
            "/api/projects/{project_id}/setups/{setup_id}/run",
            "/api/projects/{project_id}/jobs",
            "/api/jobs",
            "/api/jobs/{job_id}",
            "/api/jobs/{job_id}/cancel",
            "/api/jobs/{job_id}/rerun",
            "/api/jobs/{job_id}/results",
            "/api/jobs/{job_id}/results/{output_id}/{dataset}",
            "/api/projects/{project_id}/model/update",
            "/api/saved-projects/{project_id}/open",
        ] {
            assert!(paths.contains_key(path), "missing {path}");
        }

        let schemas = &openapi["components"]["schemas"];
        for schema in [
            "Notification",
            "ProjectChangeKind",
            "ExpressionValue",
            "MaterialInfo",
            "ObjectInfo",
            "DomainInfo",
            "SignalInfo",
            "ExcitationInfo",
            "OutputInfo",
            "SetupInfo",
            "SolverInfo",
            "Model",
            "JobView",
            "RunRejected",
        ] {
            assert!(schemas[schema].is_object(), "missing schema {schema}");
        }
    }
}
