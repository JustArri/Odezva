//! The job store, on top of the solver interface and job types of
//! `odezva_solver::jobs`.

pub use odezva_solver::jobs::*;

pub mod store;

#[cfg(test)]
mod tests;
