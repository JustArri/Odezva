//! The `fdfd_1d` solver as a program: see `odezva_solver::serve`.

use odezva_solvers_1d::fdtd_1d::Fdfd1d;
use std::{process::ExitCode, sync::Arc};

fn main() -> ExitCode {
    odezva_solver::serve::main("odezva-fdfd-1d", vec![Arc::new(Fdfd1d)])
}
