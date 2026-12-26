//! A fine box in a coarse grid, both structured Yee grids, coupled at the
//! box's surface so that the leapfrog keeps a discrete energy: see
//! `book/src/design/fdtd-3d-subgridding.md`. Phase 1: the coupling alone,
//! in vacuum and dielectrics between perfectly conducting walls.
//!
//! The grids hold the integral form of the FDTD: edge voltages e and face
//! fluxes b, with diagonal masses M_ε on edges and M_ν on faces,
//!
//! ```text
//! b ← b − Δt C e
//! e ← e + Δt M_ε⁻¹ Cᵀ M_ν b
//! ```
//!
//! Fine edges on the box's surface hang: their voltages are interpolated
//! from the coarse edges there (P), so the coupled curl is C_fine P, and a
//! coarse edge of the surface takes the fine faces' part through Pᵀ.

#![allow(clippy::needless_range_loop)]

use odezva_fdtd::medium::{EPS_0, MU_0};

pub(super) mod boxes;
pub(super) mod cluster;
pub(super) mod coupling;
mod local;
mod place;
#[cfg(test)]
mod tests;

pub(super) use place::{
    Refusal, boxed, faces, grids, outer, output_points, reach, refuse, surrounded,
};

/// A structured grid's edge voltages and face fluxes, with their masses:
/// arrays over its nodes, an edge or face named by its lowest node.
#[derive(Debug, Clone)]
pub struct Grid {
    /// Node positions per axis, m.
    pub lines: [Vec<f64>; 3],
    /// Nodes per axis.
    pub n: [usize; 3],
    /// Per axis, the voltages of the edges along it.
    pub e: [Vec<f64>; 3],
    /// Per axis, the fluxes of the faces across it.
    pub b: [Vec<f64>; 3],
    /// Per edge, 1 / M_ε; 0 where the voltage is held (a wall, a
    /// conductor, a covered or hanging edge).
    pub inverse_mass: [Vec<f64>; 3],
    /// Per face, M_ν; 0 where the face is left out.
    pub face_mass: [Vec<f64>; 3],
    /// Per cell, its permittivity, F/m.
    pub eps: Vec<f64>,
    /// Per cell, whether it is left out (covered by a finer box).
    pub covered: Vec<bool>,
}

/// The other two axes, in cyclic order.
fn others(axis: usize) -> (usize, usize) {
    ((axis + 1) % 3, (axis + 2) % 3)
}

impl Grid {
    /// A grid on `lines`, every cell of permittivity `eps`.
    pub fn new(lines: [Vec<f64>; 3], eps: f64) -> Self {
        let n: [usize; 3] = std::array::from_fn(|axis| lines[axis].len());
        let nodes = n.iter().product();
        let cells = (n[0] - 1) * (n[1] - 1) * (n[2] - 1);
        Self {
            lines,
            n,
            e: std::array::from_fn(|_| vec![0.0; nodes]),
            b: std::array::from_fn(|_| vec![0.0; nodes]),
            inverse_mass: std::array::from_fn(|_| vec![0.0; nodes]),
            face_mass: std::array::from_fn(|_| vec![0.0; nodes]),
            eps: vec![eps; cells],
            covered: vec![false; cells],
        }
    }

    pub fn node(&self, p: [usize; 3]) -> usize {
        p[0] + self.n[0] * (p[1] + self.n[1] * p[2])
    }

    pub fn stride(&self, axis: usize) -> usize {
        match axis {
            0 => 1,
            1 => self.n[0],
            _ => self.n[0] * self.n[1],
        }
    }

    pub fn cell(&self, c: [usize; 3]) -> usize {
        c[0] + (self.n[0] - 1) * (c[1] + (self.n[1] - 1) * c[2])
    }

    pub fn cells(&self, axis: usize) -> usize {
        self.n[axis] - 1
    }

    pub fn step(&self, axis: usize, k: usize) -> f64 {
        self.lines[axis][k + 1] - self.lines[axis][k]
    }

    pub fn cell_volume(&self, c: [usize; 3]) -> f64 {
        (0..3).map(|axis| self.step(axis, c[axis])).product()
    }

    /// Whether the edge along `axis` from node `p` exists.
    pub fn has_edge(&self, axis: usize, p: [usize; 3]) -> bool {
        p[axis] + 1 < self.n[axis]
    }

    /// Whether the face across `axis` at node `p` exists.
    pub fn has_face(&self, axis: usize, p: [usize; 3]) -> bool {
        let (u, v) = others(axis);
        p[u] + 1 < self.n[u] && p[v] + 1 < self.n[v]
    }

    /// The cells around the edge along `axis` from `p`, in the grid.
    pub fn edge_cells(&self, axis: usize, p: [usize; 3]) -> Vec<[usize; 3]> {
        let (u, v) = others(axis);
        let mut cells = Vec::with_capacity(4);
        for du in [0, 1] {
            for dv in [0, 1] {
                let mut c = p;
                let (Some(cu), Some(cv)) = (p[u].checked_sub(du), p[v].checked_sub(dv)) else {
                    continue;
                };
                if cu >= self.cells(u) || cv >= self.cells(v) {
                    continue;
                }
                c[u] = cu;
                c[v] = cv;
                cells.push(c);
            }
        }
        cells
    }

    /// The edge's mass from the cells around it that are not covered:
    /// each gives a quarter of its volume, ε V / (4 l²).
    pub fn edge_mass(&self, axis: usize, p: [usize; 3]) -> f64 {
        let length = self.step(axis, p[axis]);
        self.edge_cells(axis, p)
            .into_iter()
            .filter(|&c| !self.covered[self.cell(c)])
            .map(|c| self.eps[self.cell(c)] * self.cell_volume(c) / 4.0 / (length * length))
            .sum()
    }

    /// Sets every edge's and face's mass from the cells; edges on the
    /// outer faces (the walls) are held, and faces beside a covered cell
    /// are left out.
    pub fn set_masses(&mut self) {
        for axis in 0..3 {
            let (u, v) = others(axis);
            for z in 0..self.n[2] {
                for y in 0..self.n[1] {
                    for x in 0..self.n[0] {
                        let p = [x, y, z];
                        let i = self.node(p);
                        self.inverse_mass[axis][i] = 0.0;
                        self.face_mass[axis][i] = 0.0;
                        let wall = |t: usize| p[t] == 0 || p[t] + 1 == self.n[t];
                        if self.has_edge(axis, p) && !wall(u) && !wall(v) {
                            let mass = self.edge_mass(axis, p);
                            if mass > 0.0 {
                                self.inverse_mass[axis][i] = 1.0 / mass;
                            }
                        }
                        if self.has_face(axis, p) && !wall(axis) {
                            let area = self.step(u, p[u]) * self.step(v, p[v]);
                            let mut below = p;
                            below[axis] -= 1;
                            let sides = [below, p];
                            if sides.iter().any(|&c| self.covered[self.cell(c)]) {
                                continue;
                            }
                            let volume: f64 =
                                sides.iter().map(|&c| self.cell_volume(c) / 2.0).sum();
                            self.face_mass[axis][i] = volume / MU_0 / (area * area);
                        }
                    }
                }
            }
        }
    }

    /// The circulation of e around the face across `axis` at node `i`.
    #[inline]
    fn circulation(&self, axis: usize, i: usize) -> f64 {
        let (u, v) = others(axis);
        let (su, sv) = (self.stride(u), self.stride(v));
        self.e[u][i] + self.e[v][i + su] - self.e[u][i + sv] - self.e[v][i]
    }

    /// Faraday's step: b ← b − Δt C e, over every face.
    pub fn step_b(&mut self, dt: f64) {
        for axis in 0..3 {
            let (u, v) = others(axis);
            for z in 0..self.n[2] {
                for y in 0..self.n[1] {
                    for x in 0..self.n[0] {
                        let p = [x, y, z];
                        if p[u] + 1 >= self.n[u] || p[v] + 1 >= self.n[v] {
                            continue;
                        }
                        let i = self.node(p);
                        let c = self.circulation(axis, i);
                        self.b[axis][i] -= dt * c;
                    }
                }
            }
        }
    }

    /// (Cᵀ M_ν b) at the edge along `axis` from `p`: the weighted fluxes of
    /// the faces around it that the grid holds.
    #[inline]
    pub fn curl_at(&self, axis: usize, p: [usize; 3]) -> f64 {
        let (u, v) = others(axis);
        let i = self.node(p);
        let w = |face: usize, at: usize| self.face_mass[face][at] * self.b[face][at];
        // The face across v at p holds the edge with +1, the one at p − u
        // with −1; the face across u at p with −1, the one at p − v with +1.
        let mut sum = 0.0;
        if self.has_face(v, p) {
            sum += w(v, i);
        }
        if p[u] > 0 {
            let mut q = p;
            q[u] -= 1;
            if self.has_face(v, q) {
                sum -= w(v, i - self.stride(u));
            }
        }
        if self.has_face(u, p) {
            sum -= w(u, i);
        }
        if p[v] > 0 {
            let mut q = p;
            q[v] -= 1;
            if self.has_face(u, q) {
                sum += w(u, i - self.stride(v));
            }
        }
        sum
    }

    /// Ampère's step: e ← e + Δt M_ε⁻¹ Cᵀ M_ν b, over every edge not held.
    pub fn step_e(&mut self, dt: f64) {
        for axis in 0..3 {
            for z in 0..self.n[2] {
                for y in 0..self.n[1] {
                    for x in 0..self.n[0] {
                        let p = [x, y, z];
                        let i = self.node(p);
                        let inverse = self.inverse_mass[axis][i];
                        if inverse == 0.0 {
                            continue;
                        }
                        let curl = self.curl_at(axis, p);
                        self.e[axis][i] += dt * inverse * curl;
                    }
                }
            }
        }
    }

    /// ½ eᵀ M_ε e over the edges not held, J.
    pub fn electric_energy(&self) -> f64 {
        let mut sum = 0.0;
        for axis in 0..3 {
            for (i, &inverse) in self.inverse_mass[axis].iter().enumerate() {
                if inverse > 0.0 {
                    sum += 0.5 * self.e[axis][i].powi(2) / inverse;
                }
            }
        }
        sum
    }

    /// ½ bᵀ M_ν b, J.
    pub fn magnetic_energy(&self) -> f64 {
        (0..3)
            .map(|axis| {
                self.b[axis]
                    .iter()
                    .zip(&self.face_mass[axis])
                    .map(|(b, m)| 0.5 * m * b * b)
                    .sum::<f64>()
            })
            .sum()
    }
}

/// A fine edge's voltage as coarse ones: (axis, coarse node, weight).
#[derive(Debug, Clone)]
struct Hanging {
    axis: usize,
    fine: [usize; 3],
    sources: Vec<(usize, f64)>,
}

/// A fine box in a coarse grid.
#[derive(Debug, Clone)]
pub struct Subgrid {
    pub coarse: Grid,
    pub fine: Grid,
    /// The box's lowest coarse node, and its coarse cells per axis.
    pub origin: [usize; 3],
    pub extent: [usize; 3],
    pub ratio: [usize; 3],
    hanging: Vec<Hanging>,
}

impl Subgrid {
    /// Refines the coarse cells from `origin` over `extent` by `ratio` per
    /// axis, each coarse cell split evenly; `fine_eps` gives the fine
    /// cells' permittivity by their centers.
    pub fn new(
        mut coarse: Grid,
        origin: [usize; 3],
        extent: [usize; 3],
        ratio: [usize; 3],
        fine_eps: impl Fn([f64; 3]) -> f64,
    ) -> Self {
        for axis in 0..3 {
            assert!(
                origin[axis] >= 1 && origin[axis] + extent[axis] + 1 < coarse.n[axis],
                "the box keeps a coarse cell from the walls"
            );
        }
        let lines: [Vec<f64>; 3] = std::array::from_fn(|axis| {
            let mut line = Vec::new();
            for k in origin[axis]..origin[axis] + extent[axis] {
                let (a, b) = (coarse.lines[axis][k], coarse.lines[axis][k + 1]);
                for j in 0..ratio[axis] {
                    line.push(a + (b - a) * j as f64 / ratio[axis] as f64);
                }
            }
            line.push(coarse.lines[axis][origin[axis] + extent[axis]]);
            line
        });
        let mut fine = Grid::new(lines, EPS_0);
        for z in 0..fine.cells(2) {
            for y in 0..fine.cells(1) {
                for x in 0..fine.cells(0) {
                    let c = [x, y, z];
                    let center: [f64; 3] = std::array::from_fn(|axis| {
                        (fine.lines[axis][c[axis]] + fine.lines[axis][c[axis] + 1]) / 2.0
                    });
                    let i = fine.cell(c);
                    fine.eps[i] = fine_eps(center);
                }
            }
        }
        for z in origin[2]..origin[2] + extent[2] {
            for y in origin[1]..origin[1] + extent[1] {
                for x in origin[0]..origin[0] + extent[0] {
                    let i = coarse.cell([x, y, z]);
                    coarse.covered[i] = true;
                }
            }
        }
        coarse.set_masses();
        fine.set_masses();
        // A fine face of the surface, normal to it: half its fine cell and
        // its share of the coarse cell outside. The coarse face it lies in
        // is left out by `set_masses`, being beside a covered cell.
        for axis in 0..3 {
            let (u, v) = others(axis);
            for side in [0, fine.n[axis] - 1] {
                for b in 0..fine.cells(v) {
                    for a in 0..fine.cells(u) {
                        let mut p = [0; 3];
                        p[axis] = side;
                        p[u] = a;
                        p[v] = b;
                        let area = fine.step(u, a) * fine.step(v, b);
                        let mut inside = p;
                        if side > 0 {
                            inside[axis] -= 1;
                        }
                        let mut outside = [0; 3];
                        outside[axis] = if side == 0 {
                            origin[axis] - 1
                        } else {
                            origin[axis] + extent[axis]
                        };
                        outside[u] = origin[u] + a / ratio[u];
                        outside[v] = origin[v] + b / ratio[v];
                        let coarse_area = coarse.step(u, outside[u]) * coarse.step(v, outside[v]);
                        let volume = fine.cell_volume(inside) / 2.0
                            + coarse.cell_volume(outside) / 2.0 * area / coarse_area;
                        let i = fine.node(p);
                        fine.face_mass[axis][i] = volume / MU_0 / (area * area);
                    }
                }
            }
        }
        // Hanging edges: tangential to the surface, on it.
        let mut hanging = Vec::new();
        for axis in 0..3 {
            let (u, v) = others(axis);
            for z in 0..fine.n[2] {
                for y in 0..fine.n[1] {
                    for x in 0..fine.n[0] {
                        let p = [x, y, z];
                        if !fine.has_edge(axis, p) {
                            continue;
                        }
                        let on = |t: usize| p[t] == 0 || p[t] + 1 == fine.n[t];
                        if !on(u) && !on(v) {
                            continue;
                        }
                        let mut along = [0; 3];
                        along[axis] = origin[axis] + p[axis] / ratio[axis];
                        let fraction = fine.step(axis, p[axis]) / coarse.step(axis, along[axis]);
                        let weights = |t: usize| -> Vec<(usize, f64)> {
                            let (q, rem) = (p[t] / ratio[t], p[t] % ratio[t]);
                            let node = origin[t] + q;
                            if rem == 0 {
                                vec![(node, 1.0)]
                            } else {
                                let x = fine.lines[t][p[t]];
                                let (x0, x1) = (coarse.lines[t][node], coarse.lines[t][node + 1]);
                                let s = (x - x0) / (x1 - x0);
                                vec![(node, 1.0 - s), (node + 1, s)]
                            }
                        };
                        let mut sources = Vec::new();
                        for (n1, w1) in weights(u) {
                            for (n2, w2) in weights(v) {
                                let mut at = along;
                                at[u] = n1;
                                at[v] = n2;
                                sources.push((coarse.node(at), fraction * w1 * w2));
                            }
                        }
                        let i = fine.node(p);
                        fine.inverse_mass[axis][i] = 0.0;
                        hanging.push(Hanging {
                            axis,
                            fine: p,
                            sources,
                        });
                    }
                }
            }
        }
        // A hanging edge's mass, lumped onto its sources.
        let mut lumped: [Vec<f64>; 3] = std::array::from_fn(|axis| {
            coarse.inverse_mass[axis]
                .iter()
                .map(|&inverse| if inverse > 0.0 { 1.0 / inverse } else { 0.0 })
                .collect()
        });
        for edge in &hanging {
            let mass = fine.edge_mass(edge.axis, edge.fine);
            let total: f64 = edge.sources.iter().map(|s| s.1).sum();
            for &(node, weight) in &edge.sources {
                lumped[edge.axis][node] += mass * weight * total;
            }
        }
        for axis in 0..3 {
            for (inverse, &mass) in coarse.inverse_mass[axis].iter_mut().zip(&lumped[axis]) {
                *inverse = if mass > 0.0 { 1.0 / mass } else { 0.0 };
            }
        }
        // Coarse edges inside the box are held.
        for axis in 0..3 {
            for z in 0..coarse.n[2] {
                for y in 0..coarse.n[1] {
                    for x in 0..coarse.n[0] {
                        let p = [x, y, z];
                        if !coarse.has_edge(axis, p) {
                            continue;
                        }
                        let cells = coarse.edge_cells(axis, p);
                        if !cells.is_empty()
                            && cells.iter().all(|&c| coarse.covered[coarse.cell(c)])
                        {
                            let i = coarse.node(p);
                            coarse.inverse_mass[axis][i] = 0.0;
                        }
                    }
                }
            }
        }
        Self {
            coarse,
            fine,
            origin,
            extent,
            ratio,
            hanging,
        }
    }

    /// Sets the hanging fine voltages from the coarse ones.
    pub fn interpolate(&mut self) {
        for edge in &self.hanging {
            let value: f64 = edge
                .sources
                .iter()
                .map(|&(node, weight)| weight * self.coarse.e[edge.axis][node])
                .sum();
            let i = self.fine.node(edge.fine);
            self.fine.e[edge.axis][i] = value;
        }
    }

    /// One leapfrog step of both grids.
    pub fn step(&mut self, dt: f64) {
        self.coarse.step_b(dt);
        self.fine.step_b(dt);
        self.coarse.step_e(dt);
        // The coarse edges of the surface take the fine faces' part.
        for edge in &self.hanging {
            let curl = self.fine.curl_at(edge.axis, edge.fine);
            for &(node, weight) in &edge.sources {
                let inverse = self.coarse.inverse_mass[edge.axis][node];
                self.coarse.e[edge.axis][node] += dt * inverse * weight * curl;
            }
        }
        self.fine.step_e(dt);
        self.interpolate();
    }

    pub fn energy(&self) -> f64 {
        self.coarse.electric_energy()
            + self.fine.electric_energy()
            + self.coarse.magnetic_energy()
            + self.fine.magnetic_energy()
    }

    /// The largest eigenvalue of M_ε⁻¹ Cᵀ M_ν C over the coupled grids, by
    /// power iteration: a step from b = 0 with Δt = 1 takes e to (I − A) e.
    pub fn largest_eigenvalue(&self, iterations: usize) -> f64 {
        let mut work = self.clone();
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut random = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5
        };
        for grid in [&mut work.coarse, &mut work.fine] {
            for axis in 0..3 {
                for i in 0..grid.e[axis].len() {
                    grid.e[axis][i] = if grid.inverse_mass[axis][i] > 0.0 {
                        random()
                    } else {
                        0.0
                    };
                }
            }
        }
        work.interpolate();
        let mut lambda = 0.0;
        for _ in 0..iterations {
            let before = (work.coarse.e.clone(), work.fine.e.clone());
            for grid in [&mut work.coarse, &mut work.fine] {
                grid.b.iter_mut().for_each(|b| b.fill(0.0));
            }
            work.step(1.0);
            // A e = e − e'; the Rayleigh quotient in the M_ε inner product.
            let (mut top, mut bottom, mut norm) = (0.0, 0.0, 0.0);
            for (grid, old) in [(&mut work.coarse, &before.0), (&mut work.fine, &before.1)] {
                for axis in 0..3 {
                    for i in 0..grid.e[axis].len() {
                        let inverse = grid.inverse_mass[axis][i];
                        if inverse == 0.0 {
                            grid.e[axis][i] = 0.0;
                            continue;
                        }
                        let a = old[axis][i] - grid.e[axis][i];
                        top += old[axis][i] * a / inverse;
                        bottom += old[axis][i] * old[axis][i] / inverse;
                        grid.e[axis][i] = a;
                        norm += a * a / inverse;
                    }
                }
            }
            lambda = top / bottom;
            let norm = norm.sqrt();
            for grid in [&mut work.coarse, &mut work.fine] {
                for axis in 0..3 {
                    grid.e[axis].iter_mut().for_each(|e| *e /= norm);
                }
            }
            work.interpolate();
        }
        lambda
    }
}
