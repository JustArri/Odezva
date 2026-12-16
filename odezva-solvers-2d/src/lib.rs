//! The 2D solvers: `fdtd_2d` in the time domain, on the x–z plane with
//! nothing varying along y. Each is a binary of its own; the job service
//! runs them as processes.

pub mod fdtd_2d;

use odezva_core::{data, expressions, waveform};
use odezva_solver::{jobs, recording};
