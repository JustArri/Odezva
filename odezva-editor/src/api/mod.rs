use crate::{app_state::AppState, events::Notification};
use axum::{
    Json,
    extract::State,
    http::{StatusCode, header},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
};
use futures_util::{Stream, StreamExt, stream};
use odezva_core::{
    api_error::{ErrorBody, ErrorCode},
    data::project::{Project, ProjectError, ProjectId},
};
use serde::Deserialize;
use std::{convert::Infallible, sync::Arc};
use tokio::sync::{RwLock, broadcast::error::RecvError};
use utoipa::{IntoParams, OpenApi};
use utoipa_axum::{router::OpenApiRouter, routes};
use utoipa_scalar::{Scalar, Servable};

mod domain;
mod elements;
mod excitations;
mod footprints;
mod geometry;
mod masks;
mod materials;
mod model;
mod optimizations;
mod outputs;
mod parameters;
mod part_models;
pub mod projects;
mod setups;
mod signals;
mod sweeps;
mod tables;
mod touchstone_blocks;

const VERSION: &str = env!("APP_VERSION");

/// An error answer: its JSON body, with the status its code stands for.
#[derive(Debug)]
pub struct ApiError(pub ErrorBody);

impl ApiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self(ErrorBody::new(code, message))
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::NotFound, message)
    }

    pub fn internal(error: impl std::fmt::Display) -> Self {
        Self::new(ErrorCode::Internal, error.to_string())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = StatusCode::from_u16(self.0.code.status()).expect("a valid status");
        (status, Json(self.0)).into_response()
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

/// Rewrites error answers that are not JSON, such as a body that does not
/// parse or an unknown route, into an [`ErrorBody`] with its code's status.
async fn json_errors(response: Response) -> Response {
    let status = response.status();
    let json = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.contains("json"));
    if !(status.is_client_error() || status.is_server_error()) || json {
        return response;
    }
    let text = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .map(|bytes| String::from_utf8_lossy(&bytes).trim().to_owned())
        .unwrap_or_default();
    let message = match text.is_empty() {
        true => status.canonical_reason().unwrap_or("error").to_lowercase(),
        false => text,
    };
    ApiError::new(ErrorCode::of_status(status.as_u16()), message).into_response()
}

/// The API, its OpenAPI document at `/api/openapi.json` and interactive docs
/// at `/api/docs`.
pub fn router() -> axum::Router<AppState> {
    let (router, openapi) = api_router().split_for_parts();
    let openapi_json = openapi.clone();

    router
        .route(
            "/api/openapi.json",
            axum::routing::get(move || async move { axum::Json(openapi_json) }),
        )
        .merge(Scalar::with_url("/api/docs", openapi))
        .layer(axum::middleware::map_response(json_errors))
}

pub fn api_router() -> OpenApiRouter<AppState> {
    #[derive(OpenApi)]
    #[openapi(
        info(title = "Odezva editor API"),
        components(schemas(Notification, odezva_core::data::domain::Boundary))
    )]
    struct Api;

    let service = OpenApiRouter::new()
        .routes(routes!(health))
        .routes(routes!(version))
        .routes(routes!(license))
        .routes(routes!(events))
        .routes(routes!(project_schema));
    let api = tagged(service, "service")
        .nest(
            "/saved-projects",
            tagged(projects::saved_router(), "projects"),
        )
        .nest(
            "/project-folders",
            tagged(projects::folders_router(), "projects"),
        )
        .nest(
            "/projects",
            tagged(projects::router(), "projects")
                .merge(tagged(parameters::router(), "parameters"))
                .merge(tagged(materials::router(), "materials"))
                .merge(tagged(domain::router(), "domain"))
                .merge(tagged(geometry::router(), "geometry"))
                .merge(tagged(elements::router(), "elements"))
                .merge(tagged(signals::router(), "signals"))
                .merge(tagged(excitations::router(), "excitations"))
                .merge(tagged(outputs::router(), "outputs"))
                .merge(tagged(setups::router(), "setups"))
                .merge(tagged(masks::router(), "masks"))
                .merge(tagged(tables::router(), "tables"))
                .merge(tagged(sweeps::router(), "sweeps"))
                .merge(tagged(optimizations::router(), "optimizations"))
                .merge(tagged(part_models::router(), "part_models"))
                .merge(tagged(footprints::router(), "footprints"))
                .merge(tagged(touchstone_blocks::router(), "elements"))
                .merge(tagged(model::router(), "model")),
        );

    let mut router = OpenApiRouter::with_openapi(Api::openapi()).nest("/api", api);
    router.get_openapi_mut().info.version = VERSION.to_owned();
    router
}

fn tagged(mut router: OpenApiRouter<AppState>, tag: &str) -> OpenApiRouter<AppState> {
    odezva_core::api_tags::tag(router.get_openapi_mut(), tag);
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
        .ok_or_else(|| ApiError::not_found(format!("project {id} is not open")))
}

pub fn project_error(error: ProjectError) -> ApiError {
    use odezva_core::expressions::engine::EngineError;

    let code = match &error {
        ProjectError::ParameterNotFound(_)
        | ProjectError::MaterialNotFound(_)
        | ProjectError::NodeNotFound(_)
        | ProjectError::SignalNotFound(_)
        | ProjectError::ExcitationNotFound(_)
        | ProjectError::ElementNotFound(_)
        | ProjectError::OutputNotFound(_)
        | ProjectError::SetupNotFound(_)
        | ProjectError::SweepNotFound(_)
        | ProjectError::MaskNotFound(_)
        | ProjectError::TableNotFound(_)
        | ProjectError::OptimizationNotFound(_)
        | ProjectError::PartModelNotFound(_)
        | ProjectError::FootprintNotFound(_)
        | ProjectError::Engine(
            EngineError::InvalidParameterId
            | EngineError::InvalidExpressionId
            | EngineError::InvalidTableId,
        ) => ErrorCode::NotFound,
        ProjectError::InUse { .. } => ErrorCode::InUse,
        ProjectError::ParameterUsed { .. } | ProjectError::TableUsed { .. } => {
            ErrorCode::UsedByFields
        }
        ProjectError::Builtin { .. } => ErrorCode::Builtin,
        _ => ErrorCode::InvalidRequest,
    };
    let users = match &error {
        ProjectError::InUse { users, .. }
        | ProjectError::ParameterUsed { users, .. }
        | ProjectError::TableUsed { users, .. } => Some(users.clone()),
        _ => None,
    };
    let mut answer = ApiError::new(code, error.to_string());
    answer.0.users = users;
    answer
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

#[utoipa::path(
    get,
    path = "/license",
    description = "The license this copy of the service is made under: its terms, the \
        licensor's required notice, and the version and commit the copy was built from.",
    responses((status = OK, body = odezva_license::LicenseInfo, description = "The license")),
)]
async fn license() -> axum::Json<odezva_license::LicenseInfo> {
    axum::Json(odezva_license::LicenseInfo::new(VERSION))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/project-schema",
    description = "The JSON Schema (draft 2020-12) of a project file, as saved and as sent to the \
        job service in a job spec. Other tools can check the projects they write against it; \
        loading also checks that ids refer to something and names are unique.",
    responses((status = OK, body = Object, description = "The schema")),
)]
async fn project_schema() -> Json<serde_json::Value> {
    static SCHEMA: std::sync::LazyLock<serde_json::Value> =
        std::sync::LazyLock::new(odezva_core::project_files::schema);
    Json(SCHEMA.clone())
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/events",
    extensions(("x-mcp" = json!({ "skip": "a stream of events, which a tool call cannot return" }))),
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
    use axum::body::Body;
    use tower::ServiceExt;

    async fn answer(request: axum::http::Request<Body>) -> (StatusCode, serde_json::Value) {
        let app = router().with_state(AppState::new(Default::default()));
        let response = app.oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, serde_json::from_slice(&bytes).unwrap())
    }

    #[tokio::test]
    async fn every_error_is_json_with_a_code() {
        let get = |uri: &str| axum::http::Request::get(uri).body(Body::empty()).unwrap();
        let id = ProjectId::random();
        let (status, body) = answer(get(&format!("/api/projects/{id}"))).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["code"], "not_found");
        assert_eq!(body["message"], format!("project {id} is not open"));

        // Rejected before a handler runs: an unknown route, a body that
        // does not parse, a path that is not an id.
        let (status, body) = answer(get("/api/nothing")).await;
        assert_eq!(
            (status, &body["code"]),
            (StatusCode::NOT_FOUND, &"not_found".into())
        );
        let request = axum::http::Request::post("/api/projects")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{ \"name\": 1 }"))
            .unwrap();
        let (status, body) = answer(request).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["code"], "invalid_request");
        assert!(body["message"].as_str().unwrap().contains("name"), "{body}");
        let (status, body) = answer(get("/api/projects/not-an-id")).await;
        assert_eq!(
            (status, &body["code"]),
            (StatusCode::BAD_REQUEST, &"invalid_request".into())
        );
    }

    #[tokio::test]
    async fn a_project_opens_with_its_model_built() {
        let router = router().with_state(AppState::new(Default::default()));
        let request = axum::http::Request::post("/api/projects")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                r#"{ "name": "built", "frequencies_of_interest": { "start": "1", "end": "2" } }"#,
            ))
            .unwrap();
        let response = router.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let summary: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            (&summary["dirty"], &summary["model_revision"]),
            (&false.into(), &1.into())
        );

        let id = summary["id"].as_str().unwrap();
        let request = axum::http::Request::get(format!("/api/projects/{id}/model"))
            .body(Body::empty())
            .unwrap();
        let response = router.oneshot(request).await.unwrap();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let state: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(state["dirty"], false);
        assert_eq!(state["model"]["revision"], 1);
    }

    #[tokio::test]
    async fn sweeps_and_optimizations_are_edited_and_follow_a_renamed_parameter() {
        let router = router().with_state(AppState::new(Default::default()));
        let call = |method: &str, uri: String, body: serde_json::Value| {
            let router = router.clone();
            let request = axum::http::Request::builder()
                .method(method)
                .uri(uri)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap();
            async move {
                let response = router.oneshot(request).await.unwrap();
                let status = response.status();
                let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                    .await
                    .unwrap();
                let body = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
                (status, body)
            }
        };
        let (_, project) = call(
            "POST",
            "/api/projects".into(),
            serde_json::json!({ "name": "swept", "frequencies_of_interest": { "start": "1", "end": "2" } }),
        )
        .await;
        let base = format!("/api/projects/{}", project["id"].as_str().unwrap());
        let (_, parameter) = call(
            "POST",
            format!("{base}/parameters"),
            serde_json::json!({ "name": "w", "expression": "1" }),
        )
        .await;
        call(
            "POST",
            format!("{base}/setups"),
            serde_json::json!({ "name": "run", "setup": { "solver": "fdtd_1d" } }),
        )
        .await;
        let sweep = serde_json::json!({
            "name": "widths", "setup": 0,
            "parameters": [{ "parameter": "w", "values": { "from": 1, "to": 3, "step": 0.5 } }],
        });
        let (status, created) = call("POST", format!("{base}/sweeps"), sweep).await;
        assert_eq!(status, StatusCode::CREATED, "{created}");
        assert_eq!(created["points"], 5);
        assert!(created.get("combine").is_none(), "all is the default");

        let optimization = serde_json::json!({
            "name": "match", "setup": 0,
            "parameters": [{ "parameter": "w", "min": 0.5, "max": 4 }],
            "goals": [{ "measure": { "type": "told", "name": "loss" }, "operator": "minimize" }],
        });
        let (status, created) = call("POST", format!("{base}/optimizations"), optimization).await;
        assert_eq!(status, StatusCode::CREATED, "{created}");
        assert_eq!(created["budget"], 100);
        let bad = serde_json::json!({ "parameters": [{ "parameter": "w", "min": 2, "max": 1 }] });
        let (status, body) = call("PATCH", format!("{base}/optimizations/0"), bad).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

        let id = parameter["parameter"]["id"].clone();
        call(
            "PATCH",
            format!("{base}/parameters/{id}"),
            serde_json::json!({ "name": "width" }),
        )
        .await;
        let (_, sweeps) = call("GET", format!("{base}/sweeps"), serde_json::Value::Null).await;
        assert_eq!(sweeps[0]["parameters"][0]["parameter"], "width");
        let (_, optimizations) = call(
            "GET",
            format!("{base}/optimizations"),
            serde_json::Value::Null,
        )
        .await;
        assert_eq!(optimizations[0]["parameters"][0]["parameter"], "width");
        let (status, body) = call(
            "GET",
            format!("{base}/optimizations/0/study-spec"),
            serde_json::Value::Null,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        call(
            "DELETE",
            format!("{base}/optimizations/0"),
            serde_json::Value::Null,
        )
        .await;
        let (status, body) = call(
            "DELETE",
            format!("{base}/parameters/{id}"),
            serde_json::Value::Null,
        )
        .await;
        assert_eq!(
            (status, &body["code"]),
            (StatusCode::CONFLICT, &"in_use".into())
        );

        let (status, body) = call(
            "PATCH",
            format!("{base}/sweeps/0"),
            serde_json::json!({ "parameters": [{ "parameter": "h", "values": { "list": ["1"] } }] }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        // An empty domain cannot run, so neither can its sweep.
        let (status, body) = call(
            "GET",
            format!("{base}/sweeps/0/sweep-spec"),
            serde_json::Value::Null,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        let (status, _) = call(
            "DELETE",
            format!("{base}/sweeps/0"),
            serde_json::Value::Null,
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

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
            "/api/projects/{project_id}/geometry/{node_id}",
            "/api/projects/{project_id}/geometry/tree",
            "/api/projects/{project_id}/geometry/copies",
            "/api/projects/{project_id}/geometry/cells",
            "/api/projects/{project_id}/geometry/edits",
            "/api/projects/{project_id}/geometry/at",
            "/api/projects/{project_id}/elements/{element_id}",
            "/api/projects/{project_id}/domain",
            "/api/projects/{project_id}/signals/{signal_id}",
            "/api/projects/{project_id}/excitations/{excitation_id}",
            "/api/projects/{project_id}/outputs/{output_id}",
            "/api/projects/{project_id}/setups/{setup_id}",
            "/api/projects/{project_id}/setups/{setup_id}/job-spec",
            "/api/projects/{project_id}/masks/{mask_id}",
            "/api/projects/{project_id}/sweeps/{sweep_id}",
            "/api/projects/{project_id}/sweeps/{sweep_id}/sweep-spec",
            "/api/projects/{project_id}/optimizations/{optimization_id}",
            "/api/projects/{project_id}/optimizations/{optimization_id}/study-spec",
            "/api/projects/{project_id}/model/update",
            "/api/saved-projects/{project_id}/open",
            "/api/saved-projects/{project_id}/name",
        ] {
            assert!(paths.contains_key(path), "missing {path}");
        }

        let schemas = &openapi["components"]["schemas"];
        for schema in [
            "Notification",
            "ProjectChangeKind",
            "ExpressionValue",
            "MaterialInfo",
            "NodeInfo",
            "NodeTree",
            "ElementInfo",
            "DomainInfo",
            "SignalInfo",
            "ExcitationInfo",
            "OutputInfo",
            "SetupInfo",
            "Model",
            "JobSpec",
            "ErrorBody",
        ] {
            assert!(schemas[schema].is_object(), "missing schema {schema}");
        }
    }
}
