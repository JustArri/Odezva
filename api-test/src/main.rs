use axum::{
    extract::Path,
    http::StatusCode,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use tower_http::{
    cors::CorsLayer,
    trace::TraceLayer,
};
use utoipa::ToSchema;
use utoipa_axum::{
    router::OpenApiRouter,
    routes,
};
use utoipa_swagger_ui::SwaggerUi;

#[derive(Debug, Serialize, Deserialize, ToSchema)]
struct Todo {
    id: u64,
    title: String,
    completed: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
struct CreateTodo {
    title: String,
}

#[utoipa::path(
    get,
    path = "/todos/{id}",
    params(
        ("id" = u64, Path, description = "Todo ID")
    ),
    responses(
        (
            status = 200,
            description = "Todo found",
            body = Todo
        ),
        (
            status = 404,
            description = "Todo not found"
        )
    )
)]
async fn get_todo(
    Path(id): Path<u64>,
) -> Result<Json<Todo>, StatusCode> {
    if id == 0 {
        return Err(StatusCode::NOT_FOUND);
    }

    Ok(Json(Todo {
        id,
        title: "Learn Axum".into(),
        completed: false,
    }))
}

#[utoipa::path(
    post,
    path = "/todos",
    request_body = CreateTodo,
    responses(
        (
            status = 201,
            description = "Todo created",
            body = Todo
        )
    )
)]
async fn create_todo(
    Json(input): Json<CreateTodo>,
) -> (StatusCode, Json<Todo>) {
    let todo = Todo {
        id: 1,
        title: input.title,
        completed: false,
    };

    (StatusCode::CREATED, Json(todo))
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt::init();

    // OpenApiRouter behaves similarly to axum::Router, but also
    // collects OpenAPI information from routes!().
    let (api_router, openapi) = OpenApiRouter::new()
        .routes(routes!(get_todo, create_todo))
        .split_for_parts();

    // Convert back to a normal Axum Router and attach Swagger UI.
    let app = Router::new()
        .merge(api_router)
        .merge(
            SwaggerUi::new("/swagger-ui")
                .url("/api-docs/openapi.json", openapi),
        )
        // tower-http middleware
        .layer(TraceLayer::new_for_http())
        .layer(CorsLayer::permissive());

    let listener = tokio::net::TcpListener::bind("0.0.0.0:3000")
        .await
        .unwrap();

    println!("API:        http://localhost:3000");
    println!("Swagger UI: http://localhost:3000/swagger-ui");
    println!("OpenAPI:    http://localhost:3000/api-docs/openapi.json");

    axum::serve(listener, app)
        .await
        .unwrap();
}
