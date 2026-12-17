//! The `fdtd_2d_gpu` solver as a program: see `odezva_solver::serve`.

use odezva_solvers_2d::fdtd_2d::Fdtd2dGpu;
use std::{process::ExitCode, sync::Arc};

fn main() -> ExitCode {
    odezva_solver::serve::main("odezva-fdtd-2d-gpu", vec![Arc::new(Fdtd2dGpu)])
}
