use clap::{ArgAction, Parser};
use odezva_app::{api, app_state::AppState};
use odezva_core::{
    data::{
        domain::Dimension,
        material::MaterialId,
        object::{ObjectInput, Shape},
        project::Project,
        units::{Interval, Units},
    },
    project_files,
};
use tokio_util::sync::CancellationToken;
use tower_http::compression::CompressionLayer;
use tracing::{error, info};

const VERSION: &str = env!("APP_VERSION");

#[derive(Parser, Debug)]
#[command(
    name = "odezva",
    version = env!("APP_VERSION"),
    about = "Odezva",
    disable_help_flag = true
)]
struct Args {
    #[arg(long = "help", action = ArgAction::HelpLong, help = "Print help")]
    help: Option<bool>,

    /// Address to serve the API on.
    #[arg(long, default_value = "0.0.0.0:8080")]
    bind: String,
}

#[tokio::main]
async fn main() {
    let args = Args::parse();

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("ODEZVA_LOG")
                .unwrap_or_else(|_| "odezva_app=info".into()),
        )
        .init();

    info!("** Odezva version: {} **", VERSION);

    if let Ok(dir) = project_files::projects_dir().await {
        info!("Projects directory: {dir:?}");
    }

    let stop = CancellationToken::new();
    let state = AppState::new(stop.clone());
    open_test_project(&state).await;

    let router = api::router()
        .layer(CompressionLayer::new())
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

/// Opens a small sample project under a fixed id, for development.
async fn open_test_project(state: &AppState) {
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

    let id = uuid::Uuid::parse_str("3c8c693d-15b8-4a00-abf8-f54efad2c2a2")
        .unwrap()
        .into();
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
