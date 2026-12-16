//! The general update in 2D, for points whose material varies in time, is
//! dispersive or is nonlinear: each a shared [`Point`] that advances D (or
//! B) and recovers E (or H) from it.
//!
//! The fixed loop steps every point; then each general point is stepped
//! again from the field it had before and the curl at it, and overwrites
//! the loop's value. General points never lie in a PML, so their curl needs
//! no correction. Points are split among the fixed loop's threads.

use super::{
    fields::{Fields, threads},
    medium::{EPS_0, MU_0, Materials},
    space::{Component, Space},
};
use crate::{expressions::runtime::ExpressionRuntime, jobs::solver::SolverInput};
use odezva_fdtd::{
    point::{Point, Quantity},
    pool::Pool,
};
use std::sync::Mutex;

/// Which axis's materials a component sees: 0, 1, 2 for x, y, z.
fn axis(component: Component) -> usize {
    use Component::*;
    match component {
        Ex | Hx => 0,
        Ey | Hy => 1,
        Ez | Hz => 2,
    }
}

pub(super) struct General {
    /// Per [`Component::index`].
    points: [Vec<Point>; 6],
    /// Per [`Component::index`], each grid index's place in `points`,
    /// [`NONE`] where it has none; empty for a component without points.
    slots: [Vec<u32>; 6],
    /// Per axis, a runtime over its points' positions, if a material varies.
    runtimes: [Option<ExpressionRuntime>; 3],
    /// Per axis, the runtime's positions (x, y, z), m.
    positions: [Vec<[f64; 3]>; 3],
    time_varying: bool,
    /// Per [`Component::index`], whether its ε_r (μ_r) and its
    /// conductivity can change in time, so are evaluated every step.
    refresh: [(bool, bool); 6],
    dt: f64,
    threads: usize,
}

const NONE: u32 = u32::MAX;

/// A field array the general points write to from several threads, each
/// at its own index.
#[derive(Clone, Copy)]
struct Out(*mut f64);

// Points have distinct indices, so no two threads write the same value,
// and nothing reads the array during the pass.
unsafe impl Sync for Out {}

impl Out {
    /// # Safety
    /// `index` is in the array and no other thread writes it.
    unsafe fn write(self, index: usize, value: f64) {
        unsafe { *self.0.add(index) = value };
    }
}

/// A task's points and how stepping them went.
type Chunk<'a> = Mutex<(&'a mut [Point], Result<(), String>)>;

/// Chunks of points per thread.
const TASKS_PER_THREAD: usize = 8;

/// Each thread takes at least this many points: handing them out costs
/// about as much as stepping fewer.
const THREADED_POINTS: usize = 2_048;

/// Runs `update` on every point, split among `threads`; the first error
/// in the points' order wins.
fn each(
    pool: &Pool,
    points: &mut [Point],
    threads: usize,
    update: impl Fn(&mut Point) -> Result<(), String> + Sync,
) -> Result<(), String> {
    let threads = threads.min(points.len() / THREADED_POINTS);
    if threads <= 1 {
        return points.iter_mut().try_for_each(update);
    }
    // Several chunks per thread, taken as threads free up: cores differ in
    // speed, and equal shares would wait for the slowest.
    let size = points.len().div_ceil(threads * TASKS_PER_THREAD);
    let chunks: Vec<Chunk> = points
        .chunks_mut(size)
        .map(|chunk| Mutex::new((chunk, Ok(()))))
        .collect();
    pool.run(chunks.len(), &|k| {
        let mut guard = chunks[k].lock().expect("a chunk of points");
        let (chunk, result) = &mut *guard;
        *result = chunk.iter_mut().try_for_each(&update);
    });
    chunks
        .into_iter()
        .try_for_each(|chunk| chunk.into_inner().expect("a chunk of points").1)
}

impl General {
    /// The general points of the components `fields` steps.
    pub fn new(
        input: &SolverInput,
        space: &Space,
        materials: &Materials,
        fields: &Fields,
    ) -> Result<Self, String> {
        let mut points: [Vec<Point>; 6] = Default::default();
        let mut positions: [Vec<[f64; 3]>; 3] = Default::default();
        for component in Component::ALL {
            if !fields.has(component.system()) {
                continue;
            }
            let seen = space.seen(component);
            let electric = component.electric();
            let vacuum = if electric { EPS_0 } else { MU_0 };
            let along = axis(component);
            for site in &space.sites[component.index()] {
                if seen.fixed[site.index] {
                    continue;
                }
                let [x, z] = site.position;
                points[component.index()].push(Point::new(
                    site.index,
                    site.sides.clone(),
                    positions[along].len(),
                    seen.value[site.index] / vacuum,
                    electric,
                    materials.along(component),
                    space.dt,
                ));
                positions[along].push([x, 0.0, z]);
            }
        }
        let mut slots: [Vec<u32>; 6] = Default::default();
        for (slots, points) in slots.iter_mut().zip(&points) {
            if !points.is_empty() {
                *slots = vec![NONE; space.layout.size()];
                for (k, point) in points.iter().enumerate() {
                    slots[point.index] = k as u32;
                }
            }
        }
        let mut runtimes: [Option<ExpressionRuntime>; 3] = Default::default();
        for (along, runtime) in runtimes.iter_mut().enumerate() {
            if !positions[along].is_empty() {
                *runtime =
                    materials.axes[along].runtime(input, positions[along].iter().copied())?;
            }
        }
        let refresh = std::array::from_fn(|k| {
            let component = Component::ALL
                .into_iter()
                .find(|component| component.index() == k)
                .expect("a component per index");
            let varies = |quantity| {
                points[k]
                    .iter()
                    .any(|point| point.varies(materials.along(component), quantity))
            };
            (varies(Quantity::Relative), varies(Quantity::Conductivity))
        });
        let mut general = Self {
            refresh,
            points,
            slots,
            runtimes,
            positions,
            time_varying: materials.axes.iter().any(|axis| axis.time_varying()),
            dt: space.dt,
            threads: threads(space),
        };
        // Constant and space-only values once; time-varying ones every step.
        general.evaluate(&space.pool, materials, 0.0, true, true)?;
        general.evaluate(&space.pool, materials, 0.0, false, true)?;
        Ok(general)
    }

    /// Before the H update to `time` = t + dt/2: μ_r of H points and σ of
    /// E points at that time.
    pub fn half_step(
        &mut self,
        space: &Space,
        materials: &Materials,
        time: f64,
    ) -> Result<(), String> {
        if self.time_varying {
            self.evaluate(&space.pool, materials, time, true, false)?;
        }
        Ok(())
    }

    /// Before the E update to `time` = t + dt: ε_r of E points and σ_m of
    /// H points, for the next H update centered on it.
    pub fn whole_step(
        &mut self,
        space: &Space,
        materials: &Materials,
        time: f64,
    ) -> Result<(), String> {
        if self.time_varying {
            self.evaluate(&space.pool, materials, time, false, false)?;
        }
        Ok(())
    }

    fn evaluate(
        &mut self,
        pool: &Pool,
        materials: &Materials,
        time: f64,
        half: bool,
        all: bool,
    ) -> Result<(), String> {
        for (along, runtime) in self.runtimes.iter_mut().enumerate() {
            if let Some(runtime) = runtime {
                materials.axes[along].evaluate(runtime, time)?;
            }
        }
        for component in Component::ALL {
            let quantity = match (component.electric(), half) {
                (true, true) | (false, false) => Quantity::Conductivity,
                (true, false) | (false, true) => Quantity::Relative,
            };
            let (relative, conductivity) = self.refresh[component.index()];
            let refresh = match quantity {
                Quantity::Relative => relative,
                Quantity::Conductivity => conductivity,
            };
            if !(all || refresh) {
                continue;
            }
            let along = axis(component);
            let axis_materials = &materials.axes[along];
            let runtime = self.runtimes[along].as_ref();
            let positions = &self.positions[along];
            let dt = self.dt;
            each(
                pool,
                &mut self.points[component.index()],
                self.threads,
                |point| {
                    let position = positions[point.coordinate];
                    point.evaluate(axis_materials, runtime, quantity, dt, || {
                        format!("{}, t = {time:.6e} s", axis_materials.place(position))
                    })
                },
            )?;
        }
        Ok(())
    }

    /// Keeps the E (`electric`) or H of the general points before the
    /// fixed loop overwrites it, and for nonlinear Eₓ and E_z the square of
    /// the other, averaged over its four neighbors.
    pub fn keep(&mut self, space: &Space, fields: &Fields, electric: bool) {
        let sx = space.layout.sx;
        for component in Component::ALL {
            if component.electric() != electric {
                continue;
            }
            let values = fields.component(component);
            // Eₓ at (cell p, node q) has E_z at nodes p − 1, p and cells
            // q, q + 1 around it; E_z at (node p, cell q) has Eₓ at cells
            // p, p + 1 and nodes q − 1, q.
            let neighbors: Option<(&[f64], [isize; 4])> = match component {
                Component::Ex => Some((&fields.ez, [-1, 0, sx as isize - 1, sx as isize])),
                Component::Ez => Some((&fields.ex, [0, 1, -(sx as isize), 1 - sx as isize])),
                _ => None,
            };
            let points = &mut self.points[component.index()];
            each(&space.pool, points, self.threads, |point| {
                point.next = values[point.index];
                if let Some((other, offsets)) = neighbors
                    && point.nonlinear != (0.0, 0.0)
                {
                    point.transverse = offsets
                        .iter()
                        .map(|offset| other[point.index.wrapping_add_signed(*offset)].powi(2))
                        .sum::<f64>()
                        / 4.0;
                }
                Ok(())
            })
            .expect("keeping a field cannot fail");
        }
    }

    /// Whether a point is nonlinear.
    pub fn nonlinear(&self) -> bool {
        self.points
            .iter()
            .flatten()
            .any(|point| point.nonlinear != (0.0, 0.0))
    }

    /// E of the general points from H at t + dt/2 and the kept E.
    pub fn step_e(&mut self, space: &Space, fields: &mut Fields) -> Result<(), String> {
        let sx = space.layout.sx;
        let dt = self.dt;
        let (ixn, izn) = (&space.ixn, &space.izn);
        let (hx, hy, hz) = (&fields.hx, &fields.hy, &fields.hz);
        for (component, values) in [
            (Component::Ex, &mut fields.ex),
            (Component::Ey, &mut fields.ey),
            (Component::Ez, &mut fields.ez),
        ] {
            let points = &mut self.points[component.index()];
            if points.is_empty() {
                continue;
            }
            let out = Out(values.as_mut_ptr());
            each(&space.pool, points, self.threads, |point| {
                let i = point.index;
                let (p, q) = (i % sx, i / sx);
                let curl = match component {
                    Component::Ey => (hx[i] - hx[i - sx]) * izn[q] - (hz[i] - hz[i - 1]) * ixn[p],
                    Component::Ex => -(hy[i] - hy[i - sx]) * izn[q],
                    _ => (hy[i] - hy[i - 1]) * ixn[p],
                };
                point.next = point.step(point.next, dt * curl, dt)?;
                // Each point writes its own index only.
                unsafe { out.write(i, point.next) };
                Ok(())
            })?;
        }
        Ok(())
    }

    /// H of the general points from E at t and the kept H.
    pub fn step_h(&mut self, space: &Space, fields: &mut Fields) -> Result<(), String> {
        let sx = space.layout.sx;
        let dt = self.dt;
        let (ixc, izc) = (&space.ixc, &space.izc);
        let (ex, ey, ez) = (&fields.ex, &fields.ey, &fields.ez);
        for (component, values) in [
            (Component::Hx, &mut fields.hx),
            (Component::Hy, &mut fields.hy),
            (Component::Hz, &mut fields.hz),
        ] {
            let points = &mut self.points[component.index()];
            if points.is_empty() {
                continue;
            }
            let out = Out(values.as_mut_ptr());
            each(&space.pool, points, self.threads, |point| {
                let i = point.index;
                let (p, q) = (i % sx, i / sx);
                let curl = match component {
                    Component::Hx => (ey[i + sx] - ey[i]) * izc[q],
                    Component::Hz => -(ey[i + 1] - ey[i]) * ixc[p],
                    _ => -(ex[i + sx] - ex[i]) * izc[q] + (ez[i + 1] - ez[i]) * ixc[p],
                };
                point.next = point.step(point.next, dt * curl, dt)?;
                // Each point writes its own index only.
                unsafe { out.write(i, point.next) };
                Ok(())
            })?;
        }
        Ok(())
    }

    /// The general point of `component` at grid index `index`, if any.
    pub fn at(&self, component: Component, index: usize) -> Option<&Point> {
        let slot = *self.slots[component.index()].get(index)?;
        (slot != NONE).then(|| &self.points[component.index()][slot as usize])
    }

    /// `component`'s general points.
    pub fn points(&self, component: Component) -> &[Point] {
        &self.points[component.index()]
    }
}
