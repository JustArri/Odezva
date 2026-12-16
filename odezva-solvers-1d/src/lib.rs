//! The 1D solvers: `fdtd_1d` in the time domain and `fdfd_1d` in the
//! frequency domain, sharing their grid, mesher and recording. Each is a
//! binary of its own; the job service runs them as processes.

pub mod fdtd_1d;

use odezva_core::{data, expressions, waveform};
use odezva_solver::{jobs, recording};
