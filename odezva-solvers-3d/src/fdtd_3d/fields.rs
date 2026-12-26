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
//!
//! The fields and ψ are kept in double or single precision, and the
//! update steps them in it with its coefficients rounded to it; everything
//! else reads and writes single points in double precision.

use super::{
    general::General,
    space::{Component, Lattice, NONE, Space, span},
    symmetry::Mirror,
    walls::WallState,
};
use std::sync::Arc;

/// The precision the fields are kept and stepped in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Precision {
    Double,
    /// Half the memory and its traffic, rounding as a GPU's update does.
    Single,
}

/// A real number the fields are kept in.
pub(super) trait Real:
    Copy
    + Default
    + PartialEq
    + Send
    + Sync
    + std::fmt::Debug
    + std::ops::Add<Output = Self>
    + std::ops::Sub<Output = Self>
    + std::ops::Mul<Output = Self>
    + std::ops::AddAssign
    + 'static
{
    fn of(value: f64) -> Self;
    fn wide(self) -> f64;
}

impl Real for f64 {
    #[inline(always)]
    fn of(value: f64) -> Self {
        value
    }

    #[inline(always)]
    fn wide(self) -> f64 {
        self
    }
}

impl Real for f32 {
    #[inline(always)]
    fn of(value: f64) -> Self {
        value as f32
    }

    #[inline(always)]
    fn wide(self) -> f64 {
        self as f64
    }
}

/// The update's coefficients in the fields' precision: per table entry a
/// and b, and per axis and lattice the inverse lengths and the CPML's b
/// and c (see [`Space`]).
#[derive(Debug, Clone)]
struct Coefficients<T> {
    ab: Vec<[T; 2]>,
    inverse: [[Vec<T>; 2]; 3],
    pml_b: [[Vec<T>; 2]; 3],
    pml_c: [[Vec<T>; 2]; 3],
}

impl<T: Real> Coefficients<T> {
    fn new(space: &Space) -> Self {
        let round = |values: &[f64]| values.iter().map(|&value| T::of(value)).collect();
        Self {
            ab: space
                .table
                .iter()
                .map(|entry| [T::of(entry.a), T::of(entry.b)])
                .collect(),
            inverse: std::array::from_fn(|axis| {
                std::array::from_fn(|l| round(&space.inverse[axis][l]))
            }),
            pml_b: std::array::from_fn(|axis| {
                std::array::from_fn(|l| round(&space.pml[axis].b[l]))
            }),
            pml_c: std::array::from_fn(|axis| {
                std::array::from_fn(|l| round(&space.pml[axis].c[l]))
            }),
        }
    }
}

/// The fields and ψ in one precision.
#[derive(Debug, Clone)]
struct Arrays<T> {
    f: Vec<T>,
    /// Per component and axis, `3 · c + axis`; empty where the axis has no
    /// PML or is the component's own.
    psi: Vec<Vec<T>>,
    coefficients: Coefficients<T>,
}

#[derive(Debug, Clone)]
enum Storage {
    Double(Arrays<f64>),
    Single(Arrays<f32>),
}

/// Runs `$body` with `$arrays` the storage's arrays, whatever their
/// precision.
macro_rules! arrays {
    ($storage:expr, $arrays:ident => $body:expr) => {
        match $storage {
            Storage::Double($arrays) => $body,
            Storage::Single($arrays) => $body,
        }
    };
}

/// What reads and writes a whole array of fields in either precision.
pub(super) trait Visit {
    type Out;
    fn visit<T: Real>(self, values: &mut [T]) -> Self::Out;
}

#[derive(Debug, Clone)]
pub(super) struct Fields {
    storage: Storage,
    /// Points per component.
    size: usize,
    /// The straight thin wires' currents and charges.
    pub wires: super::oblique::WireState,
    /// A half run's planes: it steps below them and reads its image above.
    mirror: Option<Arc<Mirror>>,
}

/// One component's values, read in double precision.
#[derive(Clone, Copy)]
pub(super) struct Values<'a> {
    data: Data<'a>,
    mirror: Option<(&'a Mirror, Component)>,
}

#[derive(Clone, Copy)]
enum Data<'a> {
    Double(&'a [f64]),
    Single(&'a [f32]),
}

impl Values<'_> {
    #[inline]
    pub fn at(self, index: usize) -> f64 {
        let (index, sign) = match self.mirror {
            Some((mirror, component)) => mirror.fold(component, index),
            None => (index, 1.0),
        };
        sign * match self.data {
            Data::Double(values) => values[index],
            Data::Single(values) => values[index] as f64,
        }
    }
}

/// A raw view of an array that tasks write in disjoint z planes.
struct Shared<T>(*mut T);

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Shared<T> {}

// Tasks write disjoint stretches of z planes; see `Fields::update`.
unsafe impl<T> Send for Shared<T> {}
unsafe impl<T> Sync for Shared<T> {}

impl<T> Shared<T> {
    /// The pointer, through the whole value so that closures capture it
    /// and not the bare pointer.
    fn get(self) -> *mut T {
        self.0
    }
}

impl<T: Real> Arrays<T> {
    fn new(space: &Space) -> Self {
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
                vec![T::default(); count * others]
            })
            .collect();
        Self {
            f: vec![T::default(); 6 * size],
            psi,
            coefficients: Coefficients::new(space),
        }
    }
}

impl Fields {
    pub fn new(space: &Space, precision: Precision) -> Self {
        Self {
            storage: match precision {
                Precision::Double => Storage::Double(Arrays::new(space)),
                Precision::Single => Storage::Single(Arrays::new(space)),
            },
            size: space.layout.size(),
            wires: space.oblique.state(),
            mirror: None,
        }
    }

    /// Makes this a half run below `mirror`'s planes, or a whole one.
    pub fn set_mirror(&mut self, mirror: Option<Arc<Mirror>>) {
        self.mirror = mirror;
    }

    /// The planes a half run steps below.
    pub fn mirror(&self) -> Option<&Mirror> {
        self.mirror.as_deref()
    }

    /// The value at `index` in the array of all six components; above a
    /// half run's planes, its image's.
    #[inline]
    pub fn get(&self, index: usize) -> f64 {
        let (index, sign) = self.fold(index);
        sign * self.value(index)
    }

    /// Where array index `index` is read from, and its sign: itself, or
    /// its image below a half run's planes.
    pub fn fold(&self, index: usize) -> (usize, f64) {
        match &self.mirror {
            Some(mirror) => {
                let component = Component::ALL[index / self.size];
                let (folded, sign) = mirror.fold(component, index % self.size);
                (component.index() * self.size + folded, sign)
            }
            None => (index, 1.0),
        }
    }

    /// The array's value at `index`, not folded.
    #[inline]
    pub fn value(&self, index: usize) -> f64 {
        arrays!(&self.storage, arrays => arrays.f[index].wide())
    }

    #[inline]
    pub fn set(&mut self, index: usize, value: f64) {
        arrays!(&mut self.storage, arrays => arrays.set(index, value))
    }

    /// Adds `value` at `index`, in the fields' precision.
    #[inline]
    pub fn add(&mut self, index: usize, value: f64) {
        arrays!(&mut self.storage, arrays => arrays.add(index, value))
    }

    /// Component `component`'s values.
    pub fn component(&self, component: Component) -> Values<'_> {
        let range = component.index() * self.size..(component.index() + 1) * self.size;
        Values {
            data: match &self.storage {
                Storage::Double(arrays) => Data::Double(&arrays.f[range]),
                Storage::Single(arrays) => Data::Single(&arrays.f[range]),
            },
            mirror: self.mirror.as_deref().map(|mirror| (mirror, component)),
        }
    }

    /// Component `component` at point `index` of its array.
    #[inline]
    pub fn at(&self, component: Component, index: usize) -> f64 {
        let (index, sign) = match &self.mirror {
            Some(mirror) => mirror.fold(component, index),
            None => (index, 1.0),
        };
        sign * self.raw(component, index)
    }

    /// Component `component` at point `index` of its array as stored,
    /// unfolded.
    #[inline]
    pub fn raw(&self, component: Component, index: usize) -> f64 {
        let index = component.index() * self.size + index;
        arrays!(&self.storage, arrays => arrays.f[index].wide())
    }

    #[inline]
    pub fn add_at(&mut self, component: Component, index: usize, value: f64) {
        self.add(component.index() * self.size + index, value);
    }

    /// Hands the whole array, in its precision, to `visit`.
    pub fn visit<V: Visit>(&mut self, visit: V) -> V::Out {
        arrays!(&mut self.storage, arrays => visit.visit(&mut arrays.f))
    }

    /// The whole array in double precision, which a GPU's run keeps on
    /// the CPU.
    pub fn doubles_mut(&mut self) -> &mut [f64] {
        match &mut self.storage {
            Storage::Double(arrays) => &mut arrays.f,
            Storage::Single(_) => panic!("a GPU's run keeps its fields in double precision"),
        }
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
        let mirror = self.mirror.as_deref();
        arrays!(&mut self.storage, arrays => arrays.update(space, false, mirror));
        then(self);
        space.walls.apply(walls, self);
        general.step(space, self, false)?;
        let mirror = self.mirror.as_deref();
        arrays!(&mut self.storage, arrays => arrays.ghosts(space, mirror));
        Ok(())
    }

    /// Steps E; `then` changes it before the borrowing faces add their
    /// part, `general`'s points take their own values and periodic axes
    /// copy it.
    pub fn update_e(
        &mut self,
        space: &Space,
        general: &mut General,
        then: impl FnOnce(&mut Self),
    ) -> Result<(), String> {
        general.keep(space, self, true);
        let mut wires = std::mem::take(&mut self.wires);
        space.oblique.step_current(space.dt, self, &mut wires);
        let mirror = self.mirror.as_deref();
        arrays!(&mut self.storage, arrays => arrays.update(space, true, mirror));
        then(self);
        space.oblique.inject(space, space.dt, self, &mut wires);
        self.wires = wires;
        space.walls.apply_e(space, self);
        general.step(space, self, true)?;
        arrays!(&mut self.storage, arrays => arrays.wrap(space));
        Ok(())
    }

    /// Steps E or H only over `shell`, points near the grid's faces which
    /// hold the background alone.
    pub fn update_shell(&mut self, space: &Space, shell: &Shell) {
        arrays!(&mut self.storage, arrays => arrays.update_shell(space, shell));
    }

    /// Adds these values over `shell` to `to`'s, leaving 0 here.
    pub fn drain_shell(&mut self, to: &mut Fields, space: &Space, shell: &Shell) {
        match (&mut self.storage, &mut to.storage) {
            (Storage::Double(from), Storage::Double(to)) => from.drain_shell(to, space, shell),
            (Storage::Single(from), Storage::Single(to)) => from.drain_shell(to, space, shell),
            _ => panic!("a shell drained between precisions"),
        }
    }

    /// The energy in the grid, J: ½ ε E² + ½ μ H² over every point's dual
    /// cell, general points with their values as they are now and the
    /// energy of nonlinear ones.
    pub fn energy(&self, space: &Space, general: &General) -> f64 {
        let mirror = self.mirror.as_deref();
        arrays!(&self.storage, arrays => arrays.energy(space, general, mirror))
            + space.oblique.energy(&self.wires)
    }
}

impl<T: Real> Arrays<T> {
    #[inline]
    fn set(&mut self, index: usize, value: f64) {
        self.f[index] = T::of(value);
    }

    #[inline]
    fn add(&mut self, index: usize, value: f64) {
        self.f[index] += T::of(value);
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
    fn update(&mut self, space: &Space, electric: bool, mirror: Option<&Mirror>) {
        let layout = space.layout;
        // A half run's z planes end past its plane.
        let planes = mirror
            .and_then(|mirror| mirror.end(2, Lattice::Node))
            .unwrap_or(layout.s[2]);
        let tasks = (space.pool.threads() * 2).min(planes).max(1);
        let f = Shared(self.f.as_mut_ptr());
        let psi: Vec<Shared<T>> = self
            .psi
            .iter_mut()
            .map(|v| Shared(v.as_mut_ptr()))
            .collect();
        let coefficients = &self.coefficients;
        let rows: Vec<RowPlan<T>> = (if electric { Component::E } else { Component::H })
            .into_iter()
            .map(|component| RowPlan::new(space, component, electric, &psi).below(mirror))
            .collect();
        let task = |k: usize| {
            let (z0, z1) = (k * planes / tasks, (k + 1) * planes / tasks);
            let mut dv = vec![T::default(); layout.s[0]];
            let mut dw = vec![T::default(); layout.s[0]];
            for pz in z0..z1 {
                for plan in &rows {
                    if !plan.z.contains(&pz) {
                        continue;
                    }
                    for py in plan.y.clone() {
                        // SAFETY: only this task writes plane pz, and no
                        // task writes the other field.
                        unsafe {
                            let xs = plan.x.clone();
                            plan.row(space, coefficients, f, [py, pz], xs, &mut dv, &mut dw)
                        };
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

    /// Steps `shell`'s rows, its tasks taking stretches of equal work.
    fn update_shell(&mut self, space: &Space, shell: &Shell) {
        let layout = space.layout;
        let f = Shared(self.f.as_mut_ptr());
        let psi: Vec<Shared<T>> = self
            .psi
            .iter_mut()
            .map(|v| Shared(v.as_mut_ptr()))
            .collect();
        let coefficients = &self.coefficients;
        let rows: Vec<RowPlan<T>> = (if shell.electric {
            Component::E
        } else {
            Component::H
        })
        .into_iter()
        .map(|component| RowPlan::new(space, component, shell.electric, &psi))
        .collect();
        let task = |k: usize| {
            let mut dv = vec![T::default(); layout.s[0]];
            let mut dw = vec![T::default(); layout.s[0]];
            for &(r, py, pz, x0, x1) in &shell.units[shell.bounds[k]..shell.bounds[k + 1]] {
                // SAFETY: each row of a component is one unit's, and no
                // task writes the other field.
                unsafe {
                    rows[r as usize].row(
                        space,
                        coefficients,
                        f,
                        [py as usize, pz as usize],
                        x0 as usize..x1 as usize,
                        &mut dv,
                        &mut dw,
                    )
                };
            }
        };
        space.pool.run(shell.bounds.len() - 1, &task);
    }

    fn drain_shell(&mut self, to: &mut Self, space: &Space, shell: &Shell) {
        let layout = space.layout;
        let size = layout.size();
        let (from, into) = (Shared(self.f.as_mut_ptr()), Shared(to.f.as_mut_ptr()));
        let task = |k: usize| {
            for &(r, py, pz, x0, x1) in &shell.units[shell.bounds[k]..shell.bounds[k + 1]] {
                let start = r as usize * size + layout.at([x0 as usize, py as usize, pz as usize]);
                let len = (x1 - x0) as usize;
                // SAFETY: the units are disjoint stretches of both arrays.
                unsafe {
                    let from = std::slice::from_raw_parts_mut(from.get().add(start), len);
                    let to = std::slice::from_raw_parts_mut(into.get().add(start), len);
                    for (to, from) in to.iter_mut().zip(from) {
                        *to += *from;
                        *from = T::default();
                    }
                }
            }
        };
        space.pool.run(shell.bounds.len() - 1, &task);
    }

    /// Fills H's ghost cells on periodic axes with the wrapped cell; they
    /// stay 0 elsewhere. On a magnetic wall that is tangential H's image
    /// across it: the face's E is half a cell's dual, so 0 there gives
    /// the curl the mirrored ghost would give over a whole one.
    ///
    /// A half run's first cells above its planes take their images.
    fn ghosts(&mut self, space: &Space, mirror: Option<&Mirror>) {
        let layout = space.layout;
        let size = layout.size();
        if let Some(mirror) = mirror {
            let strides = layout.strides();
            for component in Component::H {
                let base = component.index() * size;
                // Each axis' points mapped to where the fold reads them,
                // and the sign it takes, so that no point is folded whole.
                let images: [Vec<(usize, f64)>; 3] = std::array::from_fn(|axis| {
                    (0..layout.s[axis])
                        .map(|p| mirror.fold_along(component, axis, p))
                        .collect()
                });
                for (plane, _) in &mirror.planes {
                    let axis = plane.axis;
                    if component.lattice()[axis] != Lattice::Cell {
                        continue;
                    }
                    let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
                    let (source, sign) = images[axis][plane.p];
                    let (target, source) = (plane.p * strides[axis], source * strides[axis]);
                    for (i, &(i_source, i_sign)) in images[a].iter().enumerate() {
                        for (j, &(j_source, j_sign)) in images[b].iter().enumerate() {
                            let at = target + i * strides[a] + j * strides[b];
                            let from = source + i_source * strides[a] + j_source * strides[b];
                            self.f[base + at] = T::of(sign * i_sign * j_sign) * self.f[base + from];
                        }
                    }
                }
            }
        }
        for component in Component::H {
            let lattice = component.lattice();
            for (axis, along) in lattice.into_iter().enumerate() {
                if along != Lattice::Cell {
                    continue;
                }
                let line = &space.lines[axis];
                let n = line.len();
                let base = component.index() * size;
                let copy = |f: &mut Vec<T>, from: usize, to: usize, sign: f64| {
                    for (target, source) in plane_pairs(&layout, axis, to, from) {
                        f[base + target] = T::of(sign) * f[base + source];
                    }
                };
                if line.periodic() {
                    copy(&mut self.f, n - 1, 0, 1.0);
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

    /// A half run's points each stand for their images too.
    fn energy(&self, space: &Space, general: &General, mirror: Option<&Mirror>) -> f64 {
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
                            let value = self.f[base + i].wide();
                            if value == 0.0 {
                                continue;
                            }
                            let volume = space.volume(component, p)
                                * mirror.map_or(1.0, |mirror| mirror.weight(component, p));
                            if volume == 0.0 {
                                continue;
                            }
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

/// Rows near a grid's faces, for one field's components (or every
/// component's, by index), and the tasks' shares of them, of equal work.
pub(super) struct Shell {
    electric: bool,
    /// (component, y, z, x from, x to), the component its place among
    /// the field's or, for every component's, its index.
    units: Vec<(u8, u32, u32, u32, u32)>,
    bounds: Vec<usize>,
}

impl Shell {
    /// E's or H's points within `depth` of the faces: `Some(electric)`;
    /// with `None`, every component's.
    pub fn new(space: &Space, field: Option<bool>, depth: usize) -> Self {
        let n: [usize; 3] = std::array::from_fn(|axis| space.lines[axis].len());
        let components: Vec<Component> = match field {
            Some(true) => Component::E.into_iter().collect(),
            Some(false) => Component::H.into_iter().collect(),
            None => Component::ALL.into_iter().collect(),
        };
        let mut units = Vec::new();
        for (r, component) in components.into_iter().enumerate() {
            let lattice = component.lattice();
            let spans: [std::ops::Range<usize>; 3] =
                std::array::from_fn(|axis| span(lattice[axis], n[axis]));
            let r = if field.is_some() {
                r
            } else {
                component.index()
            };
            for pz in spans[2].clone() {
                for py in spans[1].clone() {
                    for xs in stretches(&spans[0], &spans[1], &spans[2], [py, pz], Some(depth)) {
                        units.push((
                            r as u8,
                            py as u32,
                            pz as u32,
                            xs.start as u32,
                            xs.end as u32,
                        ));
                    }
                }
            }
        }
        // A row costs its points and some more to start.
        let work = |u: &(u8, u32, u32, u32, u32)| (u.4 - u.3) as usize + 16;
        let total: usize = units.iter().map(work).sum();
        let tasks = (space.pool.threads() * 4).clamp(1, units.len().max(1));
        let mut bounds = vec![0];
        let mut done = 0;
        for (i, unit) in units.iter().enumerate() {
            done += work(unit);
            if done * tasks >= bounds.len() * total && bounds.len() < tasks {
                bounds.push(i + 1);
            }
        }
        if *bounds.last().expect("a bound") != units.len() {
            bounds.push(units.len());
        }
        Self {
            electric: field == Some(true),
            units,
            bounds,
        }
    }
}

/// The stretches of the row at (py, pz) to step: the whole of `x`, or with
/// `shell`, its points within that many of the spans' ends.
fn stretches(
    x: &std::ops::Range<usize>,
    y: &std::ops::Range<usize>,
    z: &std::ops::Range<usize>,
    [py, pz]: [usize; 2],
    shell: Option<usize>,
) -> impl Iterator<Item = std::ops::Range<usize>> {
    let near =
        |span: &std::ops::Range<usize>, p: usize, d: usize| p < span.start + d || p + d >= span.end;
    let parts = match shell {
        None => [Some(x.clone()), None],
        Some(d) if near(y, py, d) || near(z, pz, d) || x.len() <= 2 * d => [Some(x.clone()), None],
        Some(d) => [Some(x.start..x.start + d), Some(x.end - d..x.end)],
    };
    parts.into_iter().flatten()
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
struct RowPlan<T> {
    electric: bool,
    /// The component's array.
    base: usize,
    lattice: [Lattice; 3],
    x: std::ops::Range<usize>,
    y: std::ops::Range<usize>,
    z: std::ops::Range<usize>,
    /// The derivatives along v and w: the curl is dv − dw.
    v: Derivative<T>,
    w: Derivative<T>,
}

/// One derivative of a component's update: of the other field's component
/// `field` along `axis`.
struct Derivative<T> {
    axis: usize,
    field: usize,
    stride: usize,
    lattice: usize,
    /// The axis' PML points' ψ, if it has any.
    psi: Option<Shared<T>>,
    count: usize,
    /// Along x, the stretches of the row in the PML.
    pml_x: Vec<std::ops::Range<usize>>,
}

impl<T: Real> RowPlan<T> {
    fn new(space: &Space, component: Component, electric: bool, psi: &[Shared<T>]) -> Self {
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
            lattice,
            x: span(lattice[0], n[0]),
            y: span(lattice[1], n[1]),
            z: span(lattice[2], n[2]),
            // ∂E_w/∂v and ∂E_v/∂w, or H's.
            v: derivative(v, w),
            w: derivative(w, v),
        }
    }

    /// The plan with its spans ending at a half run's planes.
    fn below(mut self, mirror: Option<&Mirror>) -> Self {
        if let Some(mirror) = mirror {
            let lattice = self.lattice;
            for (axis, span) in [&mut self.x, &mut self.y, &mut self.z]
                .into_iter()
                .enumerate()
            {
                if let Some(end) = mirror.end(axis, lattice[axis]) {
                    span.end = span.end.min(end);
                }
            }
        }
        self
    }

    /// Steps the row at (py, pz) over `xs`, `dv` and `dw` scratch rows.
    ///
    /// # Safety
    ///
    /// No other thread may write the row or its ψ, nor the other field.
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    unsafe fn row(
        &self,
        space: &Space,
        coefficients: &Coefficients<T>,
        f: Shared<T>,
        [py, pz]: [usize; 2],
        xs: std::ops::Range<usize>,
        dv: &mut [T],
        dw: &mut [T],
    ) {
        let layout = space.layout;
        let (x0, len) = (xs.start, xs.len());
        let first = layout.at([x0, py, pz]);
        let (dv, dw) = (&mut dv[..len], &mut dw[..len]);
        unsafe {
            self.derivative(&self.v, space, coefficients, f, first, [x0, py, pz], dv);
            self.derivative(&self.w, space, coefficients, f, first, [x0, py, pz], dw);
            let target = std::slice::from_raw_parts_mut(f.get().add(self.base + first), len);
            let places = &space.places[self.base + first..self.base + first + len];
            let table = &coefficients.ab;
            let zero = T::default();
            for k in 0..len {
                let [a, b] = *table.get_unchecked(places[k] as usize);
                let old = target[k];
                let curl = dv[k] - dw[k];
                let new = if self.electric {
                    a * old + b * curl
                } else {
                    a * old - b * curl
                };
                // Points with neither coefficient, which the walls hold,
                // keep their value.
                target[k] = if b == zero && a == zero { old } else { new };
            }
        }
    }

    /// The row's derivative `d` into `out`, its ψ stepped and added.
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    unsafe fn derivative(
        &self,
        d: &Derivative<T>,
        space: &Space,
        coefficients: &Coefficients<T>,
        f: Shared<T>,
        first: usize,
        [x0, py, pz]: [usize; 3],
        out: &mut [T],
    ) {
        let len = out.len();
        let s = space.layout.s;
        // The higher and lower points of each difference.
        let (high, low) = match self.electric {
            true => (d.field + first, d.field + first - d.stride),
            false => (d.field + first + d.stride, d.field + first),
        };
        let pml = &space.pml[d.axis];
        let (pml_b, pml_c) = (
            &coefficients.pml_b[d.axis][d.lattice],
            &coefficients.pml_c[d.axis][d.lattice],
        );
        let l = d.lattice;
        unsafe {
            let high = std::slice::from_raw_parts(f.get().add(high), len);
            let low = std::slice::from_raw_parts(f.get().add(low), len);
            if d.axis == 0 {
                let inverse = &coefficients.inverse[0][l][x0..x0 + len];
                for k in 0..len {
                    out[k] = (high[k] - low[k]) * inverse[k];
                }
                let Some(psi) = d.psi else { return };
                for stretch in &d.pml_x {
                    for px in stretch.start.max(x0)..stretch.end.min(x0 + len) {
                        let slab = pml.slab[l][px] as usize;
                        let at = psi.get().add(psi_index(0, slab, d.count, [px, py, pz], s));
                        let k = px - x0;
                        *at = pml_b[px] * *at + pml_c[px] * out[k];
                        out[k] += *at;
                    }
                }
            } else {
                let p = if d.axis == 1 { py } else { pz };
                let inverse = coefficients.inverse[d.axis][l][p];
                for k in 0..len {
                    out[k] = (high[k] - low[k]) * inverse;
                }
                let slab = pml.slab[l][p];
                let Some(psi) = d.psi.filter(|_| slab != NONE) else {
                    return;
                };
                let (b, c) = (pml_b[p], pml_c[p]);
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
