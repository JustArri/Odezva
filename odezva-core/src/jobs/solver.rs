//! The solver interface and the worker side of a job.

use crate::{
    data::{
        capability::SolverKind,
        model::{Model, ModelSetup},
        project::Project,
    },
    expressions::{
        ExpressionId,
        runtime::{Coordinate, ExpressionRuntime, RuntimeBuildError},
    },
    jobs::{
        JobSpec, Phase, Progress, SubmitError,
        results::{Array, Results},
    },
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// What a solver gets: the snapshot's model, already checked for the setup,
/// and the snapshot itself for its expressions.
pub struct SolverInput<'a> {
    pub project: &'a Project,
    pub model: &'a Model,
    pub setup: &'a ModelSetup,
}

impl SolverInput<'_> {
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
    fn kind(&self) -> SolverKind;

    /// Solves each excitation the setup selects on its own and returns every
    /// output's results.
    fn run(
        &self,
        input: &SolverInput,
        context: &mut RunContext,
    ) -> Result<Results<Array>, SolverError>;
}

#[derive(Debug, thiserror::Error)]
pub enum JobError {
    #[error(transparent)]
    Submit(#[from] SubmitError),

    #[error("{} cannot run a setup for {}", .solver.name(), .setup.name())]
    WrongSolver {
        solver: SolverKind,
        setup: SolverKind,
    },

    #[error(transparent)]
    Solver(#[from] SolverError),
}

impl JobError {
    pub fn is_cancelled(&self) -> bool {
        matches!(self, JobError::Solver(SolverError::Cancelled))
    }
}

/// Runs a job: builds the snapshot's model, checks the setup again and hands
/// both to `solver`.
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
    if setup.setup.kind() != solver.kind() {
        return Err(JobError::WrongSolver {
            solver: solver.kind(),
            setup: setup.setup.kind(),
        });
    }
    context.check()?;
    let input = SolverInput {
        project: &spec.project,
        model: &model,
        setup,
    };
    Ok(solver.run(&input, context)?)
}
