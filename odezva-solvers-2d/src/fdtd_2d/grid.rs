//! The 2D Yee grid: the shared axes ([`odezva_fdtd::grid`]) along x and
//! z, crossing in rectangular cells, laid out `px + sx · pz`.

pub(super) use odezva_fdtd::grid::{End, Line, LineSettings, Target, fixed_mesh_lines, mesh_lines};

/// The index of an array point: `px + sx · pz`.
#[derive(Debug, Clone, Copy)]
pub(super) struct Layout {
    pub sx: usize,
    pub sz: usize,
}

impl Layout {
    pub fn new(x: &Line, z: &Line) -> Self {
        Self {
            sx: x.len() + 1,
            sz: z.len() + 1,
        }
    }

    pub fn size(&self) -> usize {
        self.sx * self.sz
    }

    pub fn at(&self, px: usize, pz: usize) -> usize {
        px + self.sx * pz
    }
}
