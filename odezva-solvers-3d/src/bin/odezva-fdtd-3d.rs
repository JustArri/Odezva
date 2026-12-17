//! The `fdtd_3d` solver as a program: see `odezva_solver::serve`.

use odezva_solvers_3d::fdtd_3d::Fdtd3d;
use std::{process::ExitCode, sync::Arc};

fn main() -> ExitCode {
    odezva_solver::serve::main("odezva-fdtd-3d", vec![Arc::new(Fdtd3d)])
}
