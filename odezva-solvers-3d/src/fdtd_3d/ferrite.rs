//! Magnetized ferrites: the H points in a ferrite carry its magnetization
//! m (A/m), which moves across the bias b as
//!
//! ```text
//! dm/dt = b × (ω₀ m − ω_m h + α dm/dt),   B = μ₀ (μ_r h + w m)
//! ```
//!
//! w being the share of the point's dual cell the ferrite fills. A point
//! holds one component of m and of h; b × needs the other two, which it
//! takes from the four nearest points of each, weighted
//! ¼ √(V_j w_j / V_i w_i) so that the coupling is antisymmetric in the
//! energy's inner product, and only from points in a ferrite, so that m's
//! pull on h and h's on m stay each other's mirror.
//!
//! m steps by the trapezoid rule, with h at the two H steps around it: the
//! H loop steps as if m held still, and m's change Δ takes back
//! κ Δ from H, κ = μ₀ w b / dt with b the loop's coefficient of the curl.
//! Every point's Δ depends on its neighbors', so they are found together
//! by fixed-point iteration, which contracts by at most about
//! dt (ω₀ + ω_m κ) / 2 + α.

use super::{
    fields::Fields,
    general::General,
    medium::{MU_0, Materials},
    space::{Component, Lattice, Space, span},
};
use odezva_fdtd::{grid::Line, medium::Gyrotropy};
use std::collections::HashMap;

pub(super) struct Ferrite {
    /// Per point: its component and array index.
    points: Vec<(Component, usize)>,
    /// μ₀ w / dt.
    share: Vec<f64>,
    gyrotropy: Vec<Gyrotropy>,
    /// Per point, its neighbors `links[start[k]..start[k + 1]]`: (point,
    /// its weight in the average times the bias component that b × gives
    /// it, so that a point's b × A v is the sum over its links.
    /// weight).
    start: Vec<u32>,
    links: Vec<(u32, f64)>,
    m: Vec<f64>,
    /// H before the loop's step.
    kept: Vec<f64>,
    dt: f64,
}

/// The fixed-point iteration contracts by at most about this much.
const CONTRACTION: f64 = 0.8;

/// Δ to this fraction of its largest value.
const TOLERANCE: f64 = 1e-13;

const ITERATIONS: usize = 200;

/// Below this many points one thread steps them all.
const THREADED_POINTS: usize = 16_384;

/// A raw view of an array that tasks write in disjoint stretches.
struct Shared<T>(*mut T);

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Shared<T> {}

unsafe impl<T> Send for Shared<T> {}
unsafe impl<T> Sync for Shared<T> {}

impl<T> Shared<T> {
    /// The pointer, through the whole value so that closures capture it
    /// and not the bare pointer.
    fn get(self) -> *mut T {
        self.0
    }
}

/// Samples per axis of a dual cell, for the share a ferrite fills.
const SAMPLES: [f64; 3] = [1.0 / 6.0, 0.5, 5.0 / 6.0];

/// Where a point's dual cell starts and ends along a line, m.
fn dual(line: &Line, lattice: Lattice, p: usize) -> (f64, f64) {
    match lattice {
        Lattice::Cell => (line.nodes[p - 1], line.nodes[p]),
        Lattice::Node => line.dual_span(p - 1),
    }
}

/// Point p of `component`, taken across a periodic axis' end to the point
/// it copies, or None outside the lattice.
fn wrapped(space: &Space, component: Component, mut p: [usize; 3]) -> Option<[usize; 3]> {
    for (axis, lattice) in component.lattice().into_iter().enumerate() {
        let line = &space.lines[axis];
        let n = line.len();
        let span = span(lattice, n);
        if span.contains(&p[axis]) {
            continue;
        }
        if !line.periodic() {
            return None;
        }
        // The period is n − 1 cells, as node n is node 1 again.
        let period = n - 1;
        p[axis] = if p[axis] < span.start {
            p[axis].wrapping_add(period)
        } else {
            p[axis] - period
        };
        if !span.contains(&p[axis]) {
            return None;
        }
    }
    Some(p)
}

impl Ferrite {
    /// The ferrite points of `space`, if it has any; `general` holds the
    /// points that take the general update, which no ferrite may reach.
    pub fn new(
        space: &Space,
        materials: &Materials,
        general: &General,
    ) -> Result<Option<Self>, String> {
        let list = &materials.axes[0].list;
        let boxes: Vec<[f64; 6]> = materials
            .objects
            .iter()
            .filter(|(_, _, material)| list[*material].ferrite.is_some())
            .map(|(_, bounds, _)| *bounds)
            .collect();
        if boxes.is_empty() {
            return Ok(None);
        }
        let n: [usize; 3] = std::array::from_fn(|axis| space.lines[axis].len());
        let mut found: HashMap<(usize, usize), u32> = HashMap::new();
        let mut points = Vec::new();
        let mut fill: Vec<(f64, usize, f64)> = Vec::new();
        let mut places: Vec<[usize; 3]> = Vec::new();
        for component in Component::H {
            let lattice = component.lattice();
            for bounds in &boxes {
                let ranges: [Vec<usize>; 3] = std::array::from_fn(|axis| {
                    span(lattice[axis], n[axis])
                        .filter(|&p| {
                            let (low, high) = dual(&space.lines[axis], lattice[axis], p);
                            high >= bounds[axis] && low <= bounds[axis + 3]
                        })
                        .collect()
                });
                for &pz in &ranges[2] {
                    for &py in &ranges[1] {
                        for &px in &ranges[0] {
                            let p = [px, py, pz];
                            let index = space.layout.at(p);
                            if found.contains_key(&(component.index(), index)) {
                                continue;
                            }
                            let cell: [(f64, f64); 3] = std::array::from_fn(|axis| {
                                dual(&space.lines[axis], lattice[axis], p[axis])
                            });
                            let mut hits: HashMap<usize, usize> = HashMap::new();
                            for fz in SAMPLES {
                                for fy in SAMPLES {
                                    for fx in SAMPLES {
                                        let at: [f64; 3] = std::array::from_fn(|a| {
                                            let (low, high) = cell[a];
                                            low + [fx, fy, fz][a] * (high - low)
                                        });
                                        let material = materials.at(at);
                                        if list[material].ferrite.is_some() {
                                            *hits.entry(material).or_default() += 1;
                                        }
                                    }
                                }
                            }
                            let Some((&material, &count)) = hits
                                .iter()
                                .max_by_key(|&(&m, &c)| (c, std::cmp::Reverse(m)))
                            else {
                                continue;
                            };
                            if general.at(component, index).is_some() {
                                return Err(format!(
                                    "ferrite '{}' touches a material whose permeability is \
                                     dispersive or varies in time; keep them apart",
                                    list[material].name
                                ));
                            }
                            let share = count as f64 / SAMPLES.len().pow(3) as f64;
                            found.insert((component.index(), index), points.len() as u32);
                            points.push((component, index));
                            places.push(p);
                            fill.push((share, material, space.volume(component, p)));
                        }
                    }
                }
            }
        }
        let gyrotropy: Vec<Gyrotropy> = fill
            .iter()
            .map(|&(_, material, _)| list[material].ferrite.expect("a ferrite"))
            .collect();
        let mut start = vec![0u32];
        let mut links = Vec::new();
        for (k, &(component, _)) in points.iter().enumerate() {
            let u = component.axis();
            let (w, _, volume) = fill[k];
            let b = gyrotropy[k].bias;
            for other in Component::H {
                let t = other.axis();
                if t == u {
                    continue;
                }
                // (b × v)_u = b_{u+1} v_{u+2} − b_{u+2} v_{u+1}.
                let cross = if t == (u + 2) % 3 {
                    b[(u + 1) % 3]
                } else {
                    -b[(u + 2) % 3]
                };
                for (du, dt) in [(0, 0), (-1, 0), (0, 1), (-1, 1)] {
                    let mut p = places[k];
                    p[u] = p[u].wrapping_add_signed(du);
                    p[t] = p[t].wrapping_add_signed(dt);
                    let Some(p) = wrapped(space, other, p) else {
                        continue;
                    };
                    if let Some(&j) = found.get(&(other.index(), space.layout.at(p))) {
                        let (wj, _, vj) = fill[j as usize];
                        links.push((j, cross * 0.25 * (vj * wj / (volume * w)).sqrt()));
                    }
                }
            }
            start.push(links.len() as u32);
        }
        let dt = space.dt;
        let share: Vec<f64> = fill.iter().map(|&(w, _, _)| MU_0 * w / dt).collect();
        let worst = points
            .iter()
            .zip(&share)
            .zip(&gyrotropy)
            .map(|((&(component, index), share), g)| {
                let kappa = share * space.entry(component, index).b;
                dt / 2.0 * (g.larmor + g.magnetization * kappa) + g.damping
            })
            .fold(0.0, f64::max);
        if worst >= CONTRACTION {
            return Err(format!(
                "a ferrite's damping or frequencies are too large for the time step \
                 (dt (ω₀ + ω_m) / 2 + α reaches {worst:.3}, above {CONTRACTION})"
            ));
        }
        let count = points.len();
        Ok(Some(Self {
            points,
            share,
            gyrotropy,
            start,
            links,
            m: vec![0.0; count],
            kept: vec![0.0; count],
            dt,
        }))
    }

    /// How many H points it holds.
    pub fn len(&self) -> usize {
        self.points.len()
    }

    /// Keeps H before the loop steps it.
    pub fn keep(&mut self, space: &Space, fields: &Fields) {
        let size = space.layout.size();
        for (kept, &(component, index)) in self.kept.iter_mut().zip(&self.points) {
            *kept = fields.get(component.index() * size + index);
        }
    }

    /// Steps m with H after the loop, and takes its change back from H.
    pub fn step(&mut self, space: &Space, fields: &mut Fields) -> Result<(), String> {
        let size = space.layout.size();
        let dt = self.dt;
        let count = self.points.len();
        let mut kappa = vec![0.0; count];
        let mut rest = vec![0.0; count];
        let mut beta = vec![0.0; count];
        let mut loop_h = vec![0.0; count];
        for k in 0..count {
            let (component, index) = self.points[k];
            let g = &self.gyrotropy[k];
            loop_h[k] = fields.get(component.index() * size + index);
            kappa[k] = self.share[k] * space.entry(component, index).b;
            rest[k] =
                dt * g.larmor * self.m[k] - dt / 2.0 * g.magnetization * (loop_h[k] + self.kept[k]);
            beta[k] = dt / 2.0 * (g.larmor + g.magnetization * kappa[k]) + g.damping;
        }
        let mut delta = vec![0.0; count];
        let mut next = vec![0.0; count];
        let tasks = if count < THREADED_POINTS {
            1
        } else {
            space.pool.threads().max(1)
        };
        let mut partial = vec![(0.0f64, 0.0f64); tasks];
        let mut converged = false;
        // What each point gives its neighbors, rest + β Δ, as Δ stands.
        let mut offered = rest.clone();
        for _ in 0..ITERATIONS {
            let (out, sums) = (Shared(next.as_mut_ptr()), Shared(partial.as_mut_ptr()));
            let (given, delta_now) = (&offered, &delta);
            let task = |t: usize| {
                let (mut change, mut largest) = (0.0f64, 0.0f64);
                let (begin, end) = (t * count / tasks, (t + 1) * count / tasks);
                for (k, &now) in delta_now.iter().enumerate().take(end).skip(begin) {
                    let links = &self.links[self.start[k] as usize..self.start[k + 1] as usize];
                    let value: f64 = links.iter().map(|&(j, c)| c * given[j as usize]).sum();
                    change = change.max((value - now).abs());
                    largest = largest.max(value.abs());
                    // SAFETY: each task writes its own stretch of `next`.
                    unsafe { *out.get().add(k) = value };
                }
                // SAFETY: each task writes its own partial.
                unsafe { *sums.get().add(t) = (change, largest) };
            };
            if tasks == 1 {
                task(0);
            } else {
                space.pool.run(tasks, &task);
            }
            std::mem::swap(&mut delta, &mut next);
            let (change, largest) = partial
                .iter()
                .fold((0.0f64, 0.0f64), |(a, b), &(c, d)| (a.max(c), b.max(d)));
            if change <= TOLERANCE * largest {
                converged = true;
                break;
            }
            for k in 0..count {
                offered[k] = rest[k] + beta[k] * delta[k];
            }
        }
        if !converged {
            return Err("a ferrite's magnetization did not converge in its step".into());
        }
        for k in 0..count {
            let (component, index) = self.points[k];
            self.m[k] += delta[k];
            fields.set(
                component.index() * size + index,
                loop_h[k] - kappa[k] * delta[k],
            );
        }
        Ok(())
    }
}
