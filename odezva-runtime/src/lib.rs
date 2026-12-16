//! The job service: queues jobs, runs them with the solvers and keeps their
//! results. See `book/src/design/project-model.md`, "Services".

pub mod api;
pub mod events;
pub mod jobs;
pub mod pool;

use odezva_core::{APP_ID, data};
pub use odezva_solver::{files, recording, worker};
