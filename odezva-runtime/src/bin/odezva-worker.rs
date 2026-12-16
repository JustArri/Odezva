//! Runs jobs in a process of its own, for the job service to host on this
//! machine or another: see [`odezva_runtime::worker`] for the protocol.

use clap::{ArgAction, Parser, Subcommand};
use odezva_runtime::{
    jobs::{
        solver::Solver,
        test_solver::{TestKind, TestSolver},
    },
    solvers, worker,
};
use std::{
    io::{BufReader, Write},
    process::ExitCode,
    sync::Arc,
    time::Duration,
};

#[derive(Parser, Debug)]
#[command(
    name = "odezva-worker",
    version = env!("APP_VERSION"),
    about = "Odezva worker: runs job specs from stdin and writes JSON lines to stdout",
    disable_help_flag = true
)]
struct Args {
    #[arg(long = "help", action = ArgAction::HelpLong, help = "Print help")]
    help: Option<bool>,

    /// Also host the test solvers, which have no physics. For development
    /// only.
    #[arg(long, global = true)]
    test_solver: bool,

    /// Milliseconds the test solver sleeps per step.
    #[arg(long, global = true, default_value_t = 0)]
    test_solver_step_ms: u64,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Print the solvers' descriptions as a JSON array.
    Solvers,
    /// Print the meshers' descriptions as a JSON array.
    Meshers,
    /// Run the job spec on stdin's first line, writing events as JSON lines;
    /// a `cancel` line or the end of stdin cancels it.
    Run,
    /// Mesh the job spec on stdin's first line, without solving.
    Mesh,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let mut solvers = solvers::available();
    if args.test_solver {
        let delay = Duration::from_millis(args.test_solver_step_ms);
        solvers.extend(
            TestKind::ALL.into_iter().map(|kind| {
                Arc::new(TestSolver::new(kind).with_step_delay(delay)) as Arc<dyn Solver>
            }),
        );
    }
    let mut stdout = std::io::stdout().lock();
    let written = match args.command {
        Commands::Solvers => {
            let infos: Vec<_> = solvers.iter().map(|solver| solver.info()).collect();
            print_json(&mut stdout, &infos)
        }
        Commands::Meshers => {
            let mut infos: Vec<odezva_core::data::capability::MesherInfo> = Vec::new();
            for mesher in solvers.iter().filter_map(|solver| solver.mesher()) {
                let info = mesher.info();
                if infos.iter().all(|known| known.id != info.id) {
                    infos.push(info);
                }
            }
            print_json(&mut stdout, &infos)
        }
        Commands::Run => worker::serve_run(&solvers, BufReader::new(std::io::stdin()), &mut stdout),
        Commands::Mesh => worker::serve_mesh(&solvers, std::io::stdin().lock(), &mut stdout),
    };
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("odezva-worker: {error}");
            ExitCode::FAILURE
        }
    }
}

fn print_json(output: &mut impl Write, value: &impl serde::Serialize) -> std::io::Result<()> {
    serde_json::to_writer(&mut *output, value)?;
    writeln!(output)
}
