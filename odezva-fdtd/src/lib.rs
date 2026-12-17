//! What the FDTD solvers share, whatever their grid: materials as a solver
//! reads them, sampled for the mesh and the time step, the general update
//! of one point whose material varies, is dispersive or is nonlinear,
//! lumped elements and circuits on one E each, the axes of rectilinear
//! grids, the threads a run's loops split over, and how runs stop.

pub mod bloch;
pub mod circuit;
pub mod diode;
pub mod elements;
pub mod grid;
pub mod medium;
pub mod plane;
pub mod point;
pub mod pool;
pub mod stop;

use odezva_core::{data, expressions};
use odezva_solver::jobs;
