//! The fields of a run and their leapfrog update.
//!
//! Arrays are flat, `px + sx · pz` as [`super::grid`] lays them out, and
//! the update is plain loops over index ranges: rows are split among
//! threads, each writing only its own rows of the components it updates.
//! The CPML then corrects the points inside the PML. A system a run does
//! not need keeps empty arrays and costs nothing.

use super::{
    general::General,
    space::{Component, Lattice, Space, System, span},
    walls::WallState,
};
use odezva_fdtd::pool::Pool;
use std::sync::Mutex;

/// The fields of both systems, and the CPML's auxiliary terms.
#[derive(Debug, Clone, Default)]
pub(super) struct Fields {
    pub te: bool,
    pub tm: bool,
    /// Whether periodic axes wrap here; a Bloch run wraps both parts
    /// together instead.
    pub wraps: bool,
    pub ey: Vec<f64>,
    pub hx: Vec<f64>,
    pub hz: Vec<f64>,
    pub hy: Vec<f64>,
    pub ex: Vec<f64>,
    pub ez: Vec<f64>,
    /// ψ of each derivative in the PML: the field and the axis of the
    /// derivative.
    psi_eyx: Vec<f64>,
    psi_eyz: Vec<f64>,
    psi_hxz: Vec<f64>,
    psi_hzx: Vec<f64>,
    psi_exz: Vec<f64>,
    psi_ezx: Vec<f64>,
    psi_hyx: Vec<f64>,
    psi_hyz: Vec<f64>,
}

/// Stretches of rows per thread.
const TASKS_PER_THREAD: usize = 8;

/// Grids smaller than this step on one thread, whatever the setting:
/// handing out the work costs more.
const THREADED_POINTS: usize = 4_000;

impl Fields {
    pub fn new(space: &Space, te: bool, tm: bool) -> Self {
        let size = space.layout.size();
        let zeros = |used: bool| if used { vec![0.0; size] } else { Vec::new() };
        Self {
            te,
            tm,
            wraps: true,
            ey: zeros(te),
            hx: zeros(te),
            hz: zeros(te),
            hy: zeros(tm),
            ex: zeros(tm),
            ez: zeros(tm),
            psi_eyx: zeros(te),
            psi_eyz: zeros(te),
            psi_hxz: zeros(te),
            psi_hzx: zeros(te),
            psi_exz: zeros(tm),
            psi_ezx: zeros(tm),
            psi_hyx: zeros(tm),
            psi_hyz: zeros(tm),
        }
    }

    pub fn has(&self, system: System) -> bool {
        match system {
            System::Te => self.te,
            System::Tm => self.tm,
        }
    }

    pub fn component(&self, component: Component) -> &[f64] {
        match component {
            Component::Ex => &self.ex,
            Component::Ey => &self.ey,
            Component::Ez => &self.ez,
            Component::Hx => &self.hx,
            Component::Hy => &self.hy,
            Component::Hz => &self.hz,
        }
    }

    pub fn component_mut(&mut self, component: Component) -> &mut Vec<f64> {
        match component {
            Component::Ex => &mut self.ex,
            Component::Ey => &mut self.ey,
            Component::Ez => &mut self.ez,
            Component::Hx => &mut self.hx,
            Component::Hy => &mut self.hy,
            Component::Hz => &mut self.hz,
        }
    }

    /// H from t − dt/2 to t + dt/2, from E at t; conductors' walls, then
    /// `general`'s points, last.
    pub fn step_h(
        &mut self,
        space: &Space,
        general: &mut General,
        walls: &mut WallState,
    ) -> Result<(), String> {
        general.keep(space, self, false);
        space.walls.keep(walls, self);
        let (nx, nz) = (space.x.len(), space.z.len());
        let sx = space.layout.sx;
        let rows = 1..nz + 1;
        let threads = threads(space);
        let (te, tm) = (self.te, self.tm);
        let (ey, ex, ez) = (&self.ey, &self.ex, &self.ez);
        let hx_seen = space.seen(Component::Hx);
        let hz_seen = space.seen(Component::Hz);
        let hy_seen = space.seen(Component::Hy);
        let (ixc, izc) = (&space.ixc, &space.izc);
        let mut outputs: Vec<&mut Vec<f64>> = Vec::new();
        if te {
            outputs.push(&mut self.hx);
            outputs.push(&mut self.hz);
        }
        if tm {
            outputs.push(&mut self.hy);
        }
        in_rows(&space.pool, outputs, sx, rows, threads, |q, row| {
            let mut row = row.into_iter();
            if te {
                let hx = row.next().expect("Hₓ's row");
                let hz = row.next().expect("H_z's row");
                // Hₓ sits on z cells, H_z on z nodes.
                if q < nz {
                    let izc = izc[q];
                    for p in span(Lattice::Node, nx) {
                        let i = p + sx * q;
                        hx[p] = hx_seen.a[i] * hx[p] + hx_seen.b[i] * (ey[i + sx] - ey[i]) * izc;
                    }
                }
                for p in span(Lattice::Cell, nx) {
                    let i = p + sx * q;
                    hz[p] = hz_seen.a[i] * hz[p] - hz_seen.b[i] * (ey[i + 1] - ey[i]) * ixc[p];
                }
            }
            if tm && q < nz {
                let hy = row.next().expect("Hᵧ's row");
                let izc = izc[q];
                for p in span(Lattice::Cell, nx) {
                    let i = p + sx * q;
                    let curl = -(ex[i + sx] - ex[i]) * izc + (ez[i + 1] - ez[i]) * ixc[p];
                    hy[p] = hy_seen.a[i] * hy[p] + hy_seen.b[i] * curl;
                }
            }
        });
        self.pml_h(space);
        space.walls.apply(walls, self);
        general.step_h(space, self)
    }

    /// E from t to t + dt, from H at t + dt/2; `general`'s points last.
    pub fn step_e(&mut self, space: &Space, general: &mut General) -> Result<(), String> {
        if self.wraps {
            self.wrap_h(space);
        }
        general.keep(space, self, true);
        let (nx, nz) = (space.x.len(), space.z.len());
        let sx = space.layout.sx;
        let rows = 1..nz + 1;
        let threads = threads(space);
        let (te, tm) = (self.te, self.tm);
        let (hx, hz, hy) = (&self.hx, &self.hz, &self.hy);
        let ey_seen = space.seen(Component::Ey);
        let ex_seen = space.seen(Component::Ex);
        let ez_seen = space.seen(Component::Ez);
        let (ixn, izn) = (&space.ixn, &space.izn);
        let mut outputs: Vec<&mut Vec<f64>> = Vec::new();
        if te {
            outputs.push(&mut self.ey);
        }
        if tm {
            outputs.push(&mut self.ex);
            outputs.push(&mut self.ez);
        }
        in_rows(&space.pool, outputs, sx, rows, threads, |q, row| {
            let mut row = row.into_iter();
            let izn = izn[q];
            if te {
                let ey = row.next().expect("Eᵧ's row");
                for p in span(Lattice::Node, nx) {
                    let i = p + sx * q;
                    let curl = (hx[i] - hx[i - sx]) * izn - (hz[i] - hz[i - 1]) * ixn[p];
                    ey[p] = ey_seen.a[i] * ey[p] + ey_seen.b[i] * curl;
                }
            }
            if tm {
                let ex = row.next().expect("Eₓ's row");
                let ez = row.next().expect("E_z's row");
                for p in span(Lattice::Cell, nx) {
                    let i = p + sx * q;
                    ex[p] = ex_seen.a[i] * ex[p] - ex_seen.b[i] * (hy[i] - hy[i - sx]) * izn;
                }
                // E_z sits on z cells.
                if q < nz {
                    for p in span(Lattice::Node, nx) {
                        let i = p + sx * q;
                        ez[p] = ez_seen.a[i] * ez[p] + ez_seen.b[i] * (hy[i] - hy[i - 1]) * ixn[p];
                    }
                }
            }
        });
        self.pml_e(space);
        general.step_e(space, self)?;
        if self.wraps {
            self.wrap_e(space);
        }
        Ok(())
    }

    /// The CPML's correction of H inside the PML.
    fn pml_h(&mut self, space: &Space) {
        let (nx, nz) = (space.x.len(), space.z.len());
        let sx = space.layout.sx;
        let (pml_x, pml_z) = (&space.pml_x, &space.pml_z);
        let (ixc, izc) = (&space.ixc, &space.izc);
        if self.te {
            let db_x = &space.seen(Component::Hz).b;
            for &p in &pml_x.cells {
                let (b, a) = (pml_x.cell_b[p], pml_x.cell_a[p]);
                for q in span(Lattice::Node, nz) {
                    let i = p + sx * q;
                    let derivative = (self.ey[i + 1] - self.ey[i]) * ixc[p];
                    self.psi_hzx[i] = b * self.psi_hzx[i] + a * derivative;
                    self.hz[i] -= db_x[i] * self.psi_hzx[i];
                }
            }
            let db_z = &space.seen(Component::Hx).b;
            for &q in &pml_z.cells {
                let (b, a) = (pml_z.cell_b[q], pml_z.cell_a[q]);
                for p in span(Lattice::Node, nx) {
                    let i = p + sx * q;
                    let derivative = (self.ey[i + sx] - self.ey[i]) * izc[q];
                    self.psi_hxz[i] = b * self.psi_hxz[i] + a * derivative;
                    self.hx[i] += db_z[i] * self.psi_hxz[i];
                }
            }
        }
        if self.tm {
            let db = &space.seen(Component::Hy).b;
            for &p in &pml_x.cells {
                let (b, a) = (pml_x.cell_b[p], pml_x.cell_a[p]);
                for q in span(Lattice::Cell, nz) {
                    let i = p + sx * q;
                    let derivative = (self.ez[i + 1] - self.ez[i]) * ixc[p];
                    self.psi_hyx[i] = b * self.psi_hyx[i] + a * derivative;
                    self.hy[i] += db[i] * self.psi_hyx[i];
                }
            }
            for &q in &pml_z.cells {
                let (b, a) = (pml_z.cell_b[q], pml_z.cell_a[q]);
                for p in span(Lattice::Cell, nx) {
                    let i = p + sx * q;
                    let derivative = (self.ex[i + sx] - self.ex[i]) * izc[q];
                    self.psi_hyz[i] = b * self.psi_hyz[i] + a * derivative;
                    self.hy[i] -= db[i] * self.psi_hyz[i];
                }
            }
        }
    }

    /// The CPML's correction of E inside the PML.
    fn pml_e(&mut self, space: &Space) {
        let (nx, nz) = (space.x.len(), space.z.len());
        let sx = space.layout.sx;
        let (pml_x, pml_z) = (&space.pml_x, &space.pml_z);
        let (ixn, izn) = (&space.ixn, &space.izn);
        if self.te {
            let cb = &space.seen(Component::Ey).b;
            for &p in &pml_x.nodes {
                let (b, a) = (pml_x.node_b[p], pml_x.node_a[p]);
                for q in span(Lattice::Node, nz) {
                    let i = p + sx * q;
                    let derivative = (self.hz[i] - self.hz[i - 1]) * ixn[p];
                    self.psi_eyx[i] = b * self.psi_eyx[i] + a * derivative;
                    self.ey[i] -= cb[i] * self.psi_eyx[i];
                }
            }
            for &q in &pml_z.nodes {
                let (b, a) = (pml_z.node_b[q], pml_z.node_a[q]);
                for p in span(Lattice::Node, nx) {
                    let i = p + sx * q;
                    let derivative = (self.hx[i] - self.hx[i - sx]) * izn[q];
                    self.psi_eyz[i] = b * self.psi_eyz[i] + a * derivative;
                    self.ey[i] += cb[i] * self.psi_eyz[i];
                }
            }
        }
        if self.tm {
            let cb_z = &space.seen(Component::Ez).b;
            for &p in &pml_x.nodes {
                let (b, a) = (pml_x.node_b[p], pml_x.node_a[p]);
                for q in span(Lattice::Cell, nz) {
                    let i = p + sx * q;
                    let derivative = (self.hy[i] - self.hy[i - 1]) * ixn[p];
                    self.psi_ezx[i] = b * self.psi_ezx[i] + a * derivative;
                    self.ez[i] += cb_z[i] * self.psi_ezx[i];
                }
            }
            let cb_x = &space.seen(Component::Ex).b;
            for &q in &pml_z.nodes {
                let (b, a) = (pml_z.node_b[q], pml_z.node_a[q]);
                for p in span(Lattice::Cell, nx) {
                    let i = p + sx * q;
                    let derivative = (self.hy[i] - self.hy[i - sx]) * izn[q];
                    self.psi_exz[i] = b * self.psi_exz[i] + a * derivative;
                    self.ex[i] -= cb_x[i] * self.psi_exz[i];
                }
            }
        }
    }

    /// Ghost cells of periodic axes take the wrapped H before E steps.
    fn wrap_h(&mut self, space: &Space) {
        let (nx, nz) = (space.x.len(), space.z.len());
        let layout = space.layout;
        if space.x.periodic() {
            for h in [&mut self.hz, &mut self.hy] {
                if h.is_empty() {
                    continue;
                }
                for q in 0..layout.sz {
                    h[layout.at(0, q)] = h[layout.at(nx - 1, q)];
                    h[layout.at(nx, q)] = h[layout.at(1, q)];
                }
            }
        }
        if space.z.periodic() {
            for h in [&mut self.hx, &mut self.hy] {
                if h.is_empty() {
                    continue;
                }
                for p in 0..layout.sx {
                    h[layout.at(p, 0)] = h[layout.at(p, nz - 1)];
                    h[layout.at(p, nz)] = h[layout.at(p, 1)];
                }
            }
        }
    }

    /// The last node of a periodic axis is the first.
    fn wrap_e(&mut self, space: &Space) {
        let (nx, nz) = (space.x.len(), space.z.len());
        let layout = space.layout;
        if space.x.periodic() {
            for e in [&mut self.ey, &mut self.ez] {
                if e.is_empty() {
                    continue;
                }
                for q in 0..layout.sz {
                    e[layout.at(nx, q)] = e[layout.at(1, q)];
                }
            }
        }
        if space.z.periodic() {
            for e in [&mut self.ey, &mut self.ex] {
                if e.is_empty() {
                    continue;
                }
                for p in 0..layout.sx {
                    e[layout.at(p, nz)] = e[layout.at(p, 1)];
                }
            }
        }
    }

    /// The electromagnetic energy in the extent per unit length along y,
    /// J/m, with H half a step from E: general points with their values as
    /// they are now, and the energy of nonlinear ones.
    pub fn energy(&self, space: &Space, general: &General) -> f64 {
        let mut total = 0.0;
        for component in Component::ALL {
            let values = self.component(component);
            if values.is_empty() {
                continue;
            }
            let (lx, lz) = component.lattice();
            let wx = Space::weights(&space.x, lx);
            let wz = Space::weights(&space.z, lz);
            let seen = space.seen(component);
            let mut sum = 0.0;
            let mut nonlinear = 0.0;
            for q in span(lz, space.z.len()) {
                if wz[q] == 0.0 {
                    continue;
                }
                for p in span(lx, space.x.len()) {
                    let i = space.layout.at(p, q);
                    let value = values[i];
                    let area = wx[p] * wz[q];
                    let absolute = match general.at(component, i) {
                        Some(point) => {
                            nonlinear += point.nonlinear_energy(value) * area;
                            point.vacuum * point.relative
                        }
                        None => seen.value[i],
                    };
                    sum += absolute * value * value * area;
                }
            }
            total += sum / 2.0 + nonlinear;
        }
        total
    }
}

pub(super) fn threads(space: &Space) -> usize {
    if space.points() < THREADED_POINTS {
        1
    } else {
        space.pool.threads()
    }
}

/// Runs `update` for every row q in `rows`, with each output's row q
/// (indexed by p), splitting the rows among `threads` of `pool`.
fn in_rows<F>(
    pool: &Pool,
    outputs: Vec<&mut Vec<f64>>,
    sx: usize,
    rows: std::ops::Range<usize>,
    threads: usize,
    update: F,
) where
    F: Fn(usize, Vec<&mut [f64]>) + Sync,
{
    if outputs.is_empty() {
        return;
    }
    let count = rows.len();
    // Several stretches per thread, taken as threads free up: cores differ
    // in speed, and equal shares would wait for the slowest.
    let tasks = match threads {
        0 | 1 => 1,
        threads => (threads * TASKS_PER_THREAD).clamp(1, count.max(1)),
    };
    // Each output from its first row, cut into one stretch per task.
    let mut stretches: Vec<Vec<&mut [f64]>> = (0..tasks).map(|_| Vec::new()).collect();
    let starts: Vec<usize> = (0..tasks).map(|k| rows.start + k * count / tasks).collect();
    for output in outputs {
        let mut rest = &mut output[rows.start * sx..rows.end * sx];
        for k in 0..tasks {
            let end = rows.start + (k + 1) * count / tasks;
            let (head, tail) = rest.split_at_mut((end - starts[k]) * sx);
            stretches[k].push(head);
            rest = tail;
        }
    }
    let run = |start: usize, stretch: Vec<&mut [f64]>| {
        let length = stretch.first().map_or(0, |rows| rows.len() / sx);
        let mut rows: Vec<std::slice::ChunksMut<'_, f64>> = stretch
            .into_iter()
            .map(|rows| rows.chunks_mut(sx))
            .collect();
        for q in start..start + length {
            let row: Vec<&mut [f64]> = rows
                .iter_mut()
                .map(|chunks| chunks.next().expect("a row per q"))
                .collect();
            update(q, row);
        }
    };
    if tasks == 1 {
        let stretch = stretches.pop().expect("one stretch");
        run(starts[0], stretch);
        return;
    }
    // Each task takes its own stretch once.
    let stretches: Vec<Mutex<Option<Vec<&mut [f64]>>>> =
        stretches.into_iter().map(|s| Mutex::new(Some(s))).collect();
    pool.run(tasks, &|k| {
        let stretch = stretches[k]
            .lock()
            .expect("a stretch")
            .take()
            .expect("a stretch per task");
        run(starts[k], stretch);
    });
}
