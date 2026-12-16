//! The `fdtd_2d` solver as a program: see `odezva_solver::serve`.

use odezva_solvers_2d::fdtd_2d::Fdtd2d;
use std::{process::ExitCode, sync::Arc};

fn main() -> ExitCode {
    odezva_solver::serve::main("odezva-fdtd-2d", vec![Arc::new(Fdtd2d)])
}
