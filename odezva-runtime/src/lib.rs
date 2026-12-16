//! The job service: queues jobs, runs them with the solvers and keeps their
//! results. See `book/src/design/project-model.md`, "Services".

pub mod api;
pub mod events;
pub mod jobs;
pub mod pool;
pub mod recording;
pub mod solvers;
pub mod worker;

use odezva_core::{APP_ID, data, expressions, waveform};
