//! What every solver program shares: the solver interface, recording of
//! outputs from fields, combining finished runs, and the JSON-lines protocol
//! a solver binary speaks with the job service over stdio. See
//! `book/src/design/solver-binaries.md`.

pub mod files;
pub mod gpu;
pub mod jobs;
pub mod recording;
pub mod serve;
pub mod worker;

pub use odezva_core;
use odezva_core::{data, expressions, waveform};
