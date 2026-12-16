use clap::{ArgAction, Parser};
use odezva_runtime::{
    api::{self, RuntimeState},
    jobs::{
        solver::Solver,
        store::JobStore,
        test_solver::{TestKind, TestSolver},
    },
    pool::JobManager,
    solvers, worker,
};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;
use tower_http::{compression::CompressionLayer, cors::CorsLayer};
use tracing::{error, info};

const VERSION: &str = env!("APP_VERSION");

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
    /// `test_frequency_domain`); they have no physics and write placeholder
    /// results. For development only.
    #[arg(long)]
    test_solver: bool,

    /// Milliseconds the test solver sleeps per step (10 steps per
    /// excitation), to watch progress and cancellation.
    #[arg(long, default_value_t = 0, requires = "test_solver")]
    test_solver_step_ms: u64,

    /// A worker command whose solvers this service hosts, each job in a
    /// process of its own, such as `odezva-worker` or `ssh host
    /// odezva-worker`; run by the shell. A solver it has replaces a built-in
    /// one with the same id. May be given more than once.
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
    let mut solvers = solvers::available();
    if args.test_solver {
        info!("Hosting the test solvers too: their results are placeholders");
        let delay = Duration::from_millis(args.test_solver_step_ms);
        solvers.extend(
            TestKind::ALL.into_iter().map(|kind| {
                Arc::new(TestSolver::new(kind).with_step_delay(delay)) as Arc<dyn Solver>
            }),
        );
    }

    for command in &args.remote {
        let remote = match worker::remote_solvers(command) {
            Ok(remote) => remote,
            Err(error) => {
                error!("{error}");
                std::process::exit(1);
            }
        };
        for solver in remote {
            let id = solver.info().id;
            info!("Hosting '{id}' through '{command}'");
            solvers.retain(|own| own.info().id != id);
            solvers.push(solver);
        }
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
