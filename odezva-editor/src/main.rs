use clap::{ArgAction, Parser};
use odezva_core::{
    data::{
        domain::Dimension,
        material::MaterialId,
        object::{ObjectInput, Shape},
        project::Project,
        units::{Interval, Units},
    },
    project_files::{self, ProjectFileError},
};
use odezva_editor::{api, app_state::AppState};
use std::path::PathBuf;
use tokio_util::sync::CancellationToken;
use tower_http::{compression::CompressionLayer, cors::CorsLayer};
use tracing::{error, info, warn};

const VERSION: &str = env!("APP_VERSION");

#[derive(Parser, Debug)]
#[command(
    name = "odezva-editor",
    version = env!("APP_VERSION"),
    about = "Odezva project editor: opens, edits, checks and saves projects",
    disable_help_flag = true
)]
struct Args {
    #[arg(long = "help", action = ArgAction::HelpLong, help = "Print help")]
    help: Option<bool>,

    /// Address to serve the API on.
    #[arg(long, default_value = "0.0.0.0:8081")]
    bind: String,

    /// Write the OpenAPI document to this file and exit.
    #[arg(long, value_name = "FILE")]
    openapi: Option<PathBuf>,
}

#[tokio::main]
async fn main() {
    let args = Args::parse();

    if let Some(path) = args.openapi {
        let json = api::api_router()
            .into_openapi()
            .to_pretty_json()
            .expect("failed to serialize the OpenAPI document");
        std::fs::write(&path, json).expect("failed to write the OpenAPI document");
        return;
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("ODEZVA_LOG")
                .unwrap_or_else(|_| "odezva_editor=info".into()),
        )
        .init();

    info!("** Odezva editor version: {VERSION} **");

    if let Ok(dir) = project_files::projects_dir().await {
        info!("Projects directory: {dir:?}");
    }

    let stop = CancellationToken::new();
    let state = AppState::new(stop.clone());
    open_test_project(&state).await;

    let router = api::router()
        .layer(CompressionLayer::new())
        .layer(CorsLayer::permissive())
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(&args.bind)
        .await
        .expect("failed to bind server port");

    let server_stop = stop.clone();
    let server_handle = tokio::spawn(async move {
        axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                let _ = server_stop.cancelled().await;
            })
            .await
            .unwrap();
    });
    info!("Listening on {}; API docs at /api/docs", args.bind);

    stop_on_ctrl_c(stop).await;

    if let Err(e) = server_handle.await {
        error!("{e}");
    }

    info!("exiting");
}

/// Opens a small sample project under a fixed id, for development; once it
/// is saved, the saved file instead.
async fn open_test_project(state: &AppState) {
    let id = uuid::Uuid::parse_str("3c8c693d-15b8-4a00-abf8-f54efad2c2a2")
        .unwrap()
        .into();
    match project_files::load(id).await {
        Ok(project) => {
            state.projects.insert(id, project).await.unwrap();
            return;
        }
        Err(ProjectFileError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            // A sample in its place could be saved over the file.
            warn!("not opening the sample project: its saved file is unreadable ({error})");
            return;
        }
    }

    let mut project = Project::new(
        "Test project".into(),
        Dimension::One,
        Units::default(),
        Interval::new("0.2".into(), "0.4".into()),
    )
    .expect("valid test project");
    project
        .create_parameter("x".into(), "Just an 'x' value.".into(), "10".into())
        .unwrap();
    project
        .create_parameter("y".into(), "Just a 'y' value.".into(), "sin(y)".into())
        .unwrap();
    project
        .create_parameter("z".into(), "Just a 'z' value.".into(), "y".into())
        .unwrap();
    project
        .create_object(ObjectInput::new(
            "Slab",
            MaterialId(1),
            Shape::interval("0", "x"),
        ))
        .unwrap();

    state.projects.insert(id, project).await.unwrap();
}

async fn stop_on_ctrl_c(stop: CancellationToken) {
    info!("press Ctrl+C to stop");
    match tokio::signal::ctrl_c().await {
        Ok(_) => println!(),
        Err(e) => error!("failed to wait for Ctrl^C signal: {e}"),
    }

    info!("stopping...");
    stop.cancel();
}
