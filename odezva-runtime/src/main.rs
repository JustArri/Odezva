use axum::extract::DefaultBodyLimit;
use clap::{ArgAction, Parser};
use odezva_runtime::{
    api::{self, RuntimeState},
    jobs::{solver::Solver, store::JobStore},
    pool::JobManager,
    status,
    worker::{self, Arrays},
};
use std::{path::PathBuf, sync::Arc};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;
use tower_http::{
    compression::{
        CompressionLayer, DefaultPredicate,
        predicate::{NotForContentType, Predicate},
    },
    cors::CorsLayer,
};
use tracing::{error, info, warn};

const VERSION: &str = env!("APP_VERSION");

/// The largest request body, bytes.
const MAX_BODY: usize = 256 << 20;

/// The solver programs built with this one, hosted from beside it.
const DEFAULT_SOLVERS: &[&str] = &[
    "odezva-fdtd-1d",
    "odezva-fdfd-1d",
    "odezva-fdtd-2d",
    "odezva-fdtd-2d-gpu",
    "odezva-fdtd-3d",
    "odezva-fdtd-3d-gpu",
];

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
    long_version = odezva_license::long_version(env!("APP_VERSION")),
    about = "Odezva job service: runs submitted projects with the solvers",
    disable_help_flag = true
)]
struct Args {
    #[arg(long = "help", action = ArgAction::HelpLong, help = "Print help")]
    help: Option<bool>,

    /// Print the license this copy is made under, and exit.
    #[arg(long)]
    license: bool,

    /// Address to serve the API on.
    #[arg(long, default_value = "0.0.0.0:8082")]
    bind: String,

    /// This service's name in its status, for people choosing among several
    /// job services; the machine's host name by default.
    #[arg(long)]
    name: Option<String>,

    /// Jobs running at once; by default one per GPU given with `--gpus`,
    /// else 1.
    #[arg(long)]
    workers: Option<usize>,

    /// The GPUs the workers step on, one per worker in turn: each an index
    /// among the GPUs a solver finds (from 0), or a part of its name, such
    /// as `--gpus 0,1` or `--gpus 3090,3050`. By default every worker
    /// steps on the GPU its solver prefers. A run splits its excitations
    /// across workers, and so GPUs, with `POST /api/jobs/split`.
    #[arg(long, value_name = "GPU,…", value_delimiter = ',')]
    gpus: Vec<String>,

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

    /// A job service split jobs may run parts on, such as
    /// `http://lab:8082`. Given, only these; else any a client names. May
    /// be given more than once.
    #[arg(long, value_name = "ADDRESS")]
    peer: Vec<String>,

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
                .unwrap_or_else(|_| "odezva_runtime=info".into()),
        )
        .init();

    info!("** Odezva runtime version: {VERSION} **");
    warn!("{}", odezva_license::startup_warning());

    let store = JobStore::open_default().expect("failed to open the jobs directory");
    let mut commands = Vec::new();
    if !args.no_default_solvers {
        commands.extend(DEFAULT_SOLVERS.iter().filter_map(|name| beside(name)));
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
    let workers = args.workers.unwrap_or(args.gpus.len().max(1));
    let jobs = JobManager::start(store, solvers, workers, notifications.clone())
        .expect("failed to start the job workers");
    if !args.peer.is_empty() {
        info!("split jobs may run parts on {}", args.peer.join(", "));
        jobs.allow_peers(args.peer);
    }
    if !args.gpus.is_empty() {
        for index in 0..workers {
            info!(
                "worker {index} steps on GPU '{}'",
                args.gpus[index % args.gpus.len()]
            );
        }
        jobs.set_gpus(args.gpus);
    }
    let state = RuntimeState {
        stop: stop.clone(),
        notifications,
        jobs: jobs.clone(),
        name: args
            .name
            .or_else(status::host_name)
            .unwrap_or_else(|| "job service".into())
            .into(),
    };

    let router = api::router()
        // Projects with imported data, such as a field source's samples or
        // a large Touchstone block, outgrow axum's 2 MB default.
        .layer(DefaultBodyLimit::max(MAX_BODY))
        // Arrays of floats barely compress, and compressing a large one
        // took far longer than sending it.
        .layer(CompressionLayer::new().compress_when(
            DefaultPredicate::new().and(NotForContentType::const_new("application/x-npy")),
        ))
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
