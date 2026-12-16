//! What the FDTD solvers share, whatever their grid: materials as a solver
//! reads them, sampled for the mesh and the time step, and the general
//! update of one point whose material varies, is dispersive or is
//! nonlinear.

pub mod medium;
pub mod point;

use odezva_core::{data, expressions};
use odezva_solver::jobs;
