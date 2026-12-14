use crate::{app_state::AppState, events::Notification};
use axum::{
    extract::State,
    http::StatusCode,
    response::sse::{Event, KeepAlive, Sse},
};
use futures_util::{Stream, StreamExt, stream};
use odezva_core::data::project::{Project, ProjectError, ProjectId};
use serde::Deserialize;
use std::{convert::Infallible, sync::Arc};
use tokio::sync::{RwLock, broadcast::error::RecvError};
use utoipa::{IntoParams, OpenApi};
use utoipa_axum::{router::OpenApiRouter, routes};
use utoipa_scalar::{Scalar, Servable};

mod layers;
mod model;
mod parameters;
pub mod projects;

const VERSION: &str = env!("APP_VERSION");

pub type ApiError = (StatusCode, String);
pub type ApiResult<T> = Result<T, ApiError>;

/// The whole HTTP router: the API, its OpenAPI document at
/// `/api/openapi.json` and interactive docs at `/api/docs`.
pub fn router() -> axum::Router<AppState> {
    let (router, openapi) = api_router().split_for_parts();
    let openapi_json = openapi.clone();

    router
        .route(
            "/api/openapi.json",
            axum::routing::get(move || async move { axum::Json(openapi_json) }),
        )
        .merge(Scalar::with_url("/api/docs", openapi))
}

pub fn api_router() -> OpenApiRouter<AppState> {
    #[derive(OpenApi)]
    #[openapi(info(title = "Odezva API"), components(schemas(Notification)))]
    struct Api;

    let api = OpenApiRouter::with_openapi(Api::openapi())
        .routes(routes!(health))
        .routes(routes!(version))
        .routes(routes!(events))
        .nest("/saved-projects", projects::saved_router())
        .nest(
            "/projects",
            projects::router()
                .merge(parameters::router())
                .merge(layers::router())
                .merge(model::router()),
        );

    OpenApiRouter::new().nest("/api", api)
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
        | ProjectError::LayerNotFound(_)
        | ProjectError::Engine(
            EngineError::InvalidParameterId | EngineError::InvalidExpressionId,
        ) => StatusCode::NOT_FOUND,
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

    Sse::new(stream.take_until(state.stop.cancelled_owned())).keep_alive(KeepAlive::default())
}

#[cfg(test)]
mod tests {
    use super::*;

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
            "/api/projects/{project_id}/layers/{layer_id}",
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
            "Model",
        ] {
            assert!(schemas[schema].is_object(), "missing schema {schema}");
        }
    }
}
