//! Plane waves through a total-field/scattered-field box.
//!
//! The box's faces sit two cells inside each open face; along a face that
//! is not open the box reaches the wall, with no face there. Inside, the
//! grid holds the total field, outside only what the structure scatters,
//! so the PML sees no incident wave.
//!
//! Every update whose stencil crosses the box takes the incident field on
//! the other side: the corrections are found from the stencil itself, so
//! edges and corners need nothing of their own. The incident field comes
//! from a 1D grid along the wave's direction ([`odezva_fdtd::plane::Aux`]),
//! spaced so that its phase velocity matches the 3D grid's along the wave.

use super::{
    bloch::{BlochWave, Part},
    fields::Fields,
    space::{Component, Lattice, Space, position, span},
};
use odezva_fdtd::{grid::End, plane::Aux};

/// The total-field box: per axis, its first and last node, and whether it
/// has a face at each end; the box takes in all of an axis with none.
#[derive(Debug, Clone, Copy)]
pub(super) struct Frame {
    pub nodes: [[usize; 2]; 3],
    pub faces: [[bool; 2]; 3],
}

impl Frame {
    pub fn new(space: &Space) -> Self {
        let faces = std::array::from_fn(|axis| space.lines[axis].ends.map(|end| end == End::Open));
        Self {
            nodes: std::array::from_fn(|axis| {
                let line = &space.lines[axis];
                [line.first + 2, line.last.saturating_sub(2)]
            }),
            faces,
        }
    }

    /// Whether `component` at `p` holds the total field.
    pub fn total(&self, component: Component, p: [usize; 3]) -> bool {
        let lattice = component.lattice();
        (0..3).all(|axis| {
            let [low, high] = self.nodes[axis].map(|node| node as isize);
            let [has_low, has_high] = self.faces[axis];
            let i = p[axis] as isize - 1;
            let above = !has_low || i >= low;
            let below = !has_high
                || match lattice[axis] {
                    Lattice::Node => i <= high,
                    Lattice::Cell => i < high,
                };
            above && below
        })
    }
}

/// A plane wave's direction and the unit fields it carries.
#[derive(Debug, Clone, Copy)]
pub(super) struct Wave {
    pub direction: [f64; 3],
    pub e: [f64; 3],
    /// k̂ × ê: H for a unit E over the wave impedance.
    pub h: [f64; 3],
}

impl Wave {
    pub fn new(direction: [f64; 3], e: [f64; 3]) -> Self {
        let [kx, ky, kz] = direction;
        let [ex, ey, ez] = e;
        Self {
            direction,
            e,
            h: [ky * ez - kz * ey, kz * ex - kx * ez, kx * ey - ky * ex],
        }
    }

    pub fn distance(&self, at: [f64; 3]) -> f64 {
        (0..3).map(|a| self.direction[a] * at[a]).sum()
    }
}

/// A plane wave during a run: its 1D grid and its scale.
#[derive(Debug, Clone)]
pub(super) struct Incident {
    pub wave: Wave,
    pub aux: Aux,
    pub scale: f64,
}

impl Incident {
    /// Component `component`'s incident value at `at`.
    pub fn at(&self, component: Component, at: [f64; 3]) -> f64 {
        let electric = component.electric();
        let share = if electric { self.wave.e } else { self.wave.h }[component.axis()];
        if share == 0.0 {
            return 0.0;
        }
        self.scale * share * self.aux.value(self.wave.distance(at), electric)
    }
}

/// An update across the box: `target` (in the fields' array) adds
/// `factor` times the incident `source` at `at`.
#[derive(Debug, Clone, Copy)]
pub(super) struct Correction {
    pub target: usize,
    pub source: Component,
    pub at: [f64; 3],
    pub factor: f64,
}

/// The corrections of H's updates and of E's.
#[derive(Debug, Clone, Default)]
pub(super) struct Corrections {
    pub h: Vec<Correction>,
    pub e: Vec<Correction>,
}

/// An update whose stencil crosses from the total field to the scattered
/// one: `target` (in the fields' array) adds `factor` times the incident
/// `source` at point `q`.
#[derive(Debug, Clone, Copy)]
pub(super) struct Crossing {
    pub target: usize,
    pub source: Component,
    pub q: [usize; 3],
    pub factor: f64,
}

/// Every update of points that `near` takes whose stencil reaches across
/// `total`'s edge: H's, then E's.
pub(super) fn crossings(
    space: &Space,
    near: impl Fn([usize; 3]) -> bool,
    total: impl Fn(Component, [usize; 3]) -> bool,
) -> (Vec<Crossing>, Vec<Crossing>) {
    let layout = space.layout;
    let size = layout.size();
    let n: [usize; 3] = std::array::from_fn(|axis| space.lines[axis].len());
    let (mut h, mut e) = (Vec::new(), Vec::new());
    for component in Component::ALL {
        let electric = component.electric();
        let u = component.axis();
        let (v, w) = ((u + 1) % 3, (u + 2) % 3);
        let lattice = component.lattice();
        let list = if electric { &mut e } else { &mut h };
        for pz in span(lattice[2], n[2]) {
            for py in span(lattice[1], n[1]) {
                for px in span(lattice[0], n[0]) {
                    let p = [px, py, pz];
                    if !near(p) {
                        continue;
                    }
                    let i = layout.at(p);
                    let entry = space.entry(component, i);
                    // A conductor's wall takes H's update in its own terms.
                    let wall = space.walls.at(component, i);
                    if entry.b == 0.0 && wall.is_none() {
                        continue;
                    }
                    let inside = total(component, p);
                    // The stencil's terms: (component, its point, the
                    // term's sign in the update's sum, 1 / length).
                    let mut terms = Vec::with_capacity(4);
                    for (field, axis, sign) in [(w, v, 1.0), (v, w, -1.0)] {
                        let source = Component::along(!electric, field);
                        let inverse = space.inverse[axis][lattice[axis].index()][p[axis]];
                        let (near, far) = if electric {
                            let mut back = p;
                            back[axis] -= 1;
                            (p, back)
                        } else {
                            let mut ahead = p;
                            ahead[axis] += 1;
                            (ahead, p)
                        };
                        terms.push((source, near, sign * inverse));
                        terms.push((source, far, -sign * inverse));
                    }
                    let update_sign = if electric { 1.0 } else { -1.0 };
                    for (source, q, weight) in terms {
                        if total(source, q) == inside {
                            continue;
                        }
                        // Inside, the term took a scattered value that
                        // lacks the incident one; outside, a total one
                        // that has it.
                        let side = if inside { 1.0 } else { -1.0 };
                        let factor = match wall {
                            Some(wall) => {
                                let index = layout.at(q);
                                let Some(&(_, _, weight)) = wall
                                    .terms
                                    .iter()
                                    .find(|term| term.0 == source && term.1 == index)
                                else {
                                    continue;
                                };
                                side * wall.b * weight
                            }
                            None => side * update_sign * entry.b * weight,
                        };
                        list.push(Crossing {
                            target: component.index() * size + i,
                            source,
                            q,
                            factor,
                        });
                    }
                }
            }
        }
    }
    (h, e)
}

impl Corrections {
    /// Every update of the grid whose stencil crosses the box.
    pub fn new(space: &Space, frame: &Frame) -> Self {
        // Only points near the box's faces can cross it.
        let near = |p: [usize; 3]| {
            (0..3).any(|axis| {
                let i = p[axis] as isize - 1;
                frame.nodes[axis]
                    .iter()
                    .any(|&face| (i - face as isize).abs() <= 1)
            })
        };
        let (h, e) = crossings(space, near, |component, p| frame.total(component, p));
        let correction = |crossing: Crossing| Correction {
            target: crossing.target,
            source: crossing.source,
            at: std::array::from_fn(|axis| {
                position(
                    &space.lines[axis],
                    crossing.source.lattice()[axis],
                    crossing.q[axis],
                )
            }),
            factor: crossing.factor,
        };
        Self {
            h: h.into_iter().map(correction).collect(),
            e: e.into_iter().map(correction).collect(),
        }
    }

    /// Where the corrections take the incident field.
    pub fn positions(&self) -> impl Iterator<Item = [f64; 3]> + '_ {
        self.h.iter().chain(&self.e).map(|correction| correction.at)
    }

    /// Adds a Bloch-periodic run's waves of part `part`.
    pub fn apply_bloch(list: &[Correction], fields: &mut Fields, waves: &[BlochWave], part: Part) {
        if waves.is_empty() {
            return;
        }
        for correction in list {
            let value: f64 = waves
                .iter()
                .map(|wave| wave.at(correction.source, correction.at, part))
                .sum();
            fields.f[correction.target] += correction.factor * value;
        }
    }
}

/// Corrections with each wave's place in its 1D grid worked out once: the
/// grids' points stay where they are, and only their values change. Each
/// adds the waves' incident `source` at its `at`, in the order of their
/// targets, and each target's in the order of the list.
#[derive(Debug, Clone, Default)]
pub(super) struct Prepared {
    /// Per correction its target, factor and terms' end.
    list: Vec<(usize, f64, usize)>,
    terms: Vec<Term>,
}

/// One wave's part of a correction: `scale` times its 1D grid's values
/// interpolated at m and m + 1, the second weighing `w`, or `scale` times
/// 0 where `m` is `OUTSIDE`.
#[derive(Debug, Clone, Copy)]
struct Term {
    wave: usize,
    electric: bool,
    m: usize,
    w: f64,
    scale: f64,
}

const OUTSIDE: usize = usize::MAX;

impl Prepared {
    pub fn new(list: &[Correction], incident: &[Incident]) -> Self {
        let mut prepared = Self::default();
        let mut order: Vec<&Correction> = list.iter().collect();
        order.sort_by_key(|correction| correction.target);
        for correction in order {
            let electric = correction.source.electric();
            for (index, wave) in incident.iter().enumerate() {
                let shares = if electric { wave.wave.e } else { wave.wave.h };
                let share = shares[correction.source.axis()];
                let stencil = wave
                    .aux
                    .stencil(wave.wave.distance(correction.at), electric);
                let (m, w, scale) = match (share, stencil) {
                    (0.0, _) => (OUTSIDE, 0.0, 0.0),
                    (_, None) => (OUTSIDE, 0.0, wave.scale * share),
                    (_, Some((m, w))) => (m, w, wave.scale * share),
                };
                prepared.terms.push(Term {
                    wave: index,
                    electric,
                    m,
                    w,
                    scale,
                });
            }
            prepared
                .list
                .push((correction.target, correction.factor, prepared.terms.len()));
        }
        prepared
    }

    pub fn apply(&self, fields: &mut Fields, incident: &[Incident]) {
        let mut first = 0;
        for &(target, factor, end) in &self.list {
            let value: f64 = self.terms[first..end]
                .iter()
                .map(|term| {
                    if term.m == OUTSIDE {
                        return term.scale * 0.0;
                    }
                    let (e, h) = incident[term.wave].aux.values();
                    let values = if term.electric { e } else { h };
                    term.scale * ((1.0 - term.w) * values[term.m] + term.w * values[term.m + 1])
                })
                .sum();
            fields.f[target] += factor * value;
            first = end;
        }
    }
}
