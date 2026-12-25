//! The general update in 3D, for points whose material varies in time, is
//! dispersive or is nonlinear: each a shared [`Point`] that advances D (or
//! B) and recovers E (or H) from it.
//!
//! The fixed loop steps every point, a general one with coefficients at
//! the lowest value its materials take: `x⁺ = a·x + b·s`, where `s` is the
//! curl (−curl for H) with the PML's ψ and the plane waves' corrections.
//! The general step takes that drive back, `s = (x⁺ − a·x) / b`, from the
//! value it kept before, so a point may lie in a PML or on a plane wave's
//! box, and overwrites the loop's value with its own.

use super::{
    ferrite::Ferrite,
    fields::{Fields, Values},
    medium::Materials,
    space::{Component, Space},
};
use crate::{expressions::runtime::ExpressionRuntime, jobs::solver::SolverInput};
use odezva_fdtd::{
    point::{Coefficients, Point, Quantity},
    pool::Pool,
};
use std::sync::Mutex;

pub(super) struct General {
    /// Per [`Component::index`].
    points: [Vec<Point>; 6],
    /// Per [`Component::index`], each array index's place in `points`,
    /// [`NONE`] where it has none; empty for a component without points.
    slots: [Vec<u32>; 6],
    /// Per axis, a runtime over its points' positions, if a material varies.
    runtimes: [Option<ExpressionRuntime>; 3],
    /// Per axis, the runtime's positions (x, y, z), m.
    positions: [Vec<[f64; 3]>; 3],
    time_varying: bool,
    /// The H points in magnetized ferrites, stepped after the others.
    ferrite: Option<Ferrite>,
    /// Per [`Component::index`], whether its ε_r (μ_r) and its
    /// conductivity can change in time, so are evaluated every step.
    refresh: [(bool, bool); 6],
    dt: f64,
}

const NONE: u32 = u32::MAX;

/// Chunks of points per thread.
const TASKS_PER_THREAD: usize = 8;

/// Each thread takes at least this many points: handing them out costs
/// about as much as stepping fewer.
const THREADED_POINTS: usize = 2_048;

/// A task's points and how stepping them went.
type Chunk<'a> = Mutex<(&'a mut [Point], Result<(), String>)>;

/// Runs `update` on every point, split among the pool's threads; the first
/// error in the points' order wins.
fn each(
    pool: &Pool,
    points: &mut [Point],
    update: impl Fn(&mut Point) -> Result<(), String> + Sync,
) -> Result<(), String> {
    let threads = pool.threads().min(points.len() / THREADED_POINTS);
    if threads <= 1 {
        return points.iter_mut().try_for_each(update);
    }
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
    pub fn new(input: &SolverInput, space: &Space, materials: &Materials) -> Result<Self, String> {
        let mut points: [Vec<Point>; 6] = Default::default();
        let mut positions: [Vec<[f64; 3]>; 3] = Default::default();
        for component in Component::ALL {
            let (electric, along) = (component.electric(), component.axis());
            for site in &space.sites[component.index()] {
                // The lowest value each side takes, which the time step
                // allows.
                let lowest: f64 = site
                    .sides
                    .iter()
                    .map(|&(material, weight)| {
                        let medium = &materials.media[material];
                        weight
                            * if electric {
                                medium.eps / super::medium::EPS_0
                            } else {
                                medium.mu / super::medium::MU_0
                            }
                    })
                    .sum();
                points[component.index()].push(Point::new(
                    site.index,
                    site.sides.clone(),
                    positions[along].len(),
                    lowest,
                    electric,
                    &materials.axes[along],
                    space.dt,
                ));
                positions[along].push(site.position);
            }
        }
        let size = space.layout.size();
        let mut slots: [Vec<u32>; 6] = Default::default();
        for (slots, points) in slots.iter_mut().zip(&points) {
            if !points.is_empty() {
                *slots = vec![NONE; size];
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
            let axis = &materials.axes[Component::ALL[k].axis()];
            let varies = |quantity| points[k].iter().any(|point| point.varies(axis, quantity));
            (varies(Quantity::Relative), varies(Quantity::Conductivity))
        });
        let mut general = Self {
            refresh,
            points,
            slots,
            runtimes,
            positions,
            time_varying: materials.axes.iter().any(|axis| axis.time_varying()),
            ferrite: None,
            dt: space.dt,
        };
        general.ferrite = Ferrite::new(space, materials, &general)?;
        // Constant and space-only values once; time-varying ones every step.
        general.evaluate(&space.pool, materials, 0.0, true, true)?;
        general.evaluate(&space.pool, materials, 0.0, false, true)?;
        Ok(general)
    }

    /// Whether the points of `component` change in time.
    pub fn changing(&self, component: Component) -> bool {
        let (relative, conductivity) = self.refresh[component.index()];
        relative || conductivity
    }

    /// The values that change in time of E's points (`electric`) or H's,
    /// as they are now, for a GPU: per point of a changing component, its
    /// ε (μ), dt σ/2 and four coefficients per term.
    pub fn values(&self, electric: bool, values: &mut Vec<f32>) {
        for component in Component::ALL {
            if component.electric() != electric || !self.changing(component) {
                continue;
            }
            for point in &self.points[component.index()] {
                values.push((point.vacuum * point.relative) as f32);
                values.push((self.dt * point.conductivity() / 2.0) as f32);
                for term in point.coefficients() {
                    values.extend(coefficient_words(term));
                }
            }
        }
    }

    /// The points of `component`.
    pub fn points(&self, component: Component) -> &[Point] {
        &self.points[component.index()]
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
            let along = component.axis();
            let axis = &materials.axes[along];
            let runtime = self.runtimes[along].as_ref();
            let positions = &self.positions[along];
            let dt = self.dt;
            each(pool, &mut self.points[component.index()], |point| {
                let [x, y, z] = positions[point.coordinate];
                point.evaluate(axis, runtime, quantity, dt, || {
                    format!("at ({x:.6e}, {y:.6e}, {z:.6e}) m, t = {time:.6e} s")
                })
            })?;
        }
        Ok(())
    }

    /// Keeps E (`electric`) or H of the general points before the fixed
    /// loop overwrites it, and for nonlinear E the squares of the other two
    /// components, each averaged over its four neighbors.
    pub fn keep(&mut self, space: &Space, fields: &Fields, electric: bool) {
        if let (Some(ferrite), false) = (&mut self.ferrite, electric) {
            ferrite.keep(space, fields);
        }
        let strides = space.layout.strides();
        for component in Component::ALL {
            if component.electric() != electric {
                continue;
            }
            let values = fields.component(component);
            let u = component.axis();
            // E_t around E_u: along u at the nodes either side, along t at
            // the cells either side.
            let others: Vec<(Values, [isize; 4])> = (0..3)
                .filter(|&t| t != u)
                .map(|t| {
                    let (su, st) = (strides[u] as isize, strides[t] as isize);
                    (
                        fields.component(Component::along(true, t)),
                        [-su, 0, st - su, st],
                    )
                })
                .collect();
            each(&space.pool, &mut self.points[component.index()], |point| {
                point.next = values.at(point.index);
                if electric && point.nonlinear != (0.0, 0.0) {
                    point.transverse = others
                        .iter()
                        .map(|(other, offsets)| {
                            offsets
                                .iter()
                                .map(|&offset| {
                                    other.at(point.index.wrapping_add_signed(offset)).powi(2)
                                })
                                .sum::<f64>()
                                / 4.0
                        })
                        .sum();
                }
                Ok(())
            })
            .expect("keeping a field cannot fail");
        }
    }

    /// Steps E (`electric`) or H of the general points after the fixed
    /// loop, from the drive it took and the kept values.
    pub fn step(
        &mut self,
        space: &Space,
        fields: &mut Fields,
        electric: bool,
    ) -> Result<(), String> {
        let size = space.layout.size();
        let dt = self.dt;
        for component in Component::ALL {
            if component.electric() != electric {
                continue;
            }
            let points = &mut self.points[component.index()];
            if points.is_empty() {
                continue;
            }
            let base = component.index() * size;
            let values = fields.component(component);
            each(&space.pool, points, |point| {
                let entry = space.entry(component, point.index);
                let drive = (values.at(point.index) - entry.a * point.next) / entry.b;
                point.next = point.step(point.next, dt * drive, dt)?;
                Ok(())
            })?;
            for point in points.iter() {
                fields.set(base + point.index, point.next);
            }
        }
        if let (Some(ferrite), false) = (&mut self.ferrite, electric) {
            ferrite.step(space, fields)?;
        }
        Ok(())
    }

    /// Whether any E point is nonlinear: it reads the other components
    /// around it.
    pub fn nonlinear(&self) -> bool {
        Component::E.iter().any(|c| {
            self.points[c.index()]
                .iter()
                .any(|p| p.nonlinear != (0.0, 0.0))
        })
    }

    /// How many H points lie in magnetized ferrites.
    pub fn ferrite_points(&self) -> usize {
        self.ferrite.as_ref().map_or(0, Ferrite::len)
    }

    /// The general point of `component` at array index `index`, if any.
    pub fn at(&self, component: Component, index: usize) -> Option<&Point> {
        let slot = *self.slots[component.index()].get(index)?;
        (slot != NONE).then(|| &self.points[component.index()][slot as usize])
    }
}

/// A term's four coefficients as a GPU takes them.
pub(super) fn coefficient_words(term: Coefficients) -> [f32; 4] {
    match term {
        Coefficients::Debye { alpha, beta } => [alpha, beta, 0.0, 0.0],
        Coefficients::Pair { alpha, beta } => [alpha.re, alpha.im, beta.re, beta.im],
        Coefficients::Oscillator { a, b, c } => [a, b, c, 0.0],
    }
    .map(|value| value as f32)
}
