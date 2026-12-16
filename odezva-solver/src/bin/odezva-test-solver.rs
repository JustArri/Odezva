//! The test solvers as a program: no physics, placeholder results. For
//! developing the job service and clients only.

use clap::Args;
use odezva_solver::jobs::{
    solver::Solver,
    test_solver::{TestKind, TestSolver},
};
use std::{process::ExitCode, sync::Arc, time::Duration};

#[derive(Args, Debug)]
struct Options {
    /// Milliseconds to sleep per step (10 steps per excitation), to watch
    /// progress and cancellation.
    #[arg(long, global = true, default_value_t = 0)]
    step_ms: u64,
}

fn main() -> ExitCode {
    odezva_solver::serve::main_with("odezva-test-solver", |options: &Options| {
        let delay = Duration::from_millis(options.step_ms);
        TestKind::ALL
            .into_iter()
            .map(|kind| Arc::new(TestSolver::new(kind).with_step_delay(delay)) as Arc<dyn Solver>)
            .collect()
    })
}
