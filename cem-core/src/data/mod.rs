pub mod frequency;
pub mod project;

#[cfg(feature = "single-precision")]
pub type Float = f32;

#[cfg(not(feature = "single-precision"))]
pub type Float = f64;

#[cfg(feature = "single-precision")]
pub use core::f32::consts;

#[cfg(not(feature = "single-precision"))]
pub use core::f64::consts;
