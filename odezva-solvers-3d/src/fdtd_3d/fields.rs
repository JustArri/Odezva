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
    /// stretches of z planes and each plane's components in turn, so that
    /// the other field's planes a component reads are still in cache for
    /// the next. A task writes only its own planes' points of the
    /// components it steps, and their ψ, and reads the other field, which
    /// no task writes meanwhile.
    ///
    /// Each row along x takes its derivatives in loops of their own, the
    /// CPML's ψ added after them where the row has any, and then its
    /// points, so that the loops have no branches and vectorize. The
    /// arithmetic is that of one point at a time, in the same order.
    fn update(&mut self, space: &Space, electric: bool) {
        let layout = space.layout;
        let planes = layout.s[2];
        let tasks = (space.pool.threads() * 2).min(planes).max(1);
        let f = Shared(self.f.as_mut_ptr());
        let psi: Vec<Shared> = self
            .psi
            .iter_mut()
            .map(|v| Shared(v.as_mut_ptr()))
            .collect();
        let rows: Vec<RowPlan> = (if electric { Component::E } else { Component::H })
            .into_iter()
            .map(|component| RowPlan::new(space, component, electric, &psi))
            .collect();
        let task = |k: usize| {
            let (z0, z1) = (k * planes / tasks, (k + 1) * planes / tasks);
            let mut dv = vec![0.0; layout.s[0]];
            let mut dw = vec![0.0; layout.s[0]];
            for pz in z0..z1 {
                for plan in &rows {
                    if !plan.z.contains(&pz) {
                        continue;
                    }
                    for py in plan.y.clone() {
                        // SAFETY: only this task writes plane pz, and no
                        // task writes the other field.
                        unsafe { plan.row(space, f, [py, pz], &mut dv, &mut dw) };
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

/// What stepping a component's rows needs: their spans, the other field's
/// components and how each derivative reads them, and the CPML's ψ.
struct RowPlan {
    electric: bool,
    /// The component's array.
    base: usize,
    x: std::ops::Range<usize>,
    y: std::ops::Range<usize>,
    z: std::ops::Range<usize>,
    /// The derivatives along v and w: the curl is dv − dw.
    v: Derivative,
    w: Derivative,
}

/// One derivative of a component's update: of the other field's component
/// `field` along `axis`.
struct Derivative {
    axis: usize,
    field: usize,
    stride: usize,
    lattice: usize,
    /// The axis' PML points' ψ, if it has any.
    psi: Option<Shared>,
    count: usize,
    /// Along x, the stretches of the row in the PML.
    pml_x: Vec<std::ops::Range<usize>>,
}

impl RowPlan {
    fn new(space: &Space, component: Component, electric: bool, psi: &[Shared]) -> Self {
        let size = space.layout.size();
        let strides = space.layout.strides();
        let u = component.axis();
        let lattice = component.lattice();
        let n: [usize; 3] = std::array::from_fn(|axis| space.lines[axis].len());
        let derivative = |axis: usize, along: usize| {
            let l = lattice[axis].index();
            let pml = &space.pml[axis];
            let slots = &pml.slab[l];
            let mut pml_x = Vec::new();
            if axis == 0 {
                let mut p = 0;
                while p < slots.len() {
                    if slots[p] == NONE {
                        p += 1;
                        continue;
                    }
                    let start = p;
                    while p < slots.len() && slots[p] != NONE {
                        p += 1;
                    }
                    pml_x.push(start..p);
                }
            }
            Derivative {
                axis,
                field: Component::along(!electric, along).index() * size,
                stride: strides[axis],
                lattice: l,
                psi: (pml.count[l] > 0).then(|| psi[3 * component.index() + axis]),
                count: pml.count[l],
                pml_x,
            }
        };
        let (v, w) = ((u + 1) % 3, (u + 2) % 3);
        Self {
            electric,
            base: component.index() * size,
            x: span(lattice[0], n[0]),
            y: span(lattice[1], n[1]),
            z: span(lattice[2], n[2]),
            // ∂E_w/∂v and ∂E_v/∂w, or H's.
            v: derivative(v, w),
            w: derivative(w, v),
        }
    }

    /// Steps the row at (py, pz), `dv` and `dw` scratch rows.
    ///
    /// # Safety
    ///
    /// No other thread may write the row or its ψ, nor the other field.
    #[inline(always)]
    unsafe fn row(
        &self,
        space: &Space,
        f: Shared,
        [py, pz]: [usize; 2],
        dv: &mut [f64],
        dw: &mut [f64],
    ) {
        let layout = space.layout;
        let (x0, len) = (self.x.start, self.x.len());
        let first = layout.at([x0, py, pz]);
        let (dv, dw) = (&mut dv[..len], &mut dw[..len]);
        unsafe {
            self.derivative(&self.v, space, f, first, [py, pz], dv);
            self.derivative(&self.w, space, f, first, [py, pz], dw);
            let target = std::slice::from_raw_parts_mut(f.get().add(self.base + first), len);
            let places = &space.places[self.base + first..self.base + first + len];
            let table = &space.table;
            for k in 0..len {
                let entry = table.get_unchecked(places[k] as usize);
                let old = target[k];
                let curl = dv[k] - dw[k];
                let new = if self.electric {
                    entry.a * old + entry.b * curl
                } else {
                    entry.a * old - entry.b * curl
                };
                // Points with neither coefficient, which the walls hold,
                // keep their value.
                target[k] = if entry.b == 0.0 && entry.a == 0.0 {
                    old
                } else {
                    new
                };
            }
        }
    }

    /// The row's derivative `d` into `out`, its ψ stepped and added.
    #[inline(always)]
    unsafe fn derivative(
        &self,
        d: &Derivative,
        space: &Space,
        f: Shared,
        first: usize,
        [py, pz]: [usize; 2],
        out: &mut [f64],
    ) {
        let len = out.len();
        let (x0, s) = (self.x.start, space.layout.s);
        // The higher and lower points of each difference.
        let (high, low) = match self.electric {
            true => (d.field + first, d.field + first - d.stride),
            false => (d.field + first + d.stride, d.field + first),
        };
        let pml = &space.pml[d.axis];
        let l = d.lattice;
        unsafe {
            let high = std::slice::from_raw_parts(f.get().add(high), len);
            let low = std::slice::from_raw_parts(f.get().add(low), len);
            if d.axis == 0 {
                let inverse = &space.inverse[0][l][x0..x0 + len];
                for k in 0..len {
                    out[k] = (high[k] - low[k]) * inverse[k];
                }
                let Some(psi) = d.psi else { return };
                for stretch in &d.pml_x {
                    for px in stretch.start.max(x0)..stretch.end.min(x0 + len) {
                        let slab = pml.slab[l][px] as usize;
                        let at = psi.get().add(psi_index(0, slab, d.count, [px, py, pz], s));
                        let k = px - x0;
                        *at = pml.b[l][px] * *at + pml.c[l][px] * out[k];
                        out[k] += *at;
                    }
                }
            } else {
                let p = if d.axis == 1 { py } else { pz };
                let inverse = space.inverse[d.axis][l][p];
                for k in 0..len {
                    out[k] = (high[k] - low[k]) * inverse;
                }
                let slab = pml.slab[l][p];
                let Some(psi) = d.psi.filter(|_| slab != NONE) else {
                    return;
                };
                let (b, c) = (pml.b[l][p], pml.c[l][p]);
                let start = psi_index(d.axis, slab as usize, d.count, [x0, py, pz], s);
                if d.axis == 2 {
                    let psi = std::slice::from_raw_parts_mut(psi.get().add(start), len);
                    for k in 0..len {
                        psi[k] = b * psi[k] + c * out[k];
                        out[k] += psi[k];
                    }
                } else {
                    let psi = psi.get().add(start);
                    for (k, out) in out.iter_mut().enumerate() {
                        let at = psi.add(k * d.count);
                        *at = b * *at + c * *out;
                        *out += *at;
                    }
                }
            }
        }
    }
}
