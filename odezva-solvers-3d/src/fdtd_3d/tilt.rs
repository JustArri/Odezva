//! Waveguide ports whose line crosses the face at a slant
//! ([design](../../../book/src/design/tilted-ports.md)).
//!
//! The mode of a line along d̂ is the mode of its own cross-section, the
//! plane across d̂, carried along it: E(r) = e(r⊥) e^{−jβ d̂·r}. The port
//! solves it on a grid of its own laid on that cross-section, through the
//! middle of the measuring plane, its media read off the main grid where
//! each point's line along d̂ meets the measuring plane. A point of the
//! face then takes the mode's field at its own place across d̂, with the
//! phase of its way along d̂ from the middle.

use super::{
    modes::{Closure, Section},
    space::{Component, Lattice, Space},
};
use crate::data::{
    excitation::{ExcitationKind, PortRegion},
    model::Model,
};

/// How the PML beyond a tilted port's face continues its line: a point
/// there takes the media of the point back along the line on the face.
#[derive(Debug, Clone)]
pub(super) struct Shear {
    axis: usize,
    face: f64,
    /// +1 beyond a max face, −1 beyond a min face.
    outward: f64,
    /// d̂ over its normal part, without that part.
    slope: [f64; 3],
    /// Per face tangent: its axis and the port's ends, m.
    rect: [(usize, f64, f64); 2],
}

impl Shear {
    /// The tilted ports' of `model`, on a domain of `extent`. Ports whose
    /// direction or region is not a constant are left out: building their
    /// planes refuses them.
    pub fn of_model(model: &Model, extent: &[[f64; 2]; 3]) -> Vec<Self> {
        model
            .excitations
            .iter()
            .filter_map(|excitation| {
                let ExcitationKind::WaveguidePort {
                    face,
                    region,
                    direction: Some(direction),
                    ..
                } = &excitation.kind
                else {
                    return None;
                };
                let d = [
                    direction.x.constant()?,
                    direction.y.constant()?,
                    direction.z.constant()?,
                ];
                let axis = face.axis() as usize;
                let tangential = (0..3)
                    .filter(|&k| k != axis)
                    .map(|k| d[k] * d[k])
                    .sum::<f64>();
                if d[axis].abs() < 1e-9 || tangential.sqrt() < STRAIGHT * norm(d) {
                    return None;
                }
                let mut slope = scale(d, 1.0 / d[axis]);
                slope[axis] = 0.0;
                let tangents = face.tangents();
                let mut rect = [(0, 0.0, 0.0); 2];
                for (t, tangent) in tangents.into_iter().enumerate() {
                    let k = tangent as usize;
                    rect[t] = match region {
                        Some(PortRegion::Rectangle(rectangle)) => (
                            k,
                            rectangle.min.get(tangent)?.constant()?,
                            rectangle.max.get(tangent)?.constant()?,
                        ),
                        _ => (k, extent[k][0], extent[k][1]),
                    };
                }
                let max = !face.is_min();
                Some(Self {
                    axis,
                    face: extent[axis][usize::from(max)],
                    outward: if max { 1.0 } else { -1.0 },
                    slope,
                    rect,
                })
            })
            .collect()
    }

    /// The shift along the face that takes a point at `x` beyond it back
    /// along the line onto it, if it lands on the port.
    pub fn offset(&self, x: [f64; 3]) -> Option<[f64; 3]> {
        let along = x[self.axis] - self.face;
        if along * self.outward <= 0.0 {
            return None;
        }
        let shift = scale(self.slope, -along);
        let y = add(x, shift);
        self.rect
            .iter()
            .all(|&(k, low, high)| y[k] >= low && y[k] <= high)
            .then_some(shift)
    }
}

/// A tilted port's frame and the grid of its line's cross-section.
#[derive(Debug, Clone)]
pub(super) struct Tilt {
    /// Along the line, into the domain; unit.
    pub d: [f64; 3],
    /// The cross-section's axes u and v: (a, b, d̂) right-handed.
    a: [f64; 3],
    b: [f64; 3],
    /// The middle of the port's rectangle on the measuring plane, m.
    pub center: [f64; 3],
    /// cos θ: d̂ against the inward normal.
    pub cosine: f64,
    /// The spacing of a 1D grid that disperses as the main grid does along
    /// d̂: √(Σ d̂ᵢ⁴ Δᵢ²) of the cells at the middle, m.
    pub spacing: f64,
    /// The cross-section grid's first node (along a, along b) and its
    /// spacing, m.
    start: [f64; 2],
    pub step: f64,
    nodes: [usize; 2],
    /// Per face tangent: its axis and the rectangle's ends, m.
    rect: [(usize, f64, f64); 2],
    /// The normal axis and the measuring plane's place on it, m.
    normal: usize,
    plane: f64,
}

/// A mode's fields across the line, on the cross-section's points: the
/// transverse E and H in step, the longitudinal E and H a quarter period
/// ahead (E_d = j·`ed`).
#[derive(Debug, Clone, Default)]
pub(super) struct CrossFields {
    /// E_a at (cell i, node j), E_b at (node i, cell j); H_b and H_a at
    /// the same places.
    ea: Vec<f64>,
    eb: Vec<f64>,
    hb: Vec<f64>,
    ha: Vec<f64>,
    /// At nodes.
    ed: Vec<f64>,
    /// At cells.
    hd: Vec<f64>,
}

/// A mode's field at a point of the face: E and H in step with the wave
/// at the middle, and their parts a quarter period ahead; and the point's
/// way along the line from the middle, m.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct PointField {
    pub e: [f64; 3],
    pub h: [f64; 3],
    pub eq: [f64; 3],
    pub hq: [f64; 3],
    pub tau: f64,
}

/// Its sine below this, a direction is the normal.
const STRAIGHT: f64 = 1e-6;
/// The cosine of the largest tilt, 60°.
const MOST: f64 = 0.5;

impl Tilt {
    /// The frame of a line along `direction` through the port's rectangle
    /// on the measuring plane: per tangent its axis and ends, m. `None`
    /// when the direction is the normal's.
    pub fn new(
        space: &Space,
        name: &str,
        axes: [usize; 3],
        side: f64,
        rect: [(usize, f64, f64); 2],
        plane: f64,
        direction: [f64; 3],
    ) -> Result<Option<Self>, String> {
        let length = norm(direction);
        let mut inward = [0.0; 3];
        inward[axes[0]] = side;
        if length == 0.0 {
            return Err(format!("port '{name}' has a direction of no length"));
        }
        let mut d = scale(direction, 1.0 / length);
        if dot(d, inward) < 0.0 {
            d = scale(d, -1.0);
        }
        let cosine = dot(d, inward);
        if (1.0 - cosine * cosine).max(0.0).sqrt() < STRAIGHT {
            return Ok(None);
        }
        if cosine < MOST - 1e-9 {
            return Err(format!(
                "port '{name}''s line leans {:.1}° off its face's normal, past the 60° a port \
                 takes",
                cosine.clamp(-1.0, 1.0).acos().to_degrees()
            ));
        }
        for &(axis, ..) in &rect {
            if space.lines[axis].periodic() {
                return Err(format!(
                    "port '{name}': a tilted port's face may not be periodic along {}",
                    ["x", "y", "z"][axis]
                ));
            }
        }
        let a = unit(cross(inward, d));
        let b = cross(d, a);
        let mut center = [0.0; 3];
        center[axes[0]] = plane;
        for &(axis, low, high) in &rect {
            center[axis] = 0.5 * (low + high);
        }
        // The rectangle's corners seen along d̂, padded a step for walls.
        let step = rect
            .iter()
            .flat_map(|&(axis, low, high)| {
                let line = &space.lines[axis];
                (0..line.h.len())
                    .filter(move |&k| line.nodes[k + 1] > low && line.nodes[k] < high)
                    .map(move |k| line.h[k])
            })
            .fold(f64::INFINITY, f64::min);
        if !step.is_finite() {
            return Err(format!("port '{name}' spans no cells"));
        }
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        for corner in 0..4 {
            let mut x = center;
            for (t, &(axis, lo, hi)) in rect.iter().enumerate() {
                x[axis] = if corner >> t & 1 == 0 { lo } else { hi };
            }
            let w = sub(x, center);
            for (k, axis) in [a, b].into_iter().enumerate() {
                let s = dot(w, axis);
                low[k] = low[k].min(s);
                high[k] = high[k].max(s);
            }
        }
        let spacing = (0..3)
            .map(|k| {
                let line = &space.lines[k];
                let cell = line
                    .nodes
                    .partition_point(|&node| node <= center[k])
                    .clamp(1, line.h.len())
                    - 1;
                d[k].powi(4) * line.h[cell].powi(2)
            })
            .sum::<f64>()
            .sqrt();
        let start = [low[0] - step, low[1] - step];
        let nodes = [0, 1].map(|k| ((high[k] - low[k]) / step).ceil() as usize + 3);
        Ok(Some(Self {
            d,
            a,
            b,
            center,
            cosine,
            spacing,
            start,
            step,
            nodes,
            rect,
            normal: axes[0],
            plane,
        }))
    }

    /// Refuses a line that leaves the port's rectangle within `depth`, m,
    /// beyond the face: there the PML cuts it, and what it reflects comes
    /// back. `points` are where on the cross-section (along a, along b)
    /// the mode's field matters.
    pub fn check_room(
        &self,
        name: &str,
        face: f64,
        depth: f64,
        points: impl Iterator<Item = [f64; 2]>,
    ) -> Result<(), String> {
        let outward = if self.d[self.normal] > 0.0 { -1.0 } else { 1.0 };
        let mut short = [0.0f64; 2];
        for s in points {
            let Some(y) = self.on_plane(s) else {
                continue;
            };
            // Along the line, back out through the face and `depth` past it.
            let along = (face + outward * depth - y[self.normal]) / self.d[self.normal];
            let x = add(y, scale(self.d, along));
            for (t, &(axis, low, high)) in self.rect.iter().enumerate() {
                short[t] = short[t].max(low - x[axis]).max(x[axis] - high);
            }
        }
        for (t, &(axis, ..)) in self.rect.iter().enumerate() {
            if short[t] > 1e-9 {
                return Err(format!(
                    "port '{name}': its line runs out of the port's side within the PML beyond \
                     its face: give it {:.4} mm more room along {}, or the PML fewer cells",
                    short[t] * 1e3,
                    ["x", "y", "z"][axis]
                ));
            }
        }
        Ok(())
    }

    /// The point of the cross-section at grid indices (i, j), fractional.
    pub fn point(&self, i: f64, j: f64) -> [f64; 2] {
        [self.start[0] + i * self.step, self.start[1] + j * self.step]
    }

    /// The cross-section's axis `t`: a (0) or b (1).
    pub fn axis(&self, t: usize) -> [f64; 3] {
        if t == 0 { self.a } else { self.b }
    }

    /// Where the line through the cross-section's point (along a, along b)
    /// meets the measuring plane, if within the port's rectangle.
    fn on_plane(&self, s: [f64; 2]) -> Option<[f64; 3]> {
        let y = add(self.center, add(scale(self.a, s[0]), scale(self.b, s[1])));
        let along = (self.plane - y[self.normal]) / self.d[self.normal];
        let x = add(y, scale(self.d, along));
        let slack = 1e-9 * self.step;
        self.rect
            .iter()
            .all(|&(axis, lo, hi)| x[axis] >= lo - slack && x[axis] <= hi + slack)
            .then_some(x)
    }

    /// The cross-section's grid, its media read off the main grid where
    /// each point's line meets the measuring plane; outside the port's
    /// rectangle, and on the grid's border, walls.
    pub fn section(&self, space: &Space) -> Section {
        let [nu, nv] = self.nodes;
        let (cu, cv) = (nu - 1, nv - 1);
        let closure = [[Closure::Electric; 2]; 2];
        let mut section = Section::empty([nu, nv], [cu, cv], closure);
        let h = self.step;
        for t in 0..2 {
            let (n, c) = (self.nodes[t], self.nodes[t] - 1);
            section.node_length[t] = vec![h; n];
            section.node_inverse[t] = vec![1.0 / h; n];
            section.cell_length[t] = vec![h; c];
            section.cell_inverse[t] = vec![1.0 / h; c];
        }
        let at = |i: f64, j: f64| [self.start[0] + i * h, self.start[1] + j * h];
        // Each node's ε along the line, `None` in a conductor: off the
        // port's rectangle and on the grid's border too.
        let mut node_eps = vec![None; nu * nv];
        for j in 0..nv {
            for i in 0..nu {
                let border = i == 0 || j == 0 || i + 1 == nu || j + 1 == nv;
                node_eps[i + nu * j] = self
                    .on_plane(at(i as f64, j as f64))
                    .filter(|_| !border)
                    .and_then(|x| medium(space, true, self.d, x));
            }
        }
        // An edge is held where both its nodes are in a conductor, as on the
        // main grid: a held edge beside a free node would leave that node's
        // charge out, and a coaxial line without its TEM mode.
        for c in 0..2 {
            let (ni, nj) = if c == 0 { (cu, nv) } else { (nu, cv) };
            let (along, across) = if c == 0 {
                (self.a, self.b)
            } else {
                (self.b, self.a)
            };
            for j in 0..nj {
                for i in 0..ni {
                    let (s, ends) = if c == 0 {
                        (at(i as f64 + 0.5, j as f64), [(i, j), (i + 1, j)])
                    } else {
                        (at(i as f64, j as f64 + 0.5), [(i, j), (i, j + 1)])
                    };
                    let ends = ends.map(|(i, j)| node_eps[i + nu * j]);
                    let held = ends.iter().all(Option::is_none);
                    let eps = self
                        .on_plane(s)
                        .and_then(|x| medium(space, true, along, x))
                        .or(ends[0])
                        .or(ends[1])
                        .unwrap_or(super::medium::EPS_0);
                    let mu = self
                        .on_plane(s)
                        .and_then(|x| medium(space, false, across, x))
                        .unwrap_or(super::port::MU_0);
                    section.eps[c].push(eps);
                    section.held[c].push(held);
                    section.mu[c].push(mu);
                }
            }
        }
        section.inverse_eps_n = node_eps
            .iter()
            .map(|eps| eps.map_or(0.0, |eps| 1.0 / eps))
            .collect();
        for j in 0..cv {
            for i in 0..cu {
                let mu = self
                    .on_plane(at(i as f64 + 0.5, j as f64 + 0.5))
                    .and_then(|x| medium(space, false, self.d, x))
                    .unwrap_or(super::port::MU_0);
                section.inverse_mu_n.push(1.0 / mu);
            }
        }
        section
    }

    /// A mode's fields across the line from its tangential E (`e`, per
    /// point of each component, 0 where held) and K E (`ke`), at grid
    /// frequency `omega` and wavenumber `kappa`, unscaled.
    pub fn cross(
        &self,
        section: &Section,
        [ea, eb]: [Vec<f64>; 2],
        [ka, kb]: [Vec<f64>; 2],
        omega: f64,
        kappa: f64,
    ) -> CrossFields {
        let [nu, nv] = self.nodes;
        let (cu, cv) = (nu - 1, nv - 1);
        let h = self.step;
        let across = omega * kappa;
        // H_b across E_a is (K E)_a/(ω̃κ), H_a across E_b −(K E)_b/(ω̃κ).
        let hb: Vec<f64> = ka.iter().map(|k| k / across).collect();
        let ha: Vec<f64> = kb.iter().map(|k| -k / across).collect();
        // Gauss: E_d = −j D'·(εE)/(κ ε_d).
        let mut ed = vec![0.0; nu * nv];
        for j in 0..nv {
            for i in 0..nu {
                let inverse = section.inverse_eps_n[i + nu * j];
                if inverse == 0.0 {
                    continue;
                }
                let flux_a = |i: usize| ea[i + cu * j] * section.eps[0][i + cu * j];
                let flux_b = |j: usize| eb[i + nu * j] * section.eps[1][i + nu * j];
                let mut divergence = 0.0;
                if i < cu {
                    divergence += flux_a(i);
                }
                if i > 0 {
                    divergence -= flux_a(i - 1);
                }
                if j < cv {
                    divergence += flux_b(j);
                }
                if j > 0 {
                    divergence -= flux_b(j - 1);
                }
                ed[i + nu * j] = -divergence / h * inverse / kappa;
            }
        }
        // Faraday: H_d = j (∂_a E_b − ∂_b E_a)/(ω̃ μ_d).
        let mut hd = vec![0.0; cu * cv];
        for j in 0..cv {
            for i in 0..cu {
                let curl = (eb[i + 1 + nu * j] - eb[i + nu * j]) / h
                    - (ea[i + cu * (j + 1)] - ea[i + cu * j]) / h;
                hd[i + cu * j] = curl * section.inverse_mu_n[i + cu * j] / omega;
            }
        }
        CrossFields {
            ea,
            eb,
            hb,
            ha,
            ed,
            hd,
        }
    }

    /// The mode's field at the main grid's point `x`.
    pub fn field(&self, fields: &CrossFields, x: [f64; 3]) -> PointField {
        let w = sub(x, self.center);
        let s = [dot(w, self.a), dot(w, self.b)];
        let [nu, nv] = self.nodes;
        let (cu, cv) = (nu - 1, nv - 1);
        let read = |values: &[f64], count: [usize; 2], offset: [f64; 2]| {
            bilinear(
                values,
                count,
                [0, 1].map(|k| (s[k] - self.start[k]) / self.step - offset[k]),
            )
        };
        let ea = read(&fields.ea, [cu, nv], [0.5, 0.0]);
        let hb = read(&fields.hb, [cu, nv], [0.5, 0.0]);
        let eb = read(&fields.eb, [nu, cv], [0.0, 0.5]);
        let ha = read(&fields.ha, [nu, cv], [0.0, 0.5]);
        let ed = read(&fields.ed, [nu, nv], [0.0, 0.0]);
        let hd = read(&fields.hd, [cu, cv], [0.5, 0.5]);
        PointField {
            e: add(scale(self.a, ea), scale(self.b, eb)),
            h: add(scale(self.a, ha), scale(self.b, hb)),
            eq: scale(self.d, ed),
            hq: scale(self.d, hd),
            tau: dot(w, self.d),
        }
    }

    /// Whether the main grid's point `x` lies on the port's rectangle,
    /// along the face's tangents.
    pub fn covers(&self, x: [f64; 3]) -> bool {
        let slack = 1e-9 * self.step;
        self.rect
            .iter()
            .all(|&(axis, lo, hi)| x[axis] >= lo - slack && x[axis] <= hi + slack)
    }
}

/// The main grid's medium for a field along `direction` at `x`: ε (or μ)
/// of the components, weighted by the direction's squares; `None` for E
/// that conductors hold.
fn medium(space: &Space, electric: bool, direction: [f64; 3], x: [f64; 3]) -> Option<f64> {
    let (mut value, mut weight, mut held) = (0.0, 0.0, 0.0);
    for (axis, along) in direction.into_iter().enumerate() {
        let share = along * along;
        if share < 1e-12 {
            continue;
        }
        let component = Component::along(electric, axis);
        let lattice = component.lattice();
        let mut p = [0; 3];
        for k in 0..3 {
            p[k] = nearest(&space.lines[k], lattice[k], x[k]) + 1;
        }
        let index = space.layout.at(p);
        let entry = space.entry(component, index);
        if electric {
            let open = space.walls.share(component, index);
            if entry.b == 0.0 || open < 0.5 {
                held += share;
                continue;
            }
            value += share * entry.value;
        } else {
            value += share * entry.value * space.walls.open(component, index);
        }
        weight += share;
    }
    (held <= 0.5 && weight > 0.0).then_some(value / weight)
}

/// The index of the node or cell of `line` nearest `x`.
pub(super) fn nearest(line: &odezva_fdtd::grid::Line, lattice: Lattice, x: f64) -> usize {
    let count = match lattice {
        Lattice::Node => line.nodes.len(),
        Lattice::Cell => line.h.len(),
    };
    let at = |k: usize| match lattice {
        Lattice::Node => line.nodes[k],
        Lattice::Cell => line.center(k),
    };
    let (mut low, mut high) = (0, count - 1);
    while high - low > 1 {
        let mid = (low + high) / 2;
        if at(mid) <= x {
            low = mid;
        } else {
            high = mid;
        }
    }
    if (x - at(low)).abs() <= (x - at(high)).abs() {
        low
    } else {
        high
    }
}

/// `values` on a grid of `count` points (first index fastest) at the
/// fractional index `f`; 0 outside.
fn bilinear(values: &[f64], count: [usize; 2], f: [f64; 2]) -> f64 {
    let i0 = f.map(f64::floor);
    let t = [f[0] - i0[0], f[1] - i0[1]];
    let mut sum = 0.0;
    for (di, wi) in [(0, 1.0 - t[0]), (1, t[0])] {
        for (dj, wj) in [(0, 1.0 - t[1]), (1, t[1])] {
            let (i, j) = (i0[0] as isize + di, i0[1] as isize + dj);
            if i < 0 || j < 0 || i >= count[0] as isize || j >= count[1] as isize {
                continue;
            }
            sum += wi * wj * values[i as usize + count[0] * j as usize];
        }
    }
    sum
}

pub(super) fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] + b[i])
}

pub(super) fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

pub(super) fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    a.map(|v| v * s)
}

pub(super) fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

fn unit(a: [f64; 3]) -> [f64; 3] {
    scale(a, 1.0 / norm(a))
}
