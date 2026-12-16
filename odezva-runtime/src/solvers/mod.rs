//! Physical solvers. Each implements [`crate::jobs::solver::Solver`] for one
//! solver kind.

pub mod fdtd_1d;

use crate::jobs::solver::Solver;
use std::sync::Arc;

/// Every solver this build includes.
pub fn available() -> Vec<Arc<dyn Solver>> {
    vec![Arc::new(fdtd_1d::Fdtd1d), Arc::new(fdtd_1d::Fdfd1d)]
}
