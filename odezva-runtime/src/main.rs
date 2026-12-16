use clap::{ArgAction, Parser};
use odezva_runtime::{
    api::{self, RuntimeState},
    jobs::{solver::Solver, store::JobStore},
    pool::JobManager,
    worker::{self, Arrays},
};
use std::{path::PathBuf, sync::Arc};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;
use tower_http::{compression::CompressionLayer, cors::CorsLayer};
use tracing::{error, info, warn};

const VERSION: &str = env!("APP_VERSION");

/// The solver programs built with this one, hosted from beside it.
const DEFAULT_SOLVERS: &[&str] = &["odezva-fdtd-1d", "odezva-fdfd-1d"];

/// The program `name` in this one's directory, as a shell word; `None`, with
/// a warning, when it is not there.
fn beside(name: &str) -> Option<String> {
    let path = std::env::current_exe()
        .ok()?
        .parent()?
        .join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    if !path.is_file() {
        warn!(
            "{} not found: build it with `cargo build --workspace`, or name solvers with --solver",
            path.display()
        );
        return None;
    }
    Some(format!(
        "'{}'",
        path.to_string_lossy().replace('\'', "'\\''")
    ))
}

#[derive(Parser, Debug)]
#[command(
    name = "odezva-runtime",
    version = env!("APP_VERSION"),
    about = "Odezva job service: runs submitted projects with the solvers",
    disable_help_flag = true
)]
struct Args {
    #[arg(long = "help", action = ArgAction::HelpLong, help = "Print help")]
    help: Option<bool>,

    /// Address to serve the API on.
    #[arg(long, default_value = "0.0.0.0:8082")]
    bind: String,

    /// Jobs running at once.
    #[arg(long, default_value_t = 1)]
    workers: usize,

    /// Also host the test solvers (`test_time_domain`,
    /// `test_frequency_domain`) of `odezva-test-solver` beside this program;
    /// they have no physics and write placeholder results. For development
    /// only.
    #[arg(long)]
    test_solver: bool,

    /// Milliseconds the test solver sleeps per step (10 steps per
    /// excitation), to watch progress and cancellation.
    #[arg(long, default_value_t = 0, requires = "test_solver")]
    test_solver_step_ms: u64,

    /// Host only the solvers given with `--solver` and `--remote`, not the
    /// solver programs beside this one.
    #[arg(long)]
    no_default_solvers: bool,

    /// A solver program on this machine whose solvers this service hosts,
    /// each job in a process of its own that writes its arrays straight into
    /// the job's directory; run by the shell, so it may carry options. A
    /// solver it has replaces one with the same id given before. May be
    /// given more than once.
    #[arg(long, value_name = "COMMAND")]
    solver: Vec<String>,

    /// Like `--solver`, for a command that runs elsewhere, such as `ssh host
    /// odezva-fdtd-1d`: its arrays come back inline over stdio.
    #[arg(long, value_name = "COMMAND")]
    remote: Vec<String>,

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
                .unwrap_or_else(|_| "odezva_runtime=info".into()),
        )
        .init();

    info!("** Odezva runtime version: {VERSION} **");

    let store = JobStore::open_default().expect("failed to open the jobs directory");
    let mut commands = Vec::new();
    if !args.no_default_solvers {
        commands.extend(DEFAULT_SOLVERS.iter().filter_map(|name| beside(name)));
    }
    if args.test_solver {
        info!("Hosting the test solvers too: their results are placeholders");
        match beside("odezva-test-solver") {
            Some(command) => {
                commands.push(format!("{command} --step-ms {}", args.test_solver_step_ms));
            }
            None => std::process::exit(1),
        }
    }
    let mut hosted: Vec<(String, Arrays)> = commands
        .into_iter()
        .map(|command| (command, Arrays::Files))
        .collect();
    hosted.extend(
        args.solver
            .into_iter()
            .map(|command| (command, Arrays::Files)),
    );
    hosted.extend(
        args.remote
            .into_iter()
            .map(|command| (command, Arrays::Inline)),
    );
    let mut solvers: Vec<Arc<dyn Solver>> = Vec::new();
    for (command, arrays) in &hosted {
        let found = match worker::process_solvers(command, *arrays) {
            Ok(found) => found,
            Err(error) => {
                error!("{error}");
                std::process::exit(1);
            }
        };
        for solver in found {
            let id = solver.info().id;
            info!("Hosting '{id}' through {command}");
            solvers.retain(|known| known.info().id != id);
            solvers.push(solver);
        }
    }
    if solvers.is_empty() {
        warn!("Hosting no solvers: jobs will be refused");
    }

    let stop = CancellationToken::new();
    let (notifications, _) = broadcast::channel(256);
    let jobs = JobManager::start(store, solvers, args.workers, notifications.clone())
        .expect("failed to start the job workers");
    let state = RuntimeState {
        stop: stop.clone(),
        notifications,
        jobs: jobs.clone(),
    };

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
            .with_graceful_shutdown(async move { server_stop.cancelled().await })
            .await
            .unwrap();
    });
    info!("Listening on {}; API docs at /api/docs", args.bind);

    info!("press Ctrl+C to stop");
    match tokio::signal::ctrl_c().await {
        Ok(()) => println!(),
        Err(e) => error!("failed to wait for Ctrl+C: {e}"),
    }
    info!("stopping...");
    stop.cancel();

    if let Err(e) = server_handle.await {
        error!("{e}");
    }

    info!("stopping jobs...");
    if let Err(e) = tokio::task::spawn_blocking(move || jobs.stop()).await {
        error!("{e}");
    }

    info!("exiting");
}
