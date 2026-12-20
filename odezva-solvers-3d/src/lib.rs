//! The 3D solvers: `fdtd_3d` in the time domain, on a rectilinear grid in
//! x, y and z. Each is a binary of its own; the job service runs them as
//! processes.

pub mod fdtd_3d;
pub mod fit;

use odezva_core::{data, expressions, waveform};
use odezva_solver::{jobs, recording};
