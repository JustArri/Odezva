//! Workers in processes of their own: the `odezva-worker` side, which runs
//! a job spec read on stdin and writes what happens as JSON lines, and the
//! runtime side, which hosts a worker command's solvers as if they were its
//! own. The command may run anywhere, such as `ssh host odezva-worker`.
//!
//! The protocol, one JSON value per line:
//!
//! - `<command> solvers` and `<command> meshers` print the solvers' and
//!   meshers' descriptions as one array.
//! - `<command> run` reads a [`JobSpec`] line, then answers
//!   [`WorkerEvent`]s, the last being `finished`, `failed` or `cancelled`.
//!   A `cancel` line, or the end of its input, cancels the job.
//! - `<command> mesh` reads a [`JobSpec`] line and answers a [`MeshAnswer`].

use crate::jobs::{
    JobSpec, Progress,
    results::{Array, DiagnosticResult, Results},
    solver::{Mesher, RunContext, Solver, SolverError, SolverInput, mesh_job, run_job},
};
use odezva_core::data::{
    capability::{MesherInfo, SolverInfo},
    project::Project,
    setup::SetupId,
};
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

/// What a worker reports of a running job, one per line.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum WorkerEvent {
    Progress { progress: Progress },
    Finished { results: Box<Results<Array>> },
    Failed { error: String },
    Cancelled,
}

/// A worker's answer to `mesh`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeshAnswer {
    Mesh(Box<DiagnosticResult<Array>>),
    Failed(String),
}

/// What a worker reads: a spec, borrowed when the runtime sends one.
#[derive(Serialize)]
struct SpecRef<'a> {
    project: &'a Project,
    setup: SetupId,
}

/// A line that cancels a running job.
const CANCEL: &str = "cancel";

//--------------------------------------------------------------------------------------------------
// The worker side

/// Runs the spec on the first line of `input` with the one of `solvers` its
/// setup names, writing events to `output`. Later lines are read while it
/// runs: `cancel`, or the end of the input, cancels it.
pub fn serve_run(
    solvers: &[Arc<dyn Solver>],
    input: impl BufRead + Send + 'static,
    output: &mut impl Write,
) -> std::io::Result<()> {
    let mut lines = input.lines();
    let spec = match lines.next().transpose()? {
        Some(line) => serde_json::from_str::<JobSpec>(&line),
        None => return Ok(()),
    };
    let event = match spec {
        Err(error) => WorkerEvent::Failed {
            error: format!("the job spec does not parse: {error}"),
        },
        Ok(spec) => {
            let cancelled = Arc::new(AtomicBool::new(false));
            let flag = cancelled.clone();
            std::thread::spawn(move || {
                for line in lines {
                    match line {
                        Ok(line) if line.trim() != CANCEL => continue,
                        _ => break,
                    }
                }
                flag.store(true, Ordering::Relaxed);
            });
            run_spec(solvers, &spec, cancelled, output)
        }
    };
    write_line(output, &event)
}

fn run_spec(
    solvers: &[Arc<dyn Solver>],
    spec: &JobSpec,
    cancelled: Arc<AtomicBool>,
    output: &mut impl Write,
) -> WorkerEvent {
    let Some(solver) = spec_solver(solvers, spec) else {
        return WorkerEvent::Failed {
            error: format!(
                "this worker has no solver '{}'",
                setup_solver(spec).unwrap_or_default()
            ),
        };
    };
    let (sender, receiver) = mpsc::channel::<Progress>();
    let result = std::thread::scope(|scope| {
        let run = scope.spawn(|| {
            let mut context = RunContext::new(cancelled, move |progress: &Progress| {
                let _ = sender.send(progress.clone());
            });
            run_job(spec, solver.as_ref(), &mut context)
        });
        for progress in receiver {
            let _ = write_line(output, &WorkerEvent::Progress { progress });
        }
        run.join().expect("the solver panicked")
    });
    match result {
        Ok(results) => WorkerEvent::Finished {
            results: Box::new(results),
        },
        Err(error) if error.is_cancelled() => WorkerEvent::Cancelled,
        Err(error) => WorkerEvent::Failed {
            error: error.to_string(),
        },
    }
}

/// Meshes the spec on the first line of `input` with its solver's mesher.
pub fn serve_mesh(
    solvers: &[Arc<dyn Solver>],
    input: impl BufRead,
    output: &mut impl Write,
) -> std::io::Result<()> {
    let Some(line) = input.lines().next().transpose()? else {
        return Ok(());
    };
    let answer = match serde_json::from_str::<JobSpec>(&line) {
        Err(error) => MeshAnswer::Failed(format!("the job spec does not parse: {error}")),
        Ok(spec) => match spec_solver(solvers, &spec) {
            None => MeshAnswer::Failed("this worker has no such solver".into()),
            Some(solver) => match solver.mesher() {
                None => MeshAnswer::Failed(format!("{} has no mesher", solver.info().name)),
                Some(mesher) => match mesh_job(&spec, &solver.info(), mesher.as_ref()) {
                    Ok(mesh) => MeshAnswer::Mesh(Box::new(mesh)),
                    Err(error) => MeshAnswer::Failed(error.to_string()),
                },
            },
        },
    };
    write_line(output, &answer)
}

fn setup_solver(spec: &JobSpec) -> Option<String> {
    spec.project
        .setup(spec.setup)
        .map(|setup| setup.setup.solver.clone())
}

fn spec_solver<'a>(solvers: &'a [Arc<dyn Solver>], spec: &JobSpec) -> Option<&'a Arc<dyn Solver>> {
    let id = setup_solver(spec)?;
    solvers.iter().find(|solver| solver.info().id == id)
}

fn write_line(output: &mut impl Write, value: &impl Serialize) -> std::io::Result<()> {
    serde_json::to_writer(&mut *output, value)?;
    output.write_all(b"\n")?;
    output.flush()
}

//--------------------------------------------------------------------------------------------------
// The runtime side

/// The solvers of a worker command, each run in a process of its own.
pub fn remote_solvers(command: &str) -> Result<Vec<Arc<dyn Solver>>, String> {
    let solvers: Vec<SolverInfo> = query(command, "solvers")?;
    let meshers: Vec<MesherInfo> = query(command, "meshers")?;
    Ok(solvers
        .into_iter()
        .map(|info| {
            let mesher = info
                .mesher
                .as_ref()
                .and_then(|id| meshers.iter().find(|mesher| &mesher.id == id))
                .cloned();
            Arc::new(ProcessSolver {
                command: command.into(),
                info,
                mesher,
            }) as Arc<dyn Solver>
        })
        .collect())
}

/// `<command> <subcommand>` run by the shell, so that a command may be any
/// shell command line.
fn shell(command: &str, subcommand: &str) -> Command {
    let mut shell = Command::new("sh");
    shell.arg("-c").arg(format!("{command} {subcommand}"));
    shell
}

fn query<T: serde::de::DeserializeOwned>(command: &str, subcommand: &str) -> Result<T, String> {
    let output = shell(command, subcommand)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| format!("cannot start '{command}': {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "'{command} {subcommand}' failed: {}",
            output.status
        ));
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("'{command} {subcommand}' answered no {subcommand}: {error}"))
}

/// A solver a worker command runs: one process per job.
pub struct ProcessSolver {
    command: String,
    info: SolverInfo,
    mesher: Option<MesherInfo>,
}

/// How often a running job's process is checked for a cancel.
const CANCEL_POLL: Duration = Duration::from_millis(50);

impl ProcessSolver {
    fn start(&self, subcommand: &str, input: &SolverInput) -> Result<Child, SolverError> {
        let mut child = shell(&self.command, subcommand)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|error| failed(format!("cannot start '{}': {error}", self.command)))?;
        let mut stdin = child.stdin.take().expect("piped");
        let spec = SpecRef {
            project: input.project,
            setup: input.setup.id,
        };
        write_line(&mut stdin, &spec)
            .map_err(|error| failed(format!("cannot send the job: {error}")))?;
        child.stdin = Some(stdin);
        Ok(child)
    }
}

fn failed(message: String) -> SolverError {
    SolverError::Failed(message)
}

impl Solver for ProcessSolver {
    fn info(&self) -> SolverInfo {
        self.info.clone()
    }

    fn run(
        &self,
        input: &SolverInput,
        context: &mut RunContext,
    ) -> Result<Results<Array>, SolverError> {
        let mut child = self.start("run", input)?;
        let stdout = child.stdout.take().expect("piped");
        let mut stdin: Option<ChildStdin> = child.stdin.take();
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let outcome = loop {
            if context.is_cancelled()
                && let Some(mut pipe) = stdin.take()
            {
                let _ = writeln!(pipe, "{CANCEL}");
            }
            let line = match receiver.recv_timeout(CANCEL_POLL) {
                Ok(line) => line,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    break Err(failed(format!(
                        "the worker ended without a result: {}",
                        child
                            .wait()
                            .map_or_else(|error| error.to_string(), |status| status.to_string())
                    )));
                }
            };
            match serde_json::from_str::<WorkerEvent>(&line) {
                Ok(WorkerEvent::Progress { progress }) => context.report(progress),
                Ok(WorkerEvent::Finished { results }) => break Ok(*results),
                Ok(WorkerEvent::Failed { error }) => break Err(failed(error)),
                Ok(WorkerEvent::Cancelled) => break Err(SolverError::Cancelled),
                Err(error) => break Err(failed(format!("the worker said '{line}': {error}"))),
            }
        };
        drop(stdin);
        let _ = child.wait();
        outcome
    }

    fn mesher(&self) -> Option<Arc<dyn Mesher>> {
        let info = self.mesher.clone()?;
        Some(Arc::new(ProcessMesher {
            command: self.command.clone(),
            info,
            solver: self.info.clone(),
        }))
    }
}

/// A solver's mesher a worker command runs.
pub struct ProcessMesher {
    command: String,
    info: MesherInfo,
    solver: SolverInfo,
}

impl Mesher for ProcessMesher {
    fn info(&self) -> MesherInfo {
        self.info.clone()
    }

    fn mesh(&self, input: &SolverInput) -> Result<DiagnosticResult<Array>, SolverError> {
        let solver = ProcessSolver {
            command: self.command.clone(),
            info: self.solver.clone(),
            mesher: None,
        };
        let mut child = solver.start("mesh", input)?;
        drop(child.stdin.take());
        let output = child
            .wait_with_output()
            .map_err(|error| failed(format!("the worker failed: {error}")))?;
        match serde_json::from_slice::<MeshAnswer>(&output.stdout) {
            Ok(MeshAnswer::Mesh(mesh)) => Ok(*mesh),
            Ok(MeshAnswer::Failed(error)) => Err(failed(error)),
            Err(error) => Err(failed(format!("the worker answered no mesh: {error}"))),
        }
    }
}
