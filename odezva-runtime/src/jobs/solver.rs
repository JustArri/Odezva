//! The solver interface and the worker side of a job.

use crate::{
    data::{
        capability::{MesherInfo, SolverInfo},
        model::{Model, ModelSetup},
        project::Project,
        setting::{Settings, check_diagnostics, resolve},
        setup::SetupId,
    },
    expressions::{
        ExpressionId,
        runtime::{Coordinate, ExpressionRuntime, RuntimeBuildError},
    },
    jobs::{
        JobSpec, Phase, Progress, SubmitError,
        results::{Array, DiagnosticResult, Results},
    },
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// What a solver gets: the snapshot's model, already checked for the setup,
/// the setup's settings, checked against what the solver declares, and the
/// snapshot itself for its expressions.
pub struct SolverInput<'a> {
    pub project: &'a Project,
    pub model: &'a Model,
    pub setup: &'a ModelSetup,
    pub settings: &'a Settings,
}

impl SolverInput<'_> {
    /// Whether the setup asks for the diagnostic `id`.
    pub fn wants(&self, id: &str) -> bool {
        self.setup
            .setup
            .diagnostics
            .iter()
            .any(|wanted| wanted == id)
    }

    /// Compiles the varying expressions a solver needs, sampled at its own
    /// points. Only the solver knows them, after meshing.
    pub fn runtime<C: Into<Coordinate>>(
        &self,
        expressions: impl IntoIterator<Item = ExpressionId>,
        coordinates: impl IntoIterator<Item = C>,
    ) -> Result<ExpressionRuntime, RuntimeBuildError> {
        ExpressionRuntime::new(self.project.expressions(), expressions, coordinates)
    }
}

/// A running job's link to whoever runs it: progress goes out, cancellation
/// comes in.
pub struct RunContext<'a> {
    cancelled: Arc<AtomicBool>,
    on_progress: Box<dyn FnMut(&Progress) + Send + 'a>,
}

impl<'a> RunContext<'a> {
    pub fn new(cancelled: Arc<AtomicBool>, on_progress: impl FnMut(&Progress) + Send + 'a) -> Self {
        Self {
            cancelled,
            on_progress: Box::new(on_progress),
        }
    }

    /// A context that is never cancelled and ignores progress.
    pub fn detached() -> RunContext<'static> {
        RunContext::new(Arc::default(), |_| {})
    }

    /// Reports progress. Callers throttle; solvers report whenever it helps.
    pub fn report(&mut self, progress: Progress) {
        (self.on_progress)(&progress);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// `Err(Cancelled)` once the job is cancelled; call it at least once per
    /// time step or frequency point.
    pub fn check(&self) -> Result<(), SolverError> {
        if self.is_cancelled() {
            Err(SolverError::Cancelled)
        } else {
            Ok(())
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SolverError {
    #[error("cancelled")]
    Cancelled,

    #[error("{0}")]
    Failed(String),
}

pub trait Solver: Send + Sync {
    /// What it is, what it supports and which settings it takes; the job
    /// service lists it and checks every job against it.
    fn info(&self) -> SolverInfo;

    /// Solves each excitation the setup selects on its own and returns every
    /// output's results.
    fn run(
        &self,
        input: &SolverInput,
        context: &mut RunContext,
    ) -> Result<Results<Array>, SolverError>;

    /// The mesher it discretizes the structure with, if it has one.
    fn mesher(&self) -> Option<Arc<dyn Mesher>> {
        None
    }
}

/// What discretizes a structure for a solver: it meshes a setup as a run of
/// that solver would, without solving.
pub trait Mesher: Send + Sync {
    fn info(&self) -> MesherInfo;

    /// The mesh of the setup's structure: nodes, cells, their sizes and
    /// what the solver's time step or matrix size follows from them.
    fn mesh(&self, input: &SolverInput) -> Result<DiagnosticResult<Array>, SolverError>;
}

/// Meshes a job's setup with `mesher`, after the checks a run makes against
/// `solver`, the setup's solver.
pub fn mesh_job(
    spec: &JobSpec,
    solver: &SolverInfo,
    mesher: &dyn Mesher,
) -> Result<DiagnosticResult<Array>, JobError> {
    let model = spec.model()?;
    let setup = model
        .setups
        .iter()
        .find(|setup| setup.id == spec.setup)
        .ok_or(SubmitError::SetupNotFound(spec.setup))?;
    if setup.setup.solver != solver.id {
        return Err(JobError::WrongSolver {
            solver: solver.name.clone(),
            setup: setup.setup.solver.clone(),
        });
    }
    let settings = check_supported(&model, spec.setup, solver)?;
    let input = SolverInput {
        project: &spec.project,
        model: &model,
        setup,
        settings: &settings,
    };
    Ok(mesher.mesh(&input)?)
}

#[derive(Debug, thiserror::Error)]
pub enum JobError {
    #[error(transparent)]
    Submit(#[from] SubmitError),

    #[error("{solver} cannot run a setup for solver '{setup}'")]
    WrongSolver { solver: String, setup: String },

    #[error(transparent)]
    Solver(#[from] SolverError),
}

impl JobError {
    pub fn is_cancelled(&self) -> bool {
        matches!(self, JobError::Solver(SolverError::Cancelled))
    }
}

/// The setup's settings, checked with what `setup` uses against what
/// `solver` supports; fails with every issue found.
pub fn check_supported(
    model: &Model,
    setup: SetupId,
    solver: &SolverInfo,
) -> Result<Settings, SubmitError> {
    let mut issues = model
        .unsupported(setup, &solver.name, &solver.capabilities)
        .ok_or(SubmitError::SetupNotFound(setup))?;
    let entry = model
        .setups
        .iter()
        .find(|entry| entry.id == setup)
        .expect("found above");
    issues.extend(check_diagnostics(&solver.name, &solver.diagnostics, entry));
    match resolve(&solver.name, &solver.settings, entry, &model.units) {
        Ok(settings) if issues.is_empty() => Ok(settings),
        Ok(_) => Err(SubmitError::NotRunnable { issues }),
        Err(invalid) => {
            issues.extend(invalid);
            Err(SubmitError::NotRunnable { issues })
        }
    }
}

/// Runs a job: builds the snapshot's model, checks the setup again, also
/// against what `solver` supports, and hands both to `solver`.
pub fn run_job(
    spec: &JobSpec,
    solver: &dyn Solver,
    context: &mut RunContext,
) -> Result<Results<Array>, JobError> {
    context.report(Progress::new(Phase::Preparing));
    let model = spec.model()?;
    let setup = model
        .setups
        .iter()
        .find(|setup| setup.id == spec.setup)
        .ok_or(SubmitError::SetupNotFound(spec.setup))?;
    let info = solver.info();
    if setup.setup.solver != info.id {
        return Err(JobError::WrongSolver {
            solver: info.name,
            setup: setup.setup.solver.clone(),
        });
    }
    let settings = check_supported(&model, spec.setup, &info)?;
    context.check()?;
    let input = SolverInput {
        project: &spec.project,
        model: &model,
        setup,
        settings: &settings,
    };
    Ok(solver.run(&input, context)?)
}
