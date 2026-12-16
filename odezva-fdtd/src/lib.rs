//! What the FDTD solvers share, whatever their grid: materials as a solver
//! reads them, sampled for the mesh and the time step, the general update
//! of one point whose material varies, is dispersive or is nonlinear,
//! lumped elements and circuits on one E each, and the threads a run's
//! loops split over.

pub mod circuit;
pub mod diode;
pub mod elements;
pub mod medium;
pub mod point;
pub mod pool;

use odezva_core::{data, expressions};
use odezva_solver::jobs;
