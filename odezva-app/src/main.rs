use axum::{Json, Router, routing::get};
use clap::{ArgAction, Parser};
use serde::Serialize;
use tower_http::compression::CompressionLayer;
use tracing::{error, info, warn};

mod frontend;

const VERSION: &str = env!("APP_VERSION");

#[derive(Parser, Debug)]
#[command(
    name = "odezva-app",
    version = env!("APP_VERSION"),
    long_version = odezva_license::long_version(env!("APP_VERSION")),
    about = "Odezva GUI: serves the web front end for the project editor and the job service",
    disable_help_flag = true
)]
struct Args {
    #[arg(long = "help", action = ArgAction::HelpLong, help = "Print help")]
    help: Option<bool>,

    /// Print the license this copy is made under, and exit.
    #[arg(long)]
    license: bool,

    /// Address to serve the GUI on.
    #[arg(long, default_value = "0.0.0.0:8080")]
    bind: String,

    /// The project editor's URL; by default the GUI's host on port 8081.
    #[arg(long, value_name = "URL")]
    editor: Option<String>,

    /// A job service's URL; by default the GUI's host on port 8082. Give it
    /// once per job service: the GUI runs each job on one of them, the least
    /// busy or the one picked, and people can add more in its settings.
    #[arg(long, value_name = "URL")]
    runtime: Vec<String>,
}

/// Where the GUI finds the services; `null` or empty for the defaults.
#[derive(Clone, Serialize)]
struct Config {
    editor: Option<String>,
    runtimes: Vec<String>,
}

#[tokio::main]
async fn main() {
    let args = Args::parse();

    if args.license {
        odezva_license::print(VERSION);
        return;
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("ODEZVA_LOG")
                .unwrap_or_else(|_| "odezva_app=info".into()),
        )
        .init();

    info!("** Odezva GUI version: {VERSION} **");
    warn!("{}", odezva_license::startup_warning());

    let config = Config {
        editor: args.editor.map(|url| url.trim_end_matches('/').to_owned()),
        runtimes: args
            .runtime
            .iter()
            .map(|url| url.trim_end_matches('/').to_owned())
            .collect(),
    };
    let router = Router::new()
        .route("/config.json", get(move || async move { Json(config) }))
        .fallback(frontend::serve)
        .layer(CompressionLayer::new());

    let listener = tokio::net::TcpListener::bind(&args.bind)
        .await
        .expect("failed to bind server port");
    info!("Listening on {}", args.bind);

    let result = axum::serve(listener, router)
        .with_graceful_shutdown(async {
            if let Err(e) = tokio::signal::ctrl_c().await {
                error!("failed to wait for Ctrl+C: {e}");
            }
        })
        .await;
    if let Err(e) = result {
        error!("{e}");
    }
}
