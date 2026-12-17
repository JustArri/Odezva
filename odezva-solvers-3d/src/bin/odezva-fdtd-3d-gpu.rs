//! The `fdtd_3d_gpu` solver as a program: see `odezva_solver::serve`.

use odezva_solvers_3d::fdtd_3d::Fdtd3dGpu;
use std::{process::ExitCode, sync::Arc};

fn main() -> ExitCode {
    odezva_solver::serve::main("odezva-fdtd-3d-gpu", vec![Arc::new(Fdtd3dGpu)])
}
