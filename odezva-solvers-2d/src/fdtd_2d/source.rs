//! Plane waves through a total-field/scattered-field box.
//!
//! The box's edges sit two cells inside each open face; along a face that
//! is not open the box reaches the wall, with no edge there. Inside, the
//! grid holds the total field, outside only what the structure scatters,
//! so the PML sees no incident wave. Every update across an edge is
//! corrected by the incident field on the other side.
//!
//! The incident field comes from a 1D grid along the wave's direction,
//! stepped with the main one, whose spacing makes its phase velocity at the
//! center frequency that of the 2D grid along the wave: the waves on both
//! sides of an edge then keep in step and the edges leak little.

use super::{
    bloch::Feed,
    fields::Fields,
    space::{Component, Lattice, Space, position, span},
};

/// An incident component at a point, for one correction or one sample.
#[derive(Debug, Clone, Copy)]
pub(super) struct Tap {
    pub component: Component,
    pub x: f64,
    pub z: f64,
    /// Its array point.
    pub px: usize,
    pub pz: usize,
}

/// Which part of a complex field a real field set holds: Bloch-periodic
/// runs step both, every other run the real one alone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Part {
    #[default]
    Real,
    Imaginary,
}

/// An incident field the grid is corrected by.
pub(super) trait Source {
    /// The incident `tap` now, its `part`: E at E's time, H at H's.
    fn at(&self, tap: Tap, part: Part) -> f64;
}

/// One update across a box edge: `target` at `index` gains
/// `coefficient` times the incident `source`.
#[derive(Debug, Clone, Copy)]
struct Correction {
    target: Component,
    index: usize,
    coefficient: f64,
    source: Tap,
}

/// The total-field box, in doubled indices (node i is 2i, the cell after
/// it 2i + 1): a component is total where both lie in the ranges.
#[derive(Debug, Clone, Copy)]
pub(super) struct Box2 {
    x: (i64, i64),
    z: (i64, i64),
}

impl Box2 {
    /// Two cells inside each open face; unbounded along the others.
    pub fn new(space: &Space, open: [[bool; 2]; 2]) -> Self {
        let range = |line: &super::grid::Line, open: [bool; 2]| {
            (
                if open[0] {
                    2 * (line.first as i64 + 2)
                } else {
                    i64::MIN
                },
                if open[1] {
                    2 * (line.last as i64 - 2)
                } else {
                    i64::MAX
                },
            )
        };
        Self {
            x: range(&space.x, open[0]),
            z: range(&space.z, open[1]),
        }
    }

    /// Whether the box has an edge at all.
    pub fn has_edges(&self) -> bool {
        self.x != (i64::MIN, i64::MAX) || self.z != (i64::MIN, i64::MAX)
    }

    /// Whether `component` at (px, pz) holds the total field.
    pub fn total(&self, component: Component, px: usize, pz: usize) -> bool {
        let (lx, lz) = component.lattice();
        let doubled =
            |lattice: Lattice, p: usize| 2 * (p as i64 - 1) + i64::from(lattice == Lattice::Cell);
        let (x, z) = (doubled(lx, px), doubled(lz, pz));
        self.x.0 <= x && x <= self.x.1 && self.z.0 <= z && z <= self.z.1
    }
}

/// The 1D grid a plane wave's incident field travels on.
#[derive(Debug, Clone)]
pub(super) struct Aux {
    /// Spacing, m.
    delta: f64,
    /// Where its first node lies along the direction, m.
    origin: f64,
    e: Vec<f64>,
    h: Vec<f64>,
    ca: Vec<f64>,
    cb: Vec<f64>,
    da: Vec<f64>,
    db: Vec<f64>,
}

/// Cells of the auxiliary grid's absorbing end.
const AUX_PML: usize = 40;
/// Cells before the first point the box needs and after the last.
const AUX_MARGIN: f64 = 3.0;

impl Aux {
    /// The grid from `start` to `end` along the direction, m, in a medium
    /// of `eps` and `mu`, spaced `delta`.
    pub fn new(start: f64, end: f64, delta: f64, (eps, mu): (f64, f64), dt: f64) -> Self {
        let origin = start - AUX_MARGIN * delta;
        let inner = ((end - origin) / delta).ceil() as usize + AUX_MARGIN as usize;
        let cells = inner + AUX_PML;
        let eta = (mu / eps).sqrt();
        // A graded matched layer reflecting about 10⁻⁸ at normal incidence.
        let sigma_max = (1e8f64).ln() * 4.0 / (2.0 * eta * AUX_PML as f64 * delta);
        let sigma = |position: f64| {
            let depth = ((position - inner as f64) / AUX_PML as f64).clamp(0.0, 1.0);
            sigma_max * depth.powi(3)
        };
        let mut aux = Self {
            delta,
            origin,
            e: vec![0.0; cells + 1],
            h: vec![0.0; cells],
            ca: vec![0.0; cells + 1],
            cb: vec![0.0; cells + 1],
            da: vec![0.0; cells],
            db: vec![0.0; cells],
        };
        for m in 1..cells {
            let loss = sigma(m as f64) * dt / (2.0 * eps);
            aux.ca[m] = (1.0 - loss) / (1.0 + loss);
            aux.cb[m] = dt / eps / (1.0 + loss) / delta;
        }
        for m in 0..cells {
            let loss = sigma(m as f64 + 0.5) * dt / (2.0 * eps);
            aux.da[m] = (1.0 - loss) / (1.0 + loss);
            aux.db[m] = dt / mu / (1.0 + loss) / delta;
        }
        aux
    }

    /// How much earlier the first node sees the wave than `distance` along
    /// the direction does, s.
    pub fn lead(&self, distance: f64, speed: f64) -> f64 {
        (distance - self.origin) / speed
    }

    pub fn step_h(&mut self) {
        for m in 0..self.h.len() {
            self.h[m] = self.da[m] * self.h[m] - self.db[m] * (self.e[m + 1] - self.e[m]);
        }
    }

    /// E to the next step, its first node driven to `value`.
    pub fn step_e(&mut self, value: f64) {
        for m in 1..self.e.len() - 1 {
            self.e[m] = self.ca[m] * self.e[m] - self.cb[m] * (self.h[m] - self.h[m - 1]);
        }
        self.e[0] = value;
    }

    /// E (or H) at `distance` along the direction, linearly interpolated.
    pub fn value(&self, distance: f64, electric: bool) -> f64 {
        let (values, offset) = if electric {
            (&self.e, 0.0)
        } else {
            (&self.h, 0.5)
        };
        let s = (distance - self.origin) / self.delta - offset;
        if s <= 0.0 {
            return values[0];
        }
        let m = s.floor() as usize;
        if m + 1 >= values.len() {
            return 0.0;
        }
        let w = s - m as f64;
        (1.0 - w) * values[m] + w * values[m + 1]
    }
}

/// A plane wave's direction and the fields it carries.
#[derive(Debug, Clone, Copy)]
pub(super) struct Wave {
    /// Unit, (x, z).
    pub direction: (f64, f64),
    /// E's direction, (x, y, z).
    pub e: [f64; 3],
    /// H's direction, k̂ × ê.
    pub h: [f64; 3],
}

impl Wave {
    pub fn new(direction: [f64; 3], e: [f64; 3]) -> Self {
        let k = direction;
        let h = [
            k[1] * e[2] - k[2] * e[1],
            k[2] * e[0] - k[0] * e[2],
            k[0] * e[1] - k[1] * e[0],
        ];
        Self {
            direction: (k[0], k[2]),
            e,
            h,
        }
    }

    pub fn distance(&self, x: f64, z: f64) -> f64 {
        self.direction.0 * x + self.direction.1 * z
    }

    /// The share of the wave's scalar E (or H) in `component`.
    pub fn share(&self, component: Component) -> f64 {
        match component {
            Component::Ex => self.e[0],
            Component::Ey => self.e[1],
            Component::Ez => self.e[2],
            Component::Hx => self.h[0],
            Component::Hy => self.h[1],
            Component::Hz => self.h[2],
        }
    }

    /// The systems it drives.
    pub fn systems(&self) -> (bool, bool) {
        const TINY: f64 = 1e-12;
        (
            self.e[1].abs() > TINY,
            self.e[0].abs() > TINY || self.e[2].abs() > TINY,
        )
    }
}

/// A plane wave being driven: its 1D grid and its scale.
#[derive(Debug, Clone)]
pub(super) enum Incident {
    /// Along its direction.
    Line {
        wave: Wave,
        aux: Aux,
        /// Its amplitude and drive factor, V/m per unit of signal.
        scale: f64,
    },
    /// Along the normal of a Bloch-periodic cell's open faces.
    Bloch(Feed),
}

impl Incident {
    pub fn step_h(&mut self) {
        match self {
            Incident::Line { aux, .. } => aux.step_h(),
            Incident::Bloch(feed) => feed.step_h(),
        }
    }

    /// E to the next step, the grid driven by `value`.
    pub fn step_e(&mut self, value: f64) {
        match self {
            Incident::Line { aux, .. } => aux.step_e(value),
            Incident::Bloch(feed) => feed.step_e(value),
        }
    }
}

impl Source for Incident {
    fn at(&self, tap: Tap, part: Part) -> f64 {
        let (wave, aux, scale) = match self {
            Incident::Line { wave, aux, scale } => (wave, aux, *scale),
            Incident::Bloch(feed) => return feed.at(tap, part),
        };
        if part == Part::Imaginary {
            return 0.0;
        }
        let share = wave.share(tap.component);
        if share == 0.0 {
            return 0.0;
        }
        scale * share * aux.value(wave.distance(tap.x, tap.z), tap.component.electric())
    }
}

/// Every update that crosses the box's edges, for the systems a run steps.
#[derive(Debug, Clone, Default)]
pub(super) struct Corrections {
    e: Vec<Correction>,
    h: Vec<Correction>,
}

impl Corrections {
    /// Across the edges of the plane waves' box.
    pub fn new(space: &Space, fields: &Fields, frame: &Box2) -> Self {
        if !frame.has_edges() {
            return Corrections::default();
        }
        Self::across(
            space,
            fields,
            |component, px, pz| frame.total(component, px, pz),
            |_, _, _| true,
        )
    }

    /// Across where `total` changes, for targets `within`.
    pub fn across(
        space: &Space,
        fields: &Fields,
        total: impl Fn(Component, usize, usize) -> bool,
        within: impl Fn(Component, usize, usize) -> bool,
    ) -> Self {
        let mut corrections = Corrections::default();
        let (nx, nz) = (space.x.len(), space.z.len());
        let (ixn, izn, ixc, izc) = (&space.ixn, &space.izn, &space.ixc, &space.izc);
        use Component::*;
        for target in Component::ALL {
            if !fields.has(target.system()) {
                continue;
            }
            let (lx, lz) = target.lattice();
            let b = &space.seen(target).b;
            for pz in span(lz, nz) {
                for px in span(lx, nx) {
                    let index = space.layout.at(px, pz);
                    if b[index] == 0.0 || !within(target, px, pz) {
                        continue;
                    }
                    // The stencil: neighbor, its p, the curl's coefficient.
                    let stencil: Vec<(Component, usize, usize, f64)> = match target {
                        Ey => vec![
                            (Hx, px, pz, izn[pz]),
                            (Hx, px, pz - 1, -izn[pz]),
                            (Hz, px, pz, -ixn[px]),
                            (Hz, px - 1, pz, ixn[px]),
                        ],
                        Ex => vec![(Hy, px, pz, -izn[pz]), (Hy, px, pz - 1, izn[pz])],
                        Ez => vec![(Hy, px, pz, ixn[px]), (Hy, px - 1, pz, -ixn[px])],
                        Hx => vec![(Ey, px, pz + 1, izc[pz]), (Ey, px, pz, -izc[pz])],
                        Hz => vec![(Ey, px + 1, pz, -ixc[px]), (Ey, px, pz, ixc[px])],
                        Hy => vec![
                            (Ex, px, pz + 1, -izc[pz]),
                            (Ex, px, pz, izc[pz]),
                            (Ez, px + 1, pz, ixc[px]),
                            (Ez, px, pz, -ixc[px]),
                        ],
                    };
                    let inside = total(target, px, pz);
                    for (source, qx, qz, coefficient) in stencil {
                        if total(source, qx, qz) == inside {
                            continue;
                        }
                        let (sx, sz) = source.lattice();
                        let correction = Correction {
                            target,
                            index,
                            coefficient: if inside { 1.0 } else { -1.0 } * b[index] * coefficient,
                            source: Tap {
                                component: source,
                                x: position(&space.x, sx, qx),
                                z: position(&space.z, sz, qz),
                                px: qx,
                                pz: qz,
                            },
                        };
                        if target.electric() {
                            corrections.e.push(correction);
                        } else {
                            corrections.h.push(correction);
                        }
                    }
                }
            }
        }
        corrections
    }

    /// Every point whose incident field a correction takes.
    pub fn taps(&self) -> impl Iterator<Item = Tap> + '_ {
        self.e
            .iter()
            .chain(&self.h)
            .map(|correction| correction.source)
    }

    /// Every point a correction changes: its component and index.
    pub fn targets(&self) -> impl Iterator<Item = (Component, usize)> + '_ {
        self.e
            .iter()
            .chain(&self.h)
            .map(|correction| (correction.target, correction.index))
    }

    /// Each correction's target, E's or H's, in the order of
    /// [`Self::values`].
    pub fn list(&self, electric: bool) -> impl Iterator<Item = (Component, usize)> + '_ {
        let list = if electric { &self.e } else { &self.h };
        list.iter()
            .map(|correction| (correction.target, correction.index))
    }

    /// What each of E's or H's corrections adds now, in the order of
    /// [`Self::list`].
    pub fn values(
        &self,
        electric: bool,
        incident: &[impl Source],
        part: Part,
    ) -> impl Iterator<Item = f64> {
        let list = if electric { &self.e } else { &self.h };
        list.iter().map(move |correction| {
            let value: f64 = incident
                .iter()
                .map(|wave| wave.at(correction.source, part))
                .sum();
            correction.coefficient * value
        })
    }

    pub fn apply_h(&self, fields: &mut Fields, incident: &[impl Source], part: Part) {
        apply(&self.h, fields, incident, part);
    }

    pub fn apply_e(&self, fields: &mut Fields, incident: &[impl Source], part: Part) {
        apply(&self.e, fields, incident, part);
    }
}

fn apply(corrections: &[Correction], fields: &mut Fields, incident: &[impl Source], part: Part) {
    for correction in corrections {
        let value: f64 = incident
            .iter()
            .map(|wave| wave.at(correction.source, part))
            .sum();
        if value != 0.0 {
            fields.component_mut(correction.target)[correction.index] +=
                correction.coefficient * value;
        }
    }
}

/// The auxiliary grid's spacing that gives it the 2D grid's phase velocity
/// along `direction` at `frequency`, with cells `dx` and `dz` and step `dt`
/// in a medium of speed `speed`; never below `speed · dt`, where the 1D
/// grid would turn unstable.
pub(super) fn matched_spacing(
    (ux, uz): (f64, f64),
    (dx, dz): (f64, f64),
    dt: f64,
    speed: f64,
    frequency: f64,
) -> f64 {
    let omega = 2.0 * std::f64::consts::PI * frequency;
    let target = (omega * dt / 2.0).sin() / (speed * dt);
    let floor = speed * dt;
    let fallback = if ux.abs() > uz.abs() { dx } else { dz }.max(floor);
    let two_d = |k: f64| {
        let a = (k * ux * dx / 2.0).sin() / dx;
        let b = (k * uz * dz / 2.0).sin() / dz;
        a * a + b * b - target * target
    };
    let k0 = omega / speed;
    let (mut low, mut high) = (0.5 * k0, 3.0 * k0);
    if !(two_d(low) < 0.0 && two_d(high) > 0.0) {
        return fallback;
    }
    for _ in 0..200 {
        let middle = (low + high) / 2.0;
        if two_d(middle) < 0.0 {
            low = middle;
        } else {
            high = middle;
        }
    }
    let k = (low + high) / 2.0;
    // sin(kΔ/2)/Δ falls from k/2 as Δ grows, to 0 at Δ = 2π/k.
    let one_d = |delta: f64| (k * delta / 2.0).sin() / delta - target;
    let (mut low, mut high) = (1e-9 / k, std::f64::consts::PI / k);
    if !(one_d(low) > 0.0 && one_d(high) < 0.0) {
        return fallback;
    }
    for _ in 0..200 {
        let middle = (low + high) / 2.0;
        if one_d(middle) > 0.0 {
            low = middle;
        } else {
            high = middle;
        }
    }
    ((low + high) / 2.0).max(floor)
}

/// Whether a run of these waves steps the TE and the TM system.
pub(super) fn systems(waves: &[Wave]) -> (bool, bool) {
    waves.iter().fold((false, false), |(te, tm), wave| {
        let (a, b) = wave.systems();
        (te || a, tm || b)
    })
}
