use axum::extract::DefaultBodyLimit;
use clap::{ArgAction, Parser};
use odezva_core::project_files;
use odezva_editor::{api, app_state::AppState};
use std::path::PathBuf;
use tokio_util::sync::CancellationToken;
use tower_http::{compression::CompressionLayer, cors::CorsLayer};
use tracing::{error, info, warn};

const VERSION: &str = env!("APP_VERSION");

/// The largest request body, bytes.
const MAX_BODY: usize = 256 << 20;

#[derive(Parser, Debug)]
#[command(
    name = "odezva-editor",
    version = env!("APP_VERSION"),
    long_version = odezva_license::long_version(env!("APP_VERSION")),
    about = "Odezva project editor: opens, edits, checks and saves projects",
    disable_help_flag = true
)]
struct Args {
    #[arg(long = "help", action = ArgAction::HelpLong, help = "Print help")]
    help: Option<bool>,

    /// Print the license this copy is made under, and exit.
    #[arg(long)]
    license: bool,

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

    if args.license {
        odezva_license::print(VERSION);
        return;
    }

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
    warn!("{}", odezva_license::startup_warning());

    if let Ok(dir) = project_files::projects_dir().await {
        info!("Projects directory: {dir:?}");
    }

    let stop = CancellationToken::new();
    let state = AppState::new(stop.clone());

    let router = api::router()
        // Projects with imported data, such as a field source's samples or
        // a large Touchstone block, outgrow axum's 2 MB default.
        .layer(DefaultBodyLimit::max(MAX_BODY))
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

async fn stop_on_ctrl_c(stop: CancellationToken) {
    info!("press Ctrl+C to stop");
    match tokio::signal::ctrl_c().await {
        Ok(_) => println!(),
        Err(e) => error!("failed to wait for Ctrl^C signal: {e}"),
    }

    info!("stopping...");
    stop.cancel();
}
