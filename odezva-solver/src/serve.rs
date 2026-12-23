//! The command line every solver program has: its `main` is one call to
//! [`main`] with its solvers. See [`crate::worker`] for the protocol.

use crate::{jobs::solver::Solver, worker};
use clap::{Args, FromArgMatches, Parser, Subcommand};
use odezva_core::data::capability::MesherInfo;
use std::{
    io::{BufReader, Write},
    path::PathBuf,
    process::ExitCode,
    sync::Arc,
};

#[derive(Parser, Debug)]
#[command(disable_help_flag = true)]
struct Cli<E: Args> {
    #[arg(long = "help", action = clap::ArgAction::HelpLong, help = "Print help")]
    help: Option<bool>,

    /// Print the license this copy is made under, and exit.
    #[arg(long)]
    license: bool,

    /// How long `serve` waits for a job before it ends, seconds.
    #[arg(long, value_name = "SECONDS", default_value_t = 30.0)]
    idle: f64,

    #[command(flatten)]
    extra: E,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Print the solvers' descriptions as a JSON array.
    Solvers,
    /// Print the meshers' descriptions as a JSON array.
    Meshers,
    /// Run the job spec on stdin's first line, writing events as JSON lines;
    /// a `cancel` line or the end of stdin cancels it.
    Run {
        /// Write the arrays as `.npy` files under this directory and send
        /// only their index.
        #[arg(long, value_name = "DIR")]
        data: Option<PathBuf>,
    },
    /// Run job after job from stdin, each a line `{"spec": ..., "data":
    /// ...}`, writing each one's events as `run` does; end when none has
    /// come for `--idle` seconds.
    Serve,
    /// Mesh the job spec on stdin's first line, without solving.
    Mesh,
    /// Solve the port modes of the job spec on stdin's first line, without
    /// running.
    PortModes,
}

/// No options beyond the protocol's.
#[derive(Args, Debug)]
pub struct NoOptions {}

/// Serves `solvers` as the program `name`.
pub fn main(name: &'static str, solvers: Vec<Arc<dyn Solver>>) -> ExitCode {
    main_with(name, |_: &NoOptions| solvers)
}

/// Serves the solvers `solvers` makes from the program's own options `E`.
pub fn main_with<E: Args>(
    name: &'static str,
    solvers: impl FnOnce(&E) -> Vec<Arc<dyn Solver>>,
) -> ExitCode {
    let command = <Cli<E> as clap::CommandFactory>::command()
        .name(name)
        .version(env!("APP_VERSION"))
        .long_version(odezva_license::long_version(env!("APP_VERSION")))
        .about("An Odezva solver: runs job specs from stdin and writes JSON lines to stdout");
    let mut help = command.clone();
    let args = match Cli::<E>::from_arg_matches(&command.get_matches()) {
        Ok(args) => args,
        Err(error) => error.exit(),
    };
    // Solvers warn of their license only when asked: their stderr is a job's
    // log. Each still keeps the stamp whole.
    odezva_license::stamp();
    if args.license {
        odezva_license::print(env!("APP_VERSION"));
        return ExitCode::SUCCESS;
    }
    let Some(command) = args.command else {
        let _ = help.print_long_help();
        return ExitCode::from(2);
    };
    // Logs go to stderr, which the job service passes on.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("ODEZVA_LOG")
                .unwrap_or_else(|_| "warn".into()),
        )
        .init();
    let solvers = solvers(&args.extra);
    let mut stdout = std::io::stdout().lock();
    let written = match command {
        Commands::Solvers => {
            let infos: Vec<_> = solvers.iter().map(|solver| solver.info()).collect();
            print_json(&mut stdout, &infos)
        }
        Commands::Meshers => {
            let mut infos: Vec<MesherInfo> = Vec::new();
            for mesher in solvers.iter().filter_map(|solver| solver.mesher()) {
                let info = mesher.info();
                if infos.iter().all(|known| known.id != info.id) {
                    infos.push(info);
                }
            }
            print_json(&mut stdout, &infos)
        }
        Commands::Run { data } => worker::serve_run(
            &solvers,
            BufReader::new(std::io::stdin()),
            &mut stdout,
            data.as_deref(),
        ),
        Commands::Serve => worker::serve_jobs(
            &solvers,
            BufReader::new(std::io::stdin()),
            &mut stdout,
            std::time::Duration::from_secs_f64(args.idle.max(0.0)),
        ),
        Commands::Mesh => worker::serve_mesh(&solvers, std::io::stdin().lock(), &mut stdout),
        Commands::PortModes => {
            worker::serve_port_modes(&solvers, std::io::stdin().lock(), &mut stdout)
        }
    };
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{name}: {error}");
            ExitCode::FAILURE
        }
    }
}

fn print_json(output: &mut impl Write, value: &impl serde::Serialize) -> std::io::Result<()> {
    serde_json::to_writer(&mut *output, value)?;
    writeln!(output)
}
