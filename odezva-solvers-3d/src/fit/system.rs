//! The discrete system on a mesh of nested blocks:
//!
//! ```text
//! b ← b − Δt C e                        Faraday, on faces
//! (M_ε/Δt + M_σ/2) e⁺ = (M_ε/Δt − M_σ/2) e + Cᵀ M_ν b − i   Ampère, on edges
//! ```
//!
//! e are edge voltages, b face fluxes. C is the fine blocks' curl
//! (each face's circulation) times the interpolation P of hanging edges
//! from their parents' edges, so Cᵀ is the matching adjoint: M_ε and M_ν
//! are diagonal and positive, so the leapfrog conserves a discrete energy
//! and is stable for Δt below 2/√λ_max of M_ε⁻¹ Cᵀ M_ν C, which a power
//! iteration finds.
//!
//! Masses come from volumes: each cell gives a quarter of itself to each of
//! its four edges along an axis and half to each of its two faces across
//! one. A hanging edge's mass is lumped onto the coarse edges it is
//! interpolated from, keeping the energy of a uniform field; a fine face on
//! a box's surface takes half its fine cell and its share of the coarse
//! cell outside, whose own face there is dropped.

use super::{
    EPS0, MU0,
    mesh::{Block, Mesh},
    scene::Scene,
};
use std::{
    sync::Barrier,
    time::{Duration, Instant},
};

const NONE: u32 = u32::MAX;
const HANG: u32 = u32::MAX - 1;

pub struct System {
    pub dofs: usize,
    pub faces: usize,
    pub cells: usize,
    pub dof_axis: Vec<u8>,
    pub dof_center: Vec<[f64; 3]>,
    pub dof_length: Vec<f64>,
    pub m_eps: Vec<f64>,
    pub m_sigma: Vec<f64>,
    pub m_nu: Vec<f64>,
    pub(crate) c_ptr: Vec<u32>,
    pub(crate) c_idx: Vec<u32>,
    pub(crate) c_val: Vec<f64>,
}

/// Per block: whether each cell is refined, and its medium.
struct Cells {
    covered: Vec<bool>,
    eps: Vec<f64>,
    sigma: Vec<f64>,
}

fn cell_index(block: &Block, c: [usize; 3]) -> usize {
    c[0] + block.cells(0) * (c[1] + block.cells(1) * c[2])
}

fn cell_volume(block: &Block, c: [usize; 3]) -> f64 {
    (0..3).map(|a| block.step(a, c[a])).product()
}

/// The dimensions of the array of edges along `axis`: cells along it,
/// nodes across.
fn edge_dims(block: &Block, axis: usize) -> [usize; 3] {
    std::array::from_fn(|a| block.cells(a) + usize::from(a != axis))
}

fn edge_index(dims: [usize; 3], i: [usize; 3]) -> usize {
    i[0] + dims[0] * (i[1] + dims[1] * i[2])
}

/// The cells around an edge, in range of the block.
fn edge_cells(block: &Block, axis: usize, i: [usize; 3]) -> impl Iterator<Item = [usize; 3]> + '_ {
    let (t1, t2) = ((axis + 1) % 3, (axis + 2) % 3);
    (0..4).filter_map(move |k| {
        let mut c = i;
        for (bit, t) in [(1, t1), (2, t2)] {
            if k & bit == 0 {
                c[t] = c[t].checked_sub(1)?;
            }
            if c[t] >= block.cells(t) {
                return None;
            }
        }
        Some(c)
    })
}

impl System {
    pub fn build(mesh: &Mesh, scene: &Scene) -> Self {
        let blocks = &mesh.blocks;
        let cells: Vec<Cells> = blocks
            .iter()
            .map(|block| sample(mesh, block, scene))
            .collect();
        let on_wall =
            |p: f64, a: usize| (p - mesh.min[a]).abs() < 1e-12 || (p - mesh.max[a]).abs() < 1e-12;

        // Each edge's role: a voltage of its own, hanging, or none.
        let mut dof_axis = Vec::new();
        let mut dof_center = Vec::new();
        let mut dof_length = Vec::new();
        let mut edges: Vec<[Vec<u32>; 3]> = Vec::with_capacity(blocks.len());
        for (b, block) in blocks.iter().enumerate() {
            let mut roles: [Vec<u32>; 3] = Default::default();
            for axis in 0..3 {
                let dims = edge_dims(block, axis);
                let mut role = vec![NONE; dims.iter().product()];
                let (t1, t2) = ((axis + 1) % 3, (axis + 2) % 3);
                for k in 0..dims[2] {
                    for j in 0..dims[1] {
                        for i in 0..dims[0] {
                            let idx = [i, j, k];
                            let present = edge_cells(block, axis, idx)
                                .any(|c| !cells[b].covered[cell_index(block, c)]);
                            if !present {
                                continue;
                            }
                            let mut center = [0.0; 3];
                            for a in 0..3 {
                                center[a] = if a == axis {
                                    (block.lines[a][idx[a]] + block.lines[a][idx[a] + 1]) / 2.0
                                } else {
                                    block.lines[a][idx[a]]
                                };
                            }
                            if on_wall(center[t1], t1) || on_wall(center[t2], t2) {
                                continue;
                            }
                            let boundary = |t: usize| idx[t] == 0 || idx[t] == block.cells(t);
                            let hanging = block.parent.is_some() && (boundary(t1) || boundary(t2));
                            if scene.pec(center) {
                                continue;
                            }
                            role[edge_index(dims, idx)] = if hanging {
                                HANG
                            } else {
                                dof_axis.push(axis as u8);
                                dof_center.push(center);
                                dof_length.push(block.step(axis, idx[axis]));
                                (dof_axis.len() - 1) as u32
                            };
                        }
                    }
                }
                roles[axis] = role;
            }
            edges.push(roles);
        }
        let dofs = dof_axis.len();

        // An edge as a combination of voltages.
        let resolve = |b: usize, axis: usize, idx: [usize; 3]| -> Vec<(u32, f64)> {
            let mut out = Vec::new();
            resolve_edge(blocks, &edges, b, axis, idx, 1.0, &mut out);
            out
        };

        // Edge masses, hanging ones lumped onto their sources.
        let mut m_eps = vec![0.0; dofs];
        let mut m_sigma = vec![0.0; dofs];
        for (b, block) in blocks.iter().enumerate() {
            for axis in 0..3 {
                let dims = edge_dims(block, axis);
                for k in 0..dims[2] {
                    for j in 0..dims[1] {
                        for i in 0..dims[0] {
                            let idx = [i, j, k];
                            let role = edges[b][axis][edge_index(dims, idx)];
                            if role == NONE {
                                continue;
                            }
                            let length = block.step(axis, idx[axis]);
                            let (mut eps, mut sigma) = (0.0, 0.0);
                            for c in edge_cells(block, axis, idx) {
                                let n = cell_index(block, c);
                                if cells[b].covered[n] {
                                    continue;
                                }
                                let share = cell_volume(block, c) / 4.0 / (length * length);
                                eps += cells[b].eps[n] * share;
                                sigma += cells[b].sigma[n] * share;
                            }
                            if role == HANG {
                                let sources = resolve(b, axis, idx);
                                let total: f64 = sources.iter().map(|s| s.1).sum();
                                for (dof, coef) in sources {
                                    m_eps[dof as usize] += eps * coef * total;
                                    m_sigma[dof as usize] += sigma * coef * total;
                                }
                            } else {
                                m_eps[role as usize] += eps;
                                m_sigma[role as usize] += sigma;
                            }
                        }
                    }
                }
            }
        }

        // Faces: their masses and circulations.
        let mut m_nu = Vec::new();
        let mut c_ptr = vec![0u32];
        let mut c_idx = Vec::new();
        let mut c_val = Vec::new();
        let mut row: Vec<(u32, f64)> = Vec::new();
        for (b, block) in blocks.iter().enumerate() {
            for a in 0..3 {
                let (t1, t2) = ((a + 1) % 3, (a + 2) % 3);
                let dims: [usize; 3] =
                    std::array::from_fn(|x| block.cells(x) + usize::from(x == a));
                for k in 0..dims[2] {
                    for j in 0..dims[1] {
                        for i in 0..dims[0] {
                            let idx = [i, j, k];
                            let area = block.step(t1, idx[t1]) * block.step(t2, idx[t2]);
                            if on_wall(block.lines[a][idx[a]], a) {
                                continue;
                            }
                            let mut volume = 0.0;
                            let mut dropped = false;
                            for side in [false, true] {
                                let mut c = idx;
                                let inside = if side {
                                    idx[a] < block.cells(a)
                                } else {
                                    match idx[a].checked_sub(1) {
                                        Some(below) => {
                                            c[a] = below;
                                            true
                                        }
                                        None => false,
                                    }
                                };
                                if inside {
                                    let n = cell_index(block, c);
                                    if cells[b].covered[n] {
                                        dropped = true;
                                    } else {
                                        volume += cell_volume(block, c) / 2.0;
                                    }
                                } else {
                                    // A box's surface: the parent's cell outside.
                                    let parent = &blocks[block.parent.expect("not on a wall")];
                                    let mut pc = [0; 3];
                                    for x in 0..3 {
                                        pc[x] = if x == a {
                                            if side {
                                                block.origin[x] + block.extent[x]
                                            } else {
                                                block.origin[x] - 1
                                            }
                                        } else {
                                            block.origin[x] + idx[x] / block.ratio[x]
                                        };
                                    }
                                    let parent_area =
                                        parent.step(t1, pc[t1]) * parent.step(t2, pc[t2]);
                                    volume += cell_volume(parent, pc) / 2.0 * area / parent_area;
                                }
                            }
                            if dropped {
                                continue;
                            }
                            row.clear();
                            let mut edge = |axis: usize, at: [usize; 3], sign: f64| {
                                let dims = edge_dims(block, axis);
                                match edges[b][axis][edge_index(dims, at)] {
                                    NONE => {}
                                    HANG => {
                                        for (dof, coef) in resolve(b, axis, at) {
                                            row.push((dof, sign * coef));
                                        }
                                    }
                                    dof => row.push((dof, sign)),
                                }
                            };
                            let mut at = idx;
                            edge(t1, at, 1.0);
                            at[t1] += 1;
                            edge(t2, at, 1.0);
                            at = idx;
                            at[t2] += 1;
                            edge(t1, at, -1.0);
                            edge(t2, idx, -1.0);
                            row.sort_by_key(|entry| entry.0);
                            row.dedup_by(|later, kept| {
                                if later.0 == kept.0 {
                                    kept.1 += later.1;
                                    true
                                } else {
                                    false
                                }
                            });
                            row.retain(|entry| entry.1.abs() > 1e-14);
                            if row.is_empty() {
                                continue;
                            }
                            for &(dof, value) in &row {
                                c_idx.push(dof);
                                c_val.push(value);
                            }
                            c_ptr.push(c_idx.len() as u32);
                            m_nu.push(volume / MU0 / (area * area));
                        }
                    }
                }
            }
        }
        Self {
            dofs,
            faces: m_nu.len(),
            cells: mesh.active_cells(),
            dof_axis,
            dof_center,
            dof_length,
            m_eps,
            m_sigma,
            m_nu,
            c_ptr,
            c_idx,
            c_val,
        }
    }

    /// y = C x.
    fn curl(&self, x: &[f64], y: &mut [f64]) {
        for (f, out) in y.iter_mut().enumerate() {
            let range = self.c_ptr[f] as usize..self.c_ptr[f + 1] as usize;
            *out = range
                .map(|k| self.c_val[k] * x[self.c_idx[k] as usize])
                .sum();
        }
    }

    /// x += Cᵀ (w ∘ y).
    fn curl_adjoint(&self, y: &[f64], w: &[f64], x: &mut [f64]) {
        for f in 0..self.faces {
            let value = y[f] * w[f];
            for k in self.c_ptr[f] as usize..self.c_ptr[f + 1] as usize {
                x[self.c_idx[k] as usize] += self.c_val[k] * value;
            }
        }
    }

    /// The largest eigenvalue of M_ε⁻¹ Cᵀ M_ν C, by power iteration.
    pub fn largest_eigenvalue(&self, iterations: usize) -> f64 {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut x: Vec<f64> = (0..self.dofs)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                (seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5
            })
            .collect();
        let mut y = vec![0.0; self.faces];
        let mut z = vec![0.0; self.dofs];
        let mut lambda = 0.0;
        for _ in 0..iterations {
            self.curl(&x, &mut y);
            z.fill(0.0);
            self.curl_adjoint(&y, &self.m_nu, &mut z);
            let (mut top, mut bottom) = (0.0, 0.0);
            for j in 0..self.dofs {
                top += x[j] * z[j];
                bottom += x[j] * self.m_eps[j] * x[j];
                z[j] /= self.m_eps[j];
            }
            lambda = top / bottom;
            let norm = z
                .iter()
                .zip(&self.m_eps)
                .map(|(v, m)| v * v * m)
                .sum::<f64>()
                .sqrt();
            for (xj, zj) in x.iter_mut().zip(&z) {
                *xj = zj / norm;
            }
        }
        lambda
    }

    /// A stable time step: 0.95 of the limit, the eigenvalue taken 2 %
    /// above the power iteration's, which approaches it from below.
    pub fn time_step(&self) -> f64 {
        let lambda = self.largest_eigenvalue(400);
        0.95 * 2.0 / (lambda * 1.02).sqrt()
    }

    /// The voltage along `axis` nearest `point`.
    pub fn nearest(&self, axis: usize, point: [f64; 3]) -> usize {
        (0..self.dofs)
            .filter(|&j| self.dof_axis[j] as usize == axis)
            .min_by(|&i, &j| {
                let d = |k: usize| {
                    (0..3)
                        .map(|a| (self.dof_center[k][a] - point[a]).powi(2))
                        .sum::<f64>()
                };
                d(i).total_cmp(&d(j))
            })
            .expect("the mesh has edges along every axis")
    }

    pub fn nonzeros(&self) -> usize {
        self.c_idx.len()
    }
}

/// Adds the voltages an edge is, times `scale`, to `out`.
fn resolve_edge(
    blocks: &[Block],
    edges: &[[Vec<u32>; 3]],
    b: usize,
    axis: usize,
    idx: [usize; 3],
    scale: f64,
    out: &mut Vec<(u32, f64)>,
) {
    let block = &blocks[b];
    match edges[b][axis][edge_index(edge_dims(block, axis), idx)] {
        NONE => return,
        HANG => {}
        dof => {
            out.push((dof, scale));
            return;
        }
    }
    let p = block.parent.expect("a hanging edge has a parent");
    let parent = &blocks[p];
    let r = block.ratio;
    let mut along = [0; 3];
    along[axis] = block.origin[axis] + idx[axis] / r[axis];
    let fraction = block.step(axis, idx[axis]) / parent.step(axis, along[axis]);
    let (t1, t2) = ((axis + 1) % 3, (axis + 2) % 3);
    let weights = |t: usize| -> [(usize, f64); 2] {
        let (q, rem) = (idx[t] / r[t], idx[t] % r[t]);
        let node = block.origin[t] + q;
        if rem == 0 {
            [(node, 1.0), (node, 0.0)]
        } else {
            let x = block.lines[t][idx[t]];
            let (x0, x1) = (parent.lines[t][node], parent.lines[t][node + 1]);
            let s = (x - x0) / (x1 - x0);
            [(node, 1.0 - s), (node + 1, s)]
        }
    };
    for (n1, w1) in weights(t1) {
        for (n2, w2) in weights(t2) {
            let w = w1 * w2;
            if w == 0.0 {
                continue;
            }
            let mut at = along;
            at[t1] = n1;
            at[t2] = n2;
            resolve_edge(blocks, edges, p, axis, at, scale * fraction * w, out);
        }
    }
}

fn sample(mesh: &Mesh, block: &Block, scene: &Scene) -> Cells {
    let count = block.cell_count();
    let mut covered = vec![false; count];
    for &child in &block.children {
        let child = &mesh.blocks[child];
        for k in 0..child.extent[2] {
            for j in 0..child.extent[1] {
                for i in 0..child.extent[0] {
                    let c = [
                        child.origin[0] + i,
                        child.origin[1] + j,
                        child.origin[2] + k,
                    ];
                    covered[cell_index(block, c)] = true;
                }
            }
        }
    }
    let mut eps = vec![EPS0; count];
    let mut sigma = vec![0.0; count];
    for k in 0..block.cells(2) {
        for j in 0..block.cells(1) {
            for i in 0..block.cells(0) {
                let c = [i, j, k];
                let n = cell_index(block, c);
                if covered[n] {
                    continue;
                }
                let (mut e, mut s) = (0.0, 0.0);
                for corner in 0..8 {
                    let p: [f64; 3] = std::array::from_fn(|a| {
                        let f = if corner >> a & 1 == 0 { 0.25 } else { 0.75 };
                        block.lines[a][c[a]] + f * block.step(a, c[a])
                    });
                    let (eps_r, sig) = scene.medium(p);
                    e += eps_r / 8.0;
                    s += sig / 8.0;
                }
                eps[n] = e * EPS0;
                sigma[n] = s;
            }
        }
    }
    Cells {
        covered,
        eps,
        sigma,
    }
}

/// Stepping the system: the coefficients for one time step.
pub struct Run<'a> {
    system: &'a System,
    pub dt: f64,
    ca: Vec<f64>,
    cb: Vec<f64>,
    /// Cᵀ with each row j scaled by cb_j and each column f by M_ν f.
    t_ptr: Vec<u32>,
    t_idx: Vec<u32>,
    t_val: Vec<f64>,
    /// C Δt.
    c_dt: Vec<f64>,
    pub e: Vec<f64>,
    pub b: Vec<f64>,
    /// Steps taken.
    pub done: usize,
}

/// Where a current is driven and how.
pub struct Drive<'a> {
    pub dof: usize,
    /// Amperes at a time.
    pub current: &'a (dyn Fn(f64) -> f64 + Sync),
}

pub struct Record {
    /// Per probe, its E along its edge at every `every`-th step.
    pub signals: Vec<Vec<f64>>,
    pub elapsed: Duration,
    pub steps: usize,
}

#[derive(Clone, Copy)]
struct Shared(*mut f64);
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

impl Shared {
    // A method, so that closures capture the whole wrapper, not its field.
    fn get(self) -> *mut f64 {
        self.0
    }
}

impl<'a> Run<'a> {
    pub fn new(system: &'a System, dt: f64) -> Self {
        let ca_cb: Vec<(f64, f64)> = (0..system.dofs)
            .map(|j| {
                let (m, s) = (system.m_eps[j] / dt, system.m_sigma[j] / 2.0);
                let cb = 1.0 / (m + s);
                ((m - s) * cb, cb)
            })
            .collect();
        let mut counts = vec![0u32; system.dofs + 1];
        for &j in &system.c_idx {
            counts[j as usize + 1] += 1;
        }
        for j in 0..system.dofs {
            counts[j + 1] += counts[j];
        }
        let t_ptr = counts.clone();
        let mut fill = counts;
        let mut t_idx = vec![0u32; system.c_idx.len()];
        let mut t_val = vec![0.0; system.c_idx.len()];
        for f in 0..system.faces {
            for k in system.c_ptr[f] as usize..system.c_ptr[f + 1] as usize {
                let j = system.c_idx[k] as usize;
                let at = fill[j] as usize;
                t_idx[at] = f as u32;
                t_val[at] = system.c_val[k] * system.m_nu[f] * ca_cb[j].1;
                fill[j] += 1;
            }
        }
        Self {
            system,
            dt,
            ca: ca_cb.iter().map(|x| x.0).collect(),
            cb: ca_cb.iter().map(|x| x.1).collect(),
            t_ptr,
            t_idx,
            t_val,
            c_dt: system.c_val.iter().map(|v| v * dt).collect(),
            e: vec![0.0; system.dofs],
            b: vec![0.0; system.faces],
            done: 0,
        }
    }

    /// Steps `steps` times on `threads` threads, recording the probes'
    /// fields every `every` steps.
    pub fn step(
        &mut self,
        steps: usize,
        drive: &Drive,
        probes: &[usize],
        every: usize,
        threads: usize,
    ) -> Record {
        let threads = threads.max(1);
        let system = self.system;
        let split = |n: usize| -> Vec<(usize, usize)> {
            (0..threads)
                .map(|t| (n * t / threads, n * (t + 1) / threads))
                .collect()
        };
        let (face_parts, dof_parts) = (split(system.faces), split(system.dofs));
        let (e, b) = (Shared(self.e.as_mut_ptr()), Shared(self.b.as_mut_ptr()));
        let (dofs, faces) = (system.dofs, system.faces);
        let barrier = Barrier::new(threads);
        let start = Instant::now();
        let this = &*self;
        let signals = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..threads)
                .map(|t| {
                    let barrier = &barrier;
                    let (faces_mine, dofs_mine) = (face_parts[t], dof_parts[t]);
                    scope.spawn(move || {
                        let e_all = || unsafe { std::slice::from_raw_parts(e.get(), dofs) };
                        let b_all = || unsafe { std::slice::from_raw_parts(b.get(), faces) };
                        let mut signals: Vec<Vec<f64>> = vec![Vec::new(); probes.len()];
                        for n in 0..steps {
                            {
                                let e = e_all();
                                for f in faces_mine.0..faces_mine.1 {
                                    let mut curl = 0.0;
                                    for k in system.c_ptr[f] as usize..system.c_ptr[f + 1] as usize
                                    {
                                        curl += this.c_dt[k] * e[system.c_idx[k] as usize];
                                    }
                                    unsafe { *b.get().add(f) -= curl };
                                }
                            }
                            barrier.wait();
                            {
                                let b = b_all();
                                let time = ((this.done + n) as f64 + 0.5) * this.dt;
                                for j in dofs_mine.0..dofs_mine.1 {
                                    let mut sum = 0.0;
                                    for k in this.t_ptr[j] as usize..this.t_ptr[j + 1] as usize {
                                        sum += this.t_val[k] * b[this.t_idx[k] as usize];
                                    }
                                    if j == drive.dof {
                                        sum -= this.cb[j] * (drive.current)(time);
                                    }
                                    unsafe {
                                        let x = e.get().add(j);
                                        *x = this.ca[j] * *x + sum;
                                    }
                                }
                            }
                            barrier.wait();
                            if t == 0 && n.is_multiple_of(every) {
                                let e = e_all();
                                for (signal, &probe) in signals.iter_mut().zip(probes) {
                                    signal.push(e[probe] / system.dof_length[probe]);
                                }
                            }
                        }
                        signals
                    })
                })
                .collect();
            let mut all: Vec<Vec<Vec<f64>>> =
                handles.into_iter().map(|h| h.join().unwrap()).collect();
            all.swap_remove(0)
        });
        self.done += steps;
        Record {
            signals,
            elapsed: start.elapsed(),
            steps,
        }
    }

    /// The energy the leapfrog keeps exactly without losses or sources:
    /// ½ eᵀ M_ε e + ½ b⁻ᵀ M_ν b⁺, b a half step either side of e; joules.
    pub fn energy(&self) -> f64 {
        let s = self.system;
        let electric: f64 = self.e.iter().zip(&s.m_eps).map(|(e, m)| e * e * m).sum();
        let mut magnetic = 0.0;
        for f in 0..s.faces {
            let mut curl = 0.0;
            for k in s.c_ptr[f] as usize..s.c_ptr[f + 1] as usize {
                curl += self.c_dt[k] * self.e[s.c_idx[k] as usize];
            }
            magnetic += s.m_nu[f] * self.b[f] * (self.b[f] - curl);
        }
        (electric + magnetic) / 2.0
    }
}
