//! The fields and their updates.
//!
//! All six components share one array, component c at `c · size + i`, the
//! layout a GPU kernel would read. ψ of the CPML lives only where an axis'
//! PML is: per component and axis of differentiation, over that axis' PML
//! points and the whole of the other two axes, with z outermost so that a
//! stretch of z planes owns its ψ as it owns its fields.
//!
//! H ← a·H − b·(∂E_w/∂v − ∂E_v/∂w), with forward differences over cells;
//! E ← a·E + b·(∂H_w/∂v − ∂H_v/∂w), with backward differences over dual
//! cells; (u, v, w) the component's axis and the next two, cyclically.

use super::{
    general::General,
    space::{Component, Lattice, NONE, Space, span},
    walls::WallState,
};
use odezva_fdtd::grid::End;

#[derive(Debug, Clone)]
pub(super) struct Fields {
    pub f: Vec<f64>,
    /// Per component and axis, `3 · c + axis`; empty where the axis has no
    /// PML or is the component's own.
    pub psi: Vec<Vec<f64>>,
}

/// A raw view of an array that tasks write in disjoint z planes.
#[derive(Clone, Copy)]
struct Shared(*mut f64);

// Tasks write disjoint stretches of z planes; see `Fields::update`.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

impl Shared {
    /// The pointer, through the whole value so that closures capture it
    /// and not the bare pointer.
    fn get(self) -> *mut f64 {
        self.0
    }
}

impl Fields {
    pub fn new(space: &Space) -> Self {
        let size = space.layout.size();
        let s = space.layout.s;
        let psi = (0..18)
            .map(|slot| {
                let (component, axis) = (Component::ALL[slot / 3], slot % 3);
                if axis == component.axis() {
                    return Vec::new();
                }
                let lattice = component.lattice()[axis];
                let count = space.pml[axis].count[lattice.index()];
                if count == 0 {
                    return Vec::new();
                }
                let others: usize = (0..3).filter(|&a| a != axis).map(|a| s[a]).product();
                vec![0.0; count * others]
            })
            .collect();
        Self {
            f: vec![0.0; 6 * size],
            psi,
        }
    }

    /// Component `component`'s array.
    pub fn component(&self, component: Component) -> &[f64] {
        let size = self.f.len() / 6;
        &self.f[component.index() * size..(component.index() + 1) * size]
    }

    pub fn component_mut(&mut self, component: Component) -> &mut [f64] {
        let size = self.f.len() / 6;
        &mut self.f[component.index() * size..(component.index() + 1) * size]
    }

    /// Steps H; `then` changes it (the plane waves' corrections) before
    /// conductors' walls add their part, `general`'s points take their own
    /// values and the ghosts copy it.
    pub fn update_h(
        &mut self,
        space: &Space,
        general: &mut General,
        walls: &mut WallState,
        then: impl FnOnce(&mut Self),
    ) -> Result<(), String> {
        general.keep(space, self, false);
        space.walls.keep(walls, self);
        self.update(space, false);
        then(self);
        space.walls.apply(walls, self);
        general.step(space, self, false)?;
        self.ghosts(space);
        Ok(())
    }

    /// Steps E; `then` changes it before `general`'s points take their own
    /// values and periodic axes copy it.
    pub fn update_e(
        &mut self,
        space: &Space,
        general: &mut General,
        then: impl FnOnce(&mut Self),
    ) -> Result<(), String> {
        general.keep(space, self, true);
        self.update(space, true);
        then(self);
        general.step(space, self, true)?;
        self.wrap(space);
        Ok(())
    }

    /// Steps E or H at every point of their lattices, threads taking
    /// stretches of z planes. A task writes only its own planes' points of
    /// the components it steps, and their ψ, and reads the other field,
    /// which no task writes meanwhile.
    fn update(&mut self, space: &Space, electric: bool) {
        let layout = space.layout;
        let size = layout.size();
        let strides = layout.strides();
        let planes = layout.s[2];
        let tasks = (space.pool.threads() * 2).min(planes).max(1);
        let f = Shared(self.f.as_mut_ptr());
        let psi: Vec<Shared> = self
            .psi
            .iter_mut()
            .map(|v| Shared(v.as_mut_ptr()))
            .collect();
        let n: [usize; 3] = std::array::from_fn(|axis| space.lines[axis].len());
        let task = |k: usize| {
            let (z0, z1) = (k * planes / tasks, (k + 1) * planes / tasks);
            for component in if electric { Component::E } else { Component::H } {
                let u = component.axis();
                let (v, w) = ((u + 1) % 3, (u + 2) % 3);
                let lattice = component.lattice();
                let base = component.index() * size;
                // The other field's components along w and v.
                let fw = Component::along(!electric, w).index() * size;
                let fv = Component::along(!electric, v).index() * size;
                let (lv, lw) = (lattice[v].index(), lattice[w].index());
                let (inv_v, inv_w) = (&space.inverse[v][lv], &space.inverse[w][lw]);
                let (pml_v, pml_w) = (&space.pml[v], &space.pml[w]);
                let (psi_v, psi_w) = (
                    psi[3 * component.index() + v],
                    psi[3 * component.index() + w],
                );
                let (count_v, count_w) = (pml_v.count[lv], pml_w.count[lw]);
                let z_span = span(lattice[2], n[2]);
                for pz in z_span.start.max(z0)..z_span.end.min(z1) {
                    for py in span(lattice[1], n[1]) {
                        for px in span(lattice[0], n[0]) {
                            let p = [px, py, pz];
                            let i = layout.at(p);
                            let entry = &space.table[space.places[base + i] as usize];
                            if entry.b == 0.0 && entry.a == 0.0 {
                                continue;
                            }
                            // SAFETY: indices lie inside the arrays, and
                            // only this task writes plane pz.
                            unsafe {
                                let read = |index: usize| *f.get().add(index);
                                let difference = |field: usize, axis: usize| {
                                    if electric {
                                        read(field + i) - read(field + i - strides[axis])
                                    } else {
                                        read(field + i + strides[axis]) - read(field + i)
                                    }
                                };
                                let mut dv = difference(fw, v) * inv_v[p[v]];
                                let slab = pml_v.slab[lv][p[v]];
                                if slab != NONE {
                                    let at = psi_index(v, slab as usize, count_v, p, layout.s);
                                    let psi = psi_v.get().add(at);
                                    *psi = pml_v.b[lv][p[v]] * *psi + pml_v.c[lv][p[v]] * dv;
                                    dv += *psi;
                                }
                                let mut dw = difference(fv, w) * inv_w[p[w]];
                                let slab = pml_w.slab[lw][p[w]];
                                if slab != NONE {
                                    let at = psi_index(w, slab as usize, count_w, p, layout.s);
                                    let psi = psi_w.get().add(at);
                                    *psi = pml_w.b[lw][p[w]] * *psi + pml_w.c[lw][p[w]] * dw;
                                    dw += *psi;
                                }
                                let target = f.get().add(base + i);
                                let curl = dv - dw;
                                *target = if electric {
                                    entry.a * *target + entry.b * curl
                                } else {
                                    entry.a * *target - entry.b * curl
                                };
                            }
                        }
                    }
                }
            }
        };
        if tasks == 1 {
            task(0);
        } else {
            space.pool.run(tasks, &task);
        }
    }

    /// Fills H's ghost cells: mirrored (negated) on magnetic walls, the
    /// wrapped cell on periodic axes; 0 elsewhere, where E's walls hold.
    fn ghosts(&mut self, space: &Space) {
        let layout = space.layout;
        let size = layout.size();
        for component in Component::H {
            let lattice = component.lattice();
            for (axis, along) in lattice.into_iter().enumerate() {
                if along != Lattice::Cell {
                    continue;
                }
                let line = &space.lines[axis];
                let n = line.len();
                let base = component.index() * size;
                let copy = |f: &mut Vec<f64>, from: usize, to: usize, sign: f64| {
                    for (target, source) in plane_pairs(&layout, axis, to, from) {
                        f[base + target] = sign * f[base + source];
                    }
                };
                match line.ends {
                    [End::Periodic, _] => copy(&mut self.f, n - 1, 0, 1.0),
                    [low, high] => {
                        if low == End::Magnetic {
                            copy(&mut self.f, 1, 0, -1.0);
                        }
                        if high == End::Magnetic {
                            copy(&mut self.f, n - 1, n, -1.0);
                        }
                    }
                }
            }
        }
    }

    /// Copies E's first node to its last along periodic axes.
    fn wrap(&mut self, space: &Space) {
        let layout = space.layout;
        let size = layout.size();
        for component in Component::E {
            let lattice = component.lattice();
            for (axis, along) in lattice.into_iter().enumerate() {
                let line = &space.lines[axis];
                if along != Lattice::Node || !line.periodic() {
                    continue;
                }
                let base = component.index() * size;
                for (target, source) in plane_pairs(&layout, axis, line.len(), 1) {
                    self.f[base + target] = self.f[base + source];
                }
            }
        }
    }

    /// The energy in the grid, J: ½ ε E² + ½ μ H² over every point's dual
    /// cell, general points with their values as they are now and the
    /// energy of nonlinear ones.
    pub fn energy(&self, space: &Space, general: &General) -> f64 {
        let layout = space.layout;
        let size = layout.size();
        let planes = layout.s[2];
        let tasks = (space.pool.threads() * 2).min(planes).max(1);
        let sums: Vec<std::sync::Mutex<f64>> =
            (0..tasks).map(|_| std::sync::Mutex::new(0.0)).collect();
        let n: [usize; 3] = std::array::from_fn(|axis| space.lines[axis].len());
        let task = |k: usize| {
            let (z0, z1) = (k * planes / tasks, (k + 1) * planes / tasks);
            let mut sum = 0.0;
            for component in Component::ALL {
                let lattice = component.lattice();
                let base = component.index() * size;
                let z_span = span(lattice[2], n[2]);
                for pz in z_span.start.max(z0)..z_span.end.min(z1) {
                    for py in span(lattice[1], n[1]) {
                        for px in span(lattice[0], n[0]) {
                            let p = [px, py, pz];
                            let i = layout.at(p);
                            let value = self.f[base + i];
                            if value == 0.0 {
                                continue;
                            }
                            let volume = space.volume(component, p);
                            let absolute = match general.at(component, i) {
                                Some(point) => {
                                    sum += point.nonlinear_energy(value) * volume;
                                    point.vacuum * point.relative
                                }
                                None => space.table[space.places[base + i] as usize].value,
                            };
                            sum += 0.5 * absolute * value * value * volume;
                        }
                    }
                }
            }
            *sums[k].lock().expect("a sum") = sum;
        };
        if tasks == 1 {
            task(0);
        } else {
            space.pool.run(tasks, &task);
        }
        sums.into_iter()
            .map(|sum| sum.into_inner().expect("a sum"))
            .sum()
    }
}

/// Where ψ of the derivative along `axis` lies, at the axis' PML point
/// `slab` of `count`: the other two axes inside, with z outermost.
#[inline]
fn psi_index(axis: usize, slab: usize, count: usize, p: [usize; 3], s: [usize; 3]) -> usize {
    match axis {
        0 => slab + count * (p[1] + s[1] * p[2]),
        1 => slab + count * (p[0] + s[0] * p[2]),
        _ => p[0] + s[0] * (p[1] + s[1] * slab),
    }
}

/// Pairs of indices (in plane `to`, in plane `from`) across the whole
/// plane normal to `axis`.
fn plane_pairs(
    layout: &super::space::Layout,
    axis: usize,
    to: usize,
    from: usize,
) -> impl Iterator<Item = (usize, usize)> {
    let stride = layout.strides()[axis];
    super::space::plane_indices(layout, axis, to)
        .into_iter()
        .map(move |index| (index, index - to * stride + from * stride))
}
