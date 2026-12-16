//! Materials as the solver sees them: the shared FDTD's, sampled over z.

pub(super) use odezva_fdtd::medium::{
    C_0, EPS_0, MU_0, Material, Materials, Medium, Property, SPACE_SAMPLES, Term,
};
