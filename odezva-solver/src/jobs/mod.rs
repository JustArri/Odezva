//! The solver interface and combining runs, on top of the shared job types
//! of `odezva_core::jobs`.

pub use odezva_core::jobs::*;

pub mod combine;
pub mod solver;

// Other crates' tests get it with the `testing` feature.
#[cfg(any(test, feature = "testing"))]
pub mod test_solver;
