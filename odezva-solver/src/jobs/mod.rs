//! The solver interface, combining runs and the test solver, on top of the
//! shared job types of `odezva_core::jobs`.

pub use odezva_core::jobs::*;

pub mod combine;
pub mod solver;
pub mod test_solver;
