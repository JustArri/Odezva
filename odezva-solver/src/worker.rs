//! Solvers in processes of their own: the solver program's side, which runs
//! a job spec read on stdin and writes what happens as JSON lines, and the
//! job service's side, which hosts a solver command's solvers as if they
//! were its own. The command may run anywhere, such as `ssh host
//! odezva-fdtd-1d`.
//!
//! The protocol, one JSON value per line:
//!
//! - `<command> solvers` and `<command> meshers` print the solvers' and
//!   meshers' descriptions as one array.
//! - `<command> run` reads a [`JobSpec`] line, then answers
//!   [`WorkerEvent`]s, the last being `finished`, `failed` or `cancelled`.
//!   A `cancel` line, or the end of its input, cancels the job. With
//!   `--data <dir>` it writes the arrays under `dir` instead, as
//!   [`crate::files`] lays them out, and ends with `stored` and their index.
//! - `<command> serve` runs job after job, each a line `{"spec": <JobSpec>,
//!   "data": <dir or null>}` answered as `run` answers, so that what a
//!   solver opens once, such as a GPU, serves every job. It ends at the
//!   end of its input, or when no job has come for `--idle` seconds (30
//!   unless the command, as `<program> --idle 5`, says otherwise).
//! - `<command> mesh` reads a [`JobSpec`] line and answers a [`MeshAnswer`].
//! - `<command> port-modes` reads a [`JobSpec`] line and answers a
//!   [`PortModesAnswer`].

use crate::jobs::{
    BandSlice, JobSpec, MeshLines, Progress,
    results::{Array, ArrayRef, DiagnosticResult, Results},
    solver::{
        Mesher, RunContext, Solver, SolverError, SolverInput, mesh_job, port_modes_job, run_job,
        run_job_into,
    },
};
use odezva_core::data::{
    capability::{MesherInfo, SolverInfo},
    excitation::ExcitationId,
    project::Project,
    setup::SetupId,
};
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

/// What a worker reports of a running job, one per line.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum WorkerEvent {
    Progress {
        progress: Progress,
    },
    Finished {
        results: Box<Results<Array>>,
    },
    /// Finished, with the arrays written under the `--data` directory.
    Stored {
        results: Box<Results<ArrayRef>>,
    },
    Failed {
        error: String,
    },
    Cancelled,
}

/// A worker's answer to `mesh`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeshAnswer {
    Mesh(Box<DiagnosticResult<Array>>),
    Failed(String),
}

/// A worker's answer to `port-modes`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortModesAnswer {
    Modes(Box<DiagnosticResult<Array>>),
    /// The solver solves no port modes.
    Unsupported,
    Failed(String),
}

/// What a worker reads: a spec, borrowed when the runtime sends one.
#[derive(Serialize)]
struct SpecRef<'a> {
    project: &'a Project,
    setup: SetupId,
    #[serde(skip_serializing_if = "Option::is_none")]
    excitations: Option<&'a [ExcitationId]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    band: Option<BandSlice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mesh_lines: Option<&'a MeshLines>,
}

/// What `serve` reads per job: a spec, and where to write its arrays.
#[derive(Serialize)]
struct JobRef<'a> {
    spec: SpecRef<'a>,
    data: Option<&'a Path>,
}

#[derive(Deserialize)]
struct Job {
    spec: JobSpec,
    data: Option<std::path::PathBuf>,
}

/// A line that cancels a running job.
const CANCEL: &str = "cancel";

//--------------------------------------------------------------------------------------------------
// The worker side

/// Runs the spec on the first line of `input` with the one of `solvers` its
/// setup names, writing events to `output`, and the arrays under `data` if
/// given. Later lines are read while it runs: `cancel`, or the end of the
/// input, cancels it.
pub fn serve_run(
    solvers: &[Arc<dyn Solver>],
    input: impl BufRead + Send + 'static,
    output: &mut impl Write,
    data: Option<&Path>,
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
            run_spec(solvers, &spec, cancelled, output, data)
        }
    };
    write_line(output, &event)
}

/// Runs the jobs that come on `input` one after another, as
/// [`serve_run`] runs one, until the input ends or none has come for
/// `idle`. A `cancel` line cancels the job before it.
pub fn serve_jobs(
    solvers: &[Arc<dyn Solver>],
    input: impl BufRead + Send + 'static,
    output: &mut impl Write,
    idle: Duration,
) -> std::io::Result<()> {
    let (sender, jobs) = mpsc::channel::<(String, Arc<AtomicBool>)>();
    std::thread::spawn(move || {
        // The flag of the job last read, which a cancel line or the end of
        // the input sets, even before the job starts.
        let mut last: Option<Arc<AtomicBool>> = None;
        for line in input.lines() {
            let Ok(line) = line else { break };
            if line.trim() == CANCEL {
                if let Some(flag) = &last {
                    flag.store(true, Ordering::Relaxed);
                }
                continue;
            }
            let flag = Arc::new(AtomicBool::new(false));
            last = Some(flag.clone());
            if sender.send((line, flag)).is_err() {
                return;
            }
        }
        if let Some(flag) = &last {
            flag.store(true, Ordering::Relaxed);
        }
    });
    while let Ok((line, cancelled)) = jobs.recv_timeout(idle) {
        let event = match serde_json::from_str::<Job>(&line) {
            Err(error) => WorkerEvent::Failed {
                error: format!("the job does not parse: {error}"),
            },
            Ok(job) => run_spec(solvers, &job.spec, cancelled, output, job.data.as_deref()),
        };
        write_line(output, &event)?;
    }
    Ok(())
}

fn run_spec(
    solvers: &[Arc<dyn Solver>],
    spec: &JobSpec,
    cancelled: Arc<AtomicBool>,
    output: &mut impl Write,
    data: Option<&Path>,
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
            })
            .with_gpu(std::env::var(crate::gpu::ENV).ok());
            let finished = |results| WorkerEvent::Finished {
                results: Box::new(results),
            };
            let stored = |results| WorkerEvent::Stored {
                results: Box::new(results),
            };
            match data {
                None => run_job(spec, solver.as_ref(), &mut context).map(finished),
                Some(dir) => run_job_into(spec, solver.as_ref(), &mut context, dir).map(stored),
            }
        });
        for progress in receiver {
            let _ = write_line(output, &WorkerEvent::Progress { progress });
        }
        run.join().expect("the solver panicked")
    });
    match result {
        Ok(event) => event,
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

/// Answers `port-modes` for the job spec on `input`'s first line.
pub fn serve_port_modes(
    solvers: &[Arc<dyn Solver>],
    input: impl BufRead,
    output: &mut impl Write,
) -> std::io::Result<()> {
    let Some(line) = input.lines().next().transpose()? else {
        return Ok(());
    };
    let answer = match serde_json::from_str::<JobSpec>(&line) {
        Err(error) => PortModesAnswer::Failed(format!("the job spec does not parse: {error}")),
        Ok(spec) => match spec_solver(solvers, &spec) {
            None => PortModesAnswer::Failed("this worker has no such solver".into()),
            Some(solver) => match port_modes_job(&spec, solver.as_ref()) {
                Ok(Some(modes)) => PortModesAnswer::Modes(Box::new(modes)),
                Ok(None) => PortModesAnswer::Unsupported,
                Err(error) => PortModesAnswer::Failed(error.to_string()),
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

/// How a process solver's arrays come back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrays {
    /// As `.npy` files it writes into the job's directory: for a command
    /// on this machine.
    Files,
    /// Inline in its JSON: for a command elsewhere, such as over SSH.
    Inline,
}

/// The solvers of a solver command, whose jobs its `serve` processes run.
pub fn process_solvers(command: &str, arrays: Arrays) -> Result<Vec<Arc<dyn Solver>>, String> {
    let solvers: Vec<SolverInfo> = query(command, "solvers")?;
    let meshers: Vec<MesherInfo> = query(command, "meshers")?;
    let idle = Arc::new(Mutex::new(Vec::new()));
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
                arrays,
                idle: idle.clone(),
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

/// A solver a worker command runs. Its jobs go to the command's `serve`
/// processes, one job at a time each: a process that finished one waits
/// for the next, until it has waited long enough and ends.
pub struct ProcessSolver {
    command: String,
    info: SolverInfo,
    mesher: Option<MesherInfo>,
    arrays: Arrays,
    /// The command's processes between jobs, shared by its solvers.
    idle: Arc<Mutex<Vec<Serving>>>,
}

/// A `serve` process, and the GPU it was started for.
struct Serving {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: mpsc::Receiver<String>,
    gpu: Option<String>,
}

impl Serving {
    /// Ends the process, whatever it is doing.
    fn end(mut self) {
        drop(self.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// How often a running job's process is checked for a cancel.
const CANCEL_POLL: Duration = Duration::from_millis(50);

/// How long a process told to cancel may take to stop before it is
/// killed: a solver busy where it does not look for cancels would
/// otherwise keep its worker, and a stopping service, waiting.
const CANCEL_GRACE: Duration = Duration::from_secs(10);

fn spec_of<'a>(input: &SolverInput<'a>) -> SpecRef<'a> {
    SpecRef {
        project: input.project,
        setup: input.setup.id,
        excitations: input.part,
        band: input.band,
        mesh_lines: input.mesh_lines,
    }
}

impl ProcessSolver {
    /// Starts the program's `subcommand`, stepping on the GPU `gpu` names,
    /// if any.
    fn spawn(&self, subcommand: &str, gpu: Option<&str>) -> Result<Child, SolverError> {
        let mut command = shell(&self.command, subcommand);
        if let Some(gpu) = gpu {
            command.env(crate::gpu::ENV, gpu);
        }
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|error| failed(format!("cannot start '{}': {error}", self.command)))
    }

    /// Starts the program on `input`, stepping on the GPU `gpu` names, if
    /// any.
    fn start(
        &self,
        subcommand: &str,
        input: &SolverInput,
        gpu: Option<&str>,
    ) -> Result<Child, SolverError> {
        let mut child = self.spawn(subcommand, gpu)?;
        let mut stdin = child.stdin.take().expect("piped");
        if let Err(error) = write_line(&mut stdin, &spec_of(input)) {
            // It ended before reading the job, which its status tells.
            drop(stdin);
            let _ = child.kill();
            let status = child
                .wait()
                .map_or_else(|error| error.to_string(), |status| status.to_string());
            return Err(failed(format!(
                "cannot send the job to '{}' ({error}): it ended with {status}",
                self.command
            )));
        }
        child.stdin = Some(stdin);
        Ok(child)
    }
}

fn failed(message: String) -> SolverError {
    SolverError::Failed(message)
}

/// A finished run's results.
enum Done {
    Inline(Results<Array>),
    Stored(Results<ArrayRef>),
}

impl ProcessSolver {
    /// A process of the command's on the GPU `gpu` that waits for a job,
    /// the ones that ended while waiting let go.
    fn take(&self, gpu: Option<&str>) -> Option<Serving> {
        let mut idle = self.idle.lock().expect("the idle processes");
        let mut ended = Vec::new();
        for (index, serving) in idle.iter_mut().enumerate() {
            if !matches!(serving.child.try_wait(), Ok(None)) {
                ended.push(index);
            }
        }
        for index in ended.into_iter().rev() {
            idle.swap_remove(index).end();
        }
        let at = idle
            .iter()
            .position(|serving| serving.gpu.as_deref() == gpu)?;
        Some(idle.swap_remove(at))
    }

    fn serving(&self, gpu: Option<&str>) -> Result<Serving, SolverError> {
        let mut child = self.spawn("serve", gpu)?;
        let stdout = child.stdout.take().expect("piped");
        let (sender, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Serving {
            stdin: child.stdin.take(),
            child,
            lines,
            gpu: gpu.map(str::to_owned),
        })
    }

    /// Runs `input` on a process of the command's, writing the arrays
    /// under `data` if given. A process that waited for it may have ended
    /// just as it came, unheard: the job then goes to a new one.
    fn serve(
        &self,
        input: &SolverInput,
        context: &mut RunContext,
        data: Option<&Path>,
    ) -> Result<Done, SolverError> {
        let gpu = context.gpu().map(str::to_owned);
        loop {
            let (mut serving, waited) = match self.take(gpu.as_deref()) {
                Some(serving) => (serving, true),
                None => (self.serving(gpu.as_deref())?, false),
            };
            let job = JobRef {
                spec: spec_of(input),
                data,
            };
            let sent = write_line(serving.stdin.as_mut().expect("open"), &job);
            let outcome = match sent {
                Ok(()) => follow(&mut serving, context),
                Err(_) => None,
            };
            match outcome {
                Some(Ok(done)) => {
                    self.idle.lock().expect("the idle processes").push(serving);
                    return Ok(done);
                }
                Some(Err(error)) => {
                    serving.end();
                    return Err(error);
                }
                None if waited => serving.end(),
                None => {
                    drop(serving.stdin.take());
                    let status = serving
                        .child
                        .wait()
                        .map_or_else(|error| error.to_string(), |status| status.to_string());
                    return Err(failed(format!(
                        "the solver process ended without a result: {status}"
                    )));
                }
            }
        }
    }
}

/// Relays a job's progress until it ends, telling its process to cancel
/// when `context` is; `None` if the process ended without a word.
fn follow(serving: &mut Serving, context: &mut RunContext) -> Option<Result<Done, SolverError>> {
    let mut cancelled: Option<std::time::Instant> = None;
    let mut heard = false;
    loop {
        if context.is_cancelled()
            && cancelled.is_none()
            && let Some(pipe) = &mut serving.stdin
        {
            let _ = writeln!(pipe, "{CANCEL}");
            let _ = pipe.flush();
            cancelled = Some(std::time::Instant::now());
        }
        if cancelled.is_some_and(|since| since.elapsed() > CANCEL_GRACE) {
            let _ = serving.child.kill();
            return Some(Err(SolverError::Cancelled));
        }
        let line = match serving.lines.recv_timeout(CANCEL_POLL) {
            Ok(line) => line,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) if !heard => return None,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Some(Err(failed(format!(
                    "the solver process ended without a result: {}",
                    serving
                        .child
                        .wait()
                        .map_or_else(|error| error.to_string(), |status| status.to_string())
                ))));
            }
        };
        heard = true;
        let event = serde_json::from_str::<WorkerEvent>(&line);
        let outcome = match event {
            Ok(WorkerEvent::Progress { progress }) => {
                context.report(progress);
                continue;
            }
            Ok(WorkerEvent::Finished { results }) => Ok(Done::Inline(*results)),
            Ok(WorkerEvent::Stored { results }) => Ok(Done::Stored(*results)),
            Ok(WorkerEvent::Failed { error }) => Err(failed(error)),
            Ok(WorkerEvent::Cancelled) => Err(SolverError::Cancelled),
            Err(error) => Err(failed(format!("the solver process said '{line}': {error}"))),
        };
        return Some(outcome);
    }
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
        match self.serve(input, context, None)? {
            Done::Inline(results) => Ok(results),
            Done::Stored(_) => Err(failed(
                "the solver stored results it was not asked to".into(),
            )),
        }
    }

    fn run_into(
        &self,
        input: &SolverInput,
        context: &mut RunContext,
        dir: &Path,
    ) -> Result<Results<ArrayRef>, SolverError> {
        if self.arrays == Arrays::Inline {
            let results = self.run(input, context)?;
            return crate::files::write_results(dir, results)
                .map_err(|error| failed(format!("writing the results failed: {error}")));
        }
        match self.serve(input, context, Some(dir))? {
            Done::Stored(index) => Ok(index),
            Done::Inline(results) => crate::files::write_results(dir, results)
                .map_err(|error| failed(format!("writing the results failed: {error}"))),
        }
    }

    fn port_modes(
        &self,
        input: &SolverInput,
    ) -> Option<Result<DiagnosticResult<Array>, SolverError>> {
        let answer = (|| {
            let mut child = self.start("port-modes", input, None)?;
            drop(child.stdin.take());
            let output = child
                .wait_with_output()
                .map_err(|error| failed(format!("the worker failed: {error}")))?;
            serde_json::from_slice::<PortModesAnswer>(&output.stdout)
                .map_err(|error| failed(format!("the worker answered no port modes: {error}")))
        })();
        match answer {
            Ok(PortModesAnswer::Modes(modes)) => Some(Ok(*modes)),
            Ok(PortModesAnswer::Unsupported) => None,
            Ok(PortModesAnswer::Failed(error)) => Some(Err(failed(error))),
            Err(error) => Some(Err(error)),
        }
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
            arrays: Arrays::Inline,
            idle: Default::default(),
        };
        let mut child = solver.start("mesh", input, None)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use odezva_core::data::{
        domain::Dimension,
        units::{Interval, Units},
    };

    /// What a solver program reads is a job spec with every field the job
    /// service's solver input carries, the kept mesh lines too.
    #[test]
    fn the_spec_a_solver_program_reads_keeps_the_mesh_lines() {
        let project = Project::new(
            "spec".into(),
            Dimension::One,
            Units::default(),
            Interval::new("1".into(), "10".into()),
        )
        .unwrap();
        let lines = MeshLines {
            x: Vec::new(),
            y: Vec::new(),
            z: vec![0.0, 0.5, 1.0],
        };
        let sent = SpecRef {
            project: &project,
            setup: SetupId(0),
            excitations: None,
            band: None,
            mesh_lines: Some(&lines),
        };
        let read: JobSpec = serde_json::from_str(&serde_json::to_string(&sent).unwrap()).unwrap();
        assert_eq!(read.mesh_lines, Some(lines));
    }
}
