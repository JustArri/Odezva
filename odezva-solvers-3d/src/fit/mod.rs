//! An experiment: the finite integration technique (FIT) on a hexahedral
//! mesh with multilevel subgridding, after CST MWS's transient solver. See
//! `book/src/design/fit-subgridding.md`.
//!
//! A base grid, graded as `fdtd_3d`'s, holds boxes refined by an integer
//! ratio, nested to any depth. Fine edges on a box's surface hang: their
//! voltages are interpolated from the coarse edges there, so the discrete
//! curl is the fine one times that interpolation, and the scheme is the
//! leapfrog of a symmetric system: it keeps its energy and stays stable at
//! any interface, whatever the materials across it.

pub mod bench;
pub mod lts;
pub mod mesh;
pub mod scene;
pub mod system;

#[cfg(test)]
mod tests;

pub use mesh::{Block, Mesh, MeshSettings};
pub use scene::{Fill, Object, Scene, Shape};
pub use system::{Drive, Record, Run, System};

/// The speed of light in vacuum, m/s.
pub const C0: f64 = 299_792_458.0;
pub const MU0: f64 = 1.256_637_062_12e-6;
pub const EPS0: f64 = 1.0 / (MU0 * C0 * C0);
