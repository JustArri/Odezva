pub mod api_error;
#[cfg(feature = "openapi")]
pub mod api_tags;
pub mod data;
pub mod expressions;
pub mod jobs;
pub mod project_files;
pub mod projects;
pub mod vector_fitting;
pub mod waveform;

/// Floating-point type used for all model and expression values.
pub type Real = f64;

pub const APP_ENV_NAME: &str = "ODEZVA";
pub const APP_NAME: &str = "Odezva";
pub const APP_ID: &str = "odezva";
