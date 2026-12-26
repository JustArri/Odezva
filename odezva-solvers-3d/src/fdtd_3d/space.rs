//! The 3D Yee grid: the shared axes ([`odezva_fdtd::grid`]) along x, y and
//! z, the six components' lattices, and what each point's update takes.
//!
//! Every array is laid out `px + sx · (py + sy · pz)`, with one ghost layer
//! below each axis as the axes describe. A component lies on cells along
//! its own axis and on nodes along the others (E), or on nodes along its
//! own axis and cells along the others (H).
//!
//! Each point's update takes a and b (x ← a·x ± b·curl) from a table of
//! distinct pairs, by its place in it: few points differ, and the layout is
//! the one a GPU kernel reads. Entry 0 holds E at 0: perfect conductors
//! and walls.

use super::{
    medium::{EPS_0, MU_0, Materials},
    tilt::Shear,
    walls::Walls,
};
use crate::{
    data::{
        shapes::{Outline, Solid},
        transform::Affine,
    },
    jobs::solver::SolverInput,
};
use odezva_fdtd::{
    grid::{End, Line},
    pool::Pool,
};
use std::{collections::HashMap, ops::Range, sync::Mutex};

/// Where a component lies along one axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lattice {
    Node,
    Cell,
}

impl Lattice {
    pub fn index(self) -> usize {
        match self {
            Lattice::Node => 0,
            Lattice::Cell => 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Component {
    Ex,
    Ey,
    Ez,
    Hx,
    Hy,
    Hz,
}

impl Component {
    pub const ALL: [Component; 6] = [
        Component::Ex,
        Component::Ey,
        Component::Ez,
        Component::Hx,
        Component::Hy,
        Component::Hz,
    ];
    pub const E: [Component; 3] = [Component::Ex, Component::Ey, Component::Ez];
    pub const H: [Component; 3] = [Component::Hx, Component::Hy, Component::Hz];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn electric(self) -> bool {
        self.index() < 3
    }

    /// The axis it points along: 0, 1 or 2 for x, y or z.
    pub fn axis(self) -> usize {
        self.index() % 3
    }

    /// The component of the same field along `axis`.
    pub fn along(electric: bool, axis: usize) -> Component {
        Component::ALL[axis + if electric { 0 } else { 3 }]
    }

    pub fn lattice(self) -> [Lattice; 3] {
        let own = self.axis();
        std::array::from_fn(|axis| match (self.electric(), axis == own) {
            (true, true) | (false, false) => Lattice::Cell,
            (true, false) | (false, true) => Lattice::Node,
        })
    }
}

/// The p a lattice holds on an axis of `n` nodes.
pub(super) fn span(lattice: Lattice, n: usize) -> Range<usize> {
    match lattice {
        Lattice::Node => 1..n + 1,
        Lattice::Cell => 1..n,
    }
}

/// Where point p of a lattice lies, m.
pub(super) fn position(line: &Line, lattice: Lattice, p: usize) -> f64 {
    match lattice {
        Lattice::Node => line.nodes[p - 1],
        Lattice::Cell => line.center(p - 1),
    }
}

/// The index of an array point: `px + sx · (py + sy · pz)`.
#[derive(Debug, Clone, Copy)]
pub(super) struct Layout {
    pub s: [usize; 3],
}

impl Layout {
    pub fn size(&self) -> usize {
        self.s[0] * self.s[1] * self.s[2]
    }

    pub fn at(&self, [px, py, pz]: [usize; 3]) -> usize {
        px + self.s[0] * (py + self.s[1] * pz)
    }

    /// The point at `index`, as [`Layout::at`] numbers them.
    pub fn point(&self, index: usize) -> [usize; 3] {
        let [sx, sy, _] = self.s;
        [index % sx, (index / sx) % sy, index / (sx * sy)]
    }

    /// How far apart neighbors along each axis are.
    pub fn strides(&self) -> [usize; 3] {
        [1, self.s[0], self.s[0] * self.s[1]]
    }
}

/// One update's coefficients, and what the recording reads back: ε (or μ)
/// and σ (or σ_m) of the point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Entry {
    pub a: f64,
    pub b: f64,
    pub value: f64,
    pub sigma: f64,
}

/// The CPML along one axis: per lattice, each p's coefficients (ψ ←
/// b·ψ + c·∂, ∂ already divided by κ), its place among the axis' PML
/// points, `NONE` outside, and its stretch κ.
#[derive(Debug, Clone)]
pub(super) struct AxisPml {
    pub b: [Vec<f64>; 2],
    pub c: [Vec<f64>; 2],
    pub slab: [Vec<u32>; 2],
    pub count: [usize; 2],
    pub kappa: [Vec<f64>; 2],
}

pub(super) const NONE: u32 = u32::MAX;

/// What sizes the grid's materials and absorbers.
pub(super) struct SpaceSettings {
    pub subpixel: usize,
    pub threads: Option<usize>,
    /// Where the CPML's shift takes over, Hz.
    pub pml_shift_frequency: f64,
    /// The highest frequency, Hz, up to which lossy metals' impedances
    /// hold.
    pub max_frequency: f64,
    /// The band's center, Hz, where a point that lossy and other materials
    /// share takes their mean.
    pub center_frequency: f64,
    /// Whether to list the lossy points, for an energy balance.
    pub lossy: bool,
    /// A matched loss in the PML, as a share of its σ: Bloch-periodic
    /// runs damp the evanescent fields there that a CPML alone lets grow.
    pub pml_loss: f64,
    /// Where devices (ports, sources, elements) end, m: a wire that ends
    /// at one is joined there, not free.
    pub joints: Vec<[f64; 3]>,
    /// Each device's two ends, m: a straight wire joins one there.
    pub devices: Vec<([f64; 3], [f64; 3])>,
}

/// A point of [`Space::sides`] with no material.
pub(super) const NO_SIDE: u16 = u16::MAX;

pub(super) struct Space {
    pub lines: [Line; 3],
    pub layout: Layout,
    pub dt: f64,
    /// Per component, each point's place in `table`, at `c · size + i`.
    pub places: Vec<u32>,
    pub table: Vec<Entry>,
    /// Per component, the material each point's value belongs to, at
    /// `c · size + i`: for an E held in a conductor that conductor, for one
    /// a conductor cuts the material of its open part, else the material at
    /// the point; [`NO_SIDE`] where none was found.
    pub sides: Vec<u16>,
    /// Per axis and lattice, 1 / length at each p: the dual length at
    /// nodes, the cell at cells; 0 at ghosts.
    pub inverse: [[Vec<f64>; 2]; 3],
    /// Per axis and lattice, the length at each p.
    pub length: [[Vec<f64>; 2]; 3],
    pub pml: [AxisPml; 3],
    /// Where conductors' walls cut H.
    pub walls: Walls,
    /// Thin wires off the mesh lines.
    pub oblique: super::oblique::Oblique,
    /// Per component, the points that take the general update.
    pub sites: [Vec<Site>; 6],
    /// Per component, the points whose materials are lossy, for the
    /// energy balance.
    pub lossy: [Vec<LossSite>; 6],
    pub pool: Pool,
    /// Whether this is a subgridded run's fine box, whose faces the coarse
    /// grid carries on: a plane wave's and a far field's boxes lie inside
    /// them, as inside a domain's open faces.
    pub boxed: bool,
}

/// A point whose material can take energy from the field.
#[derive(Debug, Clone)]
pub(super) struct LossSite {
    pub index: usize,
    pub p: [usize; 3],
    /// The lossy materials of its dual cell with their shares, summing to 1.
    pub shares: Vec<(usize, f64)>,
    /// Whether it carries a conduction current.
    pub conduction: bool,
    /// Whether it has a dispersive polarization.
    pub dispersive: bool,
}

/// A point whose dual cell reaches a material that varies in time, is
/// dispersive or is nonlinear: it takes the general update.
#[derive(Debug, Clone)]
pub(super) struct Site {
    pub index: usize,
    /// `(material, fill fraction)` of its dual cell, conductors left out.
    pub sides: Vec<(usize, f64)>,
    /// (x, y, z), m.
    pub position: [f64; 3],
}

/// What a point's dual cell holds.
#[derive(Debug, Clone)]
enum Fill {
    /// A perfect conductor: E held at 0, H in vacuum.
    Conductor,
    One(usize),
    /// Several materials, conductors left out, with their shares and how
    /// much the point's axis lies across their interface (0 to 1).
    Mixed {
        shares: Vec<(usize, f64)>,
        across: f64,
    },
}

impl Fill {
    fn sides(&self) -> Vec<(usize, f64)> {
        match self {
            Fill::Conductor => Vec::new(),
            Fill::One(material) => vec![(*material, 1.0)],
            Fill::Mixed { shares, .. } => shares.clone(),
        }
    }

    /// The sides without a list.
    fn each_side(&self) -> impl Iterator<Item = (usize, f64)> + '_ {
        let (one, shares) = match self {
            Fill::Conductor => (None, &[][..]),
            Fill::One(material) => (Some((*material, 1.0)), &[][..]),
            Fill::Mixed { shares, .. } => (None, &shares[..]),
        };
        one.into_iter().chain(shares.iter().copied())
    }
}

/// What a z plane's points take, as [`Space::average`] finds them.
#[derive(Default)]
struct Plane {
    /// Each distinct entry, in the order the points first take it.
    entries: Vec<Entry>,
    sites: Vec<(Component, Site)>,
    lossy: Vec<(Component, LossSite)>,
    varying: Vec<(Component, usize, Fill, [f64; 3])>,
}

/// A point's update once its fill is known, or what is still to find.
enum Found {
    Entry(Entry),
    Site(Site, Entry),
    /// Values that vary in space, to be read at its position.
    Varying(Fill, [f64; 3]),
}

/// The CPML's grading: σ and κ rise as the depth cubed.
const PML_ORDER: f64 = 3.0;
/// κ at the CPML's outer end. Stretching the layer is what keeps it from
/// feeding waves near a waveguide's cutoff, whose fields barely move
/// along the layer: with κ = 1, metal walls and a scatterer let them grow
/// without end.
const PML_KAPPA: f64 = 15.0;

/// Points' dual cells are sampled this many times along each axis (and
/// once at their corners and middle) to tell one material from several.
const PROBES: [f64; 3] = [0.0, 0.5, 1.0];

/// Samples along an E edge that may be partly outside a conductor, as the
/// walls take them.
const EDGE_SAMPLES: usize = 32;

/// The time step on `lines` at `courant` of the 3D Courant limit on the
/// smallest cells, for the fastest material.
pub(super) fn time_step(lines: &[Line; 3], materials: &Materials, courant: f64) -> f64 {
    let fastest = materials
        .media
        .iter()
        .filter(|medium| !medium.pec)
        .map(|medium| 1.0 / (medium.eps * medium.mu).sqrt())
        .fold(0.0, f64::max)
        .max(f64::MIN_POSITIVE);
    let smallest = |line: &Line| line.h.iter().copied().fold(f64::INFINITY, f64::min);
    let sum: f64 = lines.iter().map(|line| smallest(line).powi(-2)).sum();
    courant / (fastest * sum.sqrt())
}

impl Space {
    pub fn new(
        input: &SolverInput,
        lines: [Line; 3],
        materials: &Materials,
        settings: &SpaceSettings,
        courant: f64,
    ) -> Result<Self, String> {
        let layout = Layout {
            s: std::array::from_fn(|axis| lines[axis].len() + 1),
        };
        let size = layout.size();
        let threads = settings.threads.unwrap_or_else(|| automatic_threads(size));
        let pool = Pool::new(threads);

        let inverse: [[Vec<f64>; 2]; 3] = std::array::from_fn(|axis| {
            [Lattice::Node, Lattice::Cell].map(|lattice| {
                lengths(&lines[axis], lattice)
                    .into_iter()
                    .map(|length| if length > 0.0 { 1.0 / length } else { 0.0 })
                    .collect()
            })
        });
        let length = std::array::from_fn(|axis| {
            [Lattice::Node, Lattice::Cell].map(|lattice| lengths(&lines[axis], lattice))
        });

        let dt = time_step(&lines, materials, courant);
        if !(dt.is_finite() && dt > 0.0) {
            return Err("the grid gives no stable time step".into());
        }

        let pml: [AxisPml; 3] =
            std::array::from_fn(|axis| axis_pml(&lines[axis], dt, settings.pml_shift_frequency));
        // Derivatives in the PML divide by its stretch κ.
        let mut inverse = inverse;
        for (axis, pml) in pml.iter().enumerate() {
            for l in 0..2 {
                for (inverse, kappa) in inverse[axis][l].iter_mut().zip(&pml.kappa[l]) {
                    *inverse /= kappa;
                }
            }
        }

        let mut space = Self {
            lines,
            layout,
            dt,
            places: vec![0; 6 * size],
            sides: vec![NO_SIDE; 6 * size],
            table: vec![Entry {
                a: 0.0,
                b: 0.0,
                value: EPS_0,
                sigma: 0.0,
            }],
            inverse,
            length,
            pml,
            walls: Walls::default(),
            oblique: Default::default(),
            sites: Default::default(),
            lossy: Default::default(),
            pool,
            boxed: false,
        };
        space.average(
            input,
            materials,
            settings.subpixel.max(1),
            settings.lossy,
            2.0 * std::f64::consts::PI * settings.center_frequency,
        )?;
        space.resistive(materials)?;
        if settings.pml_loss > 0.0 {
            space.pml_loss(settings.pml_loss);
        }
        space.walls();
        // Points the walls hold at 0 take no update.
        for component in Component::ALL {
            let base = component.index() * size;
            let places = &space.places;
            space.sites[component.index()].retain(|site| places[base + site.index] != 0);
            space.lossy[component.index()].retain(|site| places[base + site.index] != 0);
        }
        let junctions = super::oblique::junctions(materials);
        let joints: Vec<[f64; 3]> = settings.joints.iter().chain(&junctions).copied().collect();
        space.walls = Walls::new(
            &mut space,
            materials,
            settings.subpixel > 1,
            courant,
            settings.max_frequency,
            &joints,
        )?;
        space.hold_closed_edges(input, super::walls::MARGIN / (courant * courant));
        space.oblique = super::oblique::Oblique::new(
            &space,
            materials,
            &settings.devices,
            &junctions,
            settings.max_frequency,
        )?;
        Ok(space)
    }

    /// Continues the conformal walls into the PML, which steps Yee's update
    /// on the staircase, as the media they are there (see `walls`): each E
    /// on an open face, or in the PML beyond it, takes its counterpart's
    /// medium on the face over the counterpart's open share (ε Δ/ℓ), or is
    /// held at 0 where the walls close the counterpart whole; each H beyond
    /// the face across it takes its counterpart's times its open area
    /// (μ A/Δ²). Every edge so keeps one length in all its faces, and the
    /// update its energy, and a guide enters the PML unchanged. An H along
    /// a PML's axis keeps its own: there a small μ, which a cut face gives,
    /// let the PML grow late (a PML's media must not be too anisotropic).
    /// Beyond a tilted port's face the counterpart lies back along its
    /// line, where an H's edges need not be its counterpart's: its area is
    /// floored by its own edges' shares as the walls floor theirs (by
    /// `limit`), so the step holds.
    fn hold_closed_edges(&mut self, input: &SolverInput, limit: f64) {
        let extent: [[f64; 2]; 3] = std::array::from_fn(|axis| {
            let line = &self.lines[axis];
            [line.nodes[line.first], line.nodes[line.last]]
        });
        let shears = Shear::of_model(input.model, &extent);
        let size = self.layout.size();
        let n: [usize; 3] = std::array::from_fn(|axis| self.lines[axis].len());
        let mut held = Vec::new();
        let mut media = Vec::new();
        // Each E's share as its medium carries it, by its place.
        let mut shares: HashMap<usize, f64> = HashMap::new();
        for component in Component::E.into_iter().chain(Component::H) {
            let electric = component.electric();
            let lattice = component.lattice();
            for pz in span(lattice[2], n[2]) {
                for py in span(lattice[1], n[1]) {
                    for px in span(lattice[0], n[0]) {
                        let p = [px, py, pz];
                        let mut q = p;
                        let mut beyond = false;
                        let mut axes = [false; 3];
                        for axis in 0..3 {
                            let line = &self.lines[axis];
                            let node = lattice[axis] == Lattice::Node;
                            let (low, high) = if node {
                                (line.first + 1, line.last + 1)
                            } else {
                                (line.first + 1, line.last)
                            };
                            let open = line.ends.map(|end| end == End::Open);
                            let on_face = node && electric;
                            if (open[0] && (p[axis] < low || (on_face && p[axis] == low)))
                                || (open[1] && (p[axis] > high || (on_face && p[axis] == high)))
                            {
                                beyond = true;
                                axes[axis] = true;
                                q[axis] = p[axis].clamp(low, high);
                            }
                        }
                        if !beyond {
                            continue;
                        }
                        let x: [f64; 3] = std::array::from_fn(|axis| {
                            position(&self.lines[axis], lattice[axis], p[axis])
                        });
                        let shift = shears.iter().find_map(|shear| shear.offset(x));
                        if let Some(shift) = shift {
                            for axis in 0..3 {
                                let line = &self.lines[axis];
                                let at =
                                    (x[axis] + shift[axis]).clamp(extent[axis][0], extent[axis][1]);
                                let nearest = super::tilt::nearest(line, lattice[axis], at) + 1;
                                q[axis] = if q[axis] == p[axis] { nearest } else { q[axis] };
                            }
                        }
                        let (index, counterpart) = (self.layout.at(p), self.layout.at(q));
                        if !electric {
                            if axes[component.axis()] {
                                continue;
                            }
                            let u = component.axis();
                            let (v, w) = ((u + 1) % 3, (u + 2) % 3);
                            let strides = self.layout.strides();
                            let cell = Lattice::Cell.index();
                            let (inv_v, inv_w) =
                                (self.inverse[v][cell][p[v]], self.inverse[w][cell][p[w]]);
                            let edge = |e: usize, at: usize| {
                                let place = Component::along(true, e).index() * size + at;
                                shares.get(&place).copied().unwrap_or(1.0)
                            };
                            let cut = inv_v * (edge(w, index) + edge(w, index + strides[v]))
                                + inv_w * (edge(v, index) + edge(v, index + strides[w]));
                            let floor = if shift.is_some() {
                                cut / (limit * 2.0 * (inv_v + inv_w))
                            } else {
                                0.0
                            };
                            let open = self.walls.open(component, counterpart).max(floor).min(1.0);
                            if open != 1.0 {
                                let entry = self.entry(component, counterpart);
                                media.push((
                                    component,
                                    index,
                                    entry.value * open,
                                    entry.sigma * open,
                                ));
                            }
                            continue;
                        }
                        let place = component.index() * size + index;
                        if self.walls.closed(component, counterpart) {
                            held.push(place);
                            shares.insert(place, 0.0);
                            continue;
                        }
                        // An E on the face the walls step at its share has
                        // its own medium already.
                        let scale = self.walls.share(component, index)
                            / self.walls.cut_share(component, counterpart);
                        shares.insert(place, 1.0 / scale);
                        if scale != 1.0 {
                            let entry = self.entry(component, counterpart);
                            media.push((
                                component,
                                index,
                                entry.value * scale,
                                entry.sigma * scale,
                            ));
                        }
                    }
                }
            }
        }
        for (component, index, value, sigma) in media {
            self.set_entry(component, index, value, sigma);
        }
        for place in held {
            self.places[place] = 0;
        }
    }

    /// Adds a loss of `share` of the PML's σ, as a rate σ/ε₀ shared by E
    /// and H, to every point inside the PML.
    fn pml_loss(&mut self, share: f64) {
        let eta_0 = (MU_0 / EPS_0).sqrt();
        let rate = |line: &Line, position: f64| {
            let depth = line.pml_depth(position);
            if depth <= 0.0 {
                return 0.0;
            }
            let n = line.len();
            let h = if position < line.nodes[line.first] {
                line.h[0]
            } else {
                line.h[n - 2]
            };
            share * 0.8 * (PML_ORDER + 1.0) / (eta_0 * h) * depth.powf(PML_ORDER) / EPS_0
        };
        let size = self.layout.size();
        let n: [usize; 3] = std::array::from_fn(|axis| self.lines[axis].len());
        // Each base entry with each loss becomes one new entry.
        let mut added = HashMap::new();
        for component in Component::ALL {
            let lattice = component.lattice();
            let base = component.index() * size;
            let rates: [Vec<f64>; 3] = std::array::from_fn(|axis| {
                (0..=n[axis])
                    .map(|p| {
                        let line = &self.lines[axis];
                        if span(lattice[axis], n[axis]).contains(&p) {
                            rate(line, position(line, lattice[axis], p))
                        } else {
                            0.0
                        }
                    })
                    .collect()
            });
            for pz in span(lattice[2], n[2]) {
                for py in span(lattice[1], n[1]) {
                    for px in span(lattice[0], n[0]) {
                        let loss = (rates[0][px] + rates[1][py] + rates[2][pz]) * self.dt / 2.0;
                        if loss == 0.0 {
                            continue;
                        }
                        let i = base + self.layout.at([px, py, pz]);
                        let place = self.places[i];
                        let entry = self.table[place as usize];
                        if entry.b == 0.0 {
                            continue;
                        }
                        let table = &mut self.table;
                        self.places[i] =
                            *added.entry((place, loss.to_bits())).or_insert_with(|| {
                                // a = (1 − s)/(1 + s), b = (dt/ε)/(1 + s): s
                                // grows by the loss.
                                let s = (1.0 - entry.a) / (1.0 + entry.a);
                                let step = entry.b * (1.0 + s);
                                table.push(Entry {
                                    a: (1.0 - s - loss) / (1.0 + s + loss),
                                    b: step / (1.0 + s + loss),
                                    ..entry
                                });
                                (table.len() - 1) as u32
                            });
                    }
                }
            }
        }
    }

    /// Fills each component's places with its dual cell's material,
    /// averaged where materials meet; points in general materials become
    /// sites, and values that vary in space are read at each point.
    fn average(
        &mut self,
        input: &SolverInput,
        materials: &Materials,
        subpixel: usize,
        keep_lossy: bool,
        omega: f64,
    ) -> Result<(), String> {
        let layout = self.layout;
        let dt = self.dt;
        let lines = &self.lines;
        let extent: [[f64; 2]; 3] = std::array::from_fn(|axis| {
            let line = &lines[axis];
            [line.nodes[line.first], line.nodes[line.last]]
        });
        let mut regions = Regions::new(materials);
        regions.shears = Shear::of_model(input.model, &extent);
        regions.cut(lines);
        // Each z plane's components on a task of its own, their places
        // first in the plane's own list of entries, whose entry 0 is the
        // table's; the table merges the lists after, in order.
        let planes = layout.s[2];
        let chunks: Vec<Mutex<&mut [u32]>> = self
            .places
            .chunks_mut(layout.s[0] * layout.s[1])
            .map(Mutex::new)
            .collect();
        let side_chunks: Vec<Mutex<&mut [u16]>> = self
            .sides
            .chunks_mut(layout.s[0] * layout.s[1])
            .map(Mutex::new)
            .collect();
        let results: Vec<Mutex<Plane>> = (0..planes).map(|_| Mutex::default()).collect();
        let held = self.table[0];
        let tasks = self.pool.threads() * 4;
        let task = |k: usize| {
            let first = k * planes / tasks;
            let stretch = &results[first..(k + 1) * planes / tasks];
            for (pz, result) in (first..).zip(stretch) {
                let mut plane = Plane {
                    entries: vec![held],
                    ..Plane::default()
                };
                let mut known = HashMap::from([(key(&held), 0)]);
                // Neighbors mostly take the same entry.
                let mut last = (key(&held), 0);
                for component in Component::ALL {
                    let lattice = component.lattice();
                    let [nx, ny, nz] = std::array::from_fn(|axis| lines[axis].len());
                    if !span(lattice[2], nz).contains(&pz) {
                        continue;
                    }
                    let mut chunk = chunks[component.index() * planes + pz]
                        .lock()
                        .expect("a plane");
                    let mut side_chunk = side_chunks[component.index() * planes + pz]
                        .lock()
                        .expect("a plane");
                    for py in span(lattice[1], ny) {
                        for px in span(lattice[0], nx) {
                            let p = [px, py, pz];
                            let (fill, position, side) =
                                point_fill(component, p, lines, &extent, &regions, subpixel);
                            side_chunk[px + layout.s[0] * py] =
                                u16::try_from(side).unwrap_or(NO_SIDE);
                            let index = layout.at(p);
                            if keep_lossy
                                && let Some(site) = loss_site(component, index, p, &fill, materials)
                            {
                                plane.lossy.push((component, site));
                            }
                            let entry = match classify(
                                component, index, fill, position, materials, dt, omega,
                            ) {
                                Found::Entry(entry) => entry,
                                Found::Site(site, entry) => {
                                    plane.sites.push((component, site));
                                    entry
                                }
                                Found::Varying(fill, position) => {
                                    plane.varying.push((component, index, fill, position));
                                    continue;
                                }
                            };
                            let found = key(&entry);
                            if found != last.0 {
                                let entries = &mut plane.entries;
                                let local = *known.entry(found).or_insert_with(|| {
                                    entries.push(entry);
                                    (entries.len() - 1) as u32
                                });
                                last = (found, local);
                            }
                            chunk[px + layout.s[0] * py] = last.1;
                        }
                    }
                }
                *result.lock().expect("a plane") = plane;
            }
        };
        self.pool.run(tasks, &task);

        let mut places: HashMap<[u64; 4], u32> = HashMap::new();
        places.insert(key(&self.table[0]), 0);
        let mut place = |table: &mut Vec<Entry>, entry: Entry| {
            *places.entry(key(&entry)).or_insert_with(|| {
                table.push(entry);
                (table.len() - 1) as u32
            })
        };
        // Points in materials that vary in space, per axis, for one
        // runtime each.
        let mut varying: [Vec<(Component, usize, Fill)>; 3] = Default::default();
        let mut positions: [Vec<[f64; 3]>; 3] = Default::default();
        let mut remaps = Vec::with_capacity(planes);
        for plane in results {
            let plane = plane.into_inner().expect("a plane");
            for (component, site) in plane.lossy {
                self.lossy[component.index()].push(site);
            }
            for (component, site) in plane.sites {
                self.sites[component.index()].push(site);
            }
            for (component, index, fill, position) in plane.varying {
                let axis = component.axis();
                varying[axis].push((component, index, fill));
                positions[axis].push(position);
            }
            let remap: Vec<u32> = plane
                .entries
                .into_iter()
                .map(|entry| place(&mut self.table, entry))
                .collect();
            remaps.push(remap);
        }
        self.pool.run(tasks, &|k| {
            for c in k * chunks.len() / tasks..(k + 1) * chunks.len() / tasks {
                let remap = &remaps[c % planes];
                for place in chunks[c].lock().expect("a plane").iter_mut() {
                    *place = remap[*place as usize];
                }
            }
        });
        drop(chunks);
        drop(side_chunks);
        for axis in 0..3 {
            if varying[axis].is_empty() {
                continue;
            }
            let along = &materials.axes[axis];
            let mut runtime = along.runtime(input, positions[axis].iter().copied())?;
            if let Some(runtime) = &mut runtime {
                along.evaluate(runtime, 0.0)?;
            }
            for (k, (component, index, fill)) in varying[axis].iter().enumerate() {
                let electric = component.electric();
                let values = |material: usize| -> Result<(f64, f64), String> {
                    let material = &along.list[material];
                    let (value, sigma, vacuum, name) = if electric {
                        (&material.eps_r, &material.sigma, EPS_0, "permittivity")
                    } else {
                        (&material.mu_r, &material.sigma_m, MU_0, "permeability")
                    };
                    let value = value.value(runtime.as_ref(), k);
                    let sigma = sigma.value(runtime.as_ref(), k);
                    if !(value.is_finite() && value > 0.0) {
                        return Err(format!(
                            "material '{}' has a relative {name} of {value} {}",
                            material.name,
                            place_of(positions[axis][k])
                        ));
                    }
                    if !(sigma.is_finite() && sigma >= 0.0) {
                        return Err(format!(
                            "material '{}' has a conductivity of {sigma} {}",
                            material.name,
                            place_of(positions[axis][k])
                        ));
                    }
                    Ok((vacuum * value, sigma))
                };
                let entry = entry_of(fill, electric, values, dt, omega)?;
                self.places[component.index() * layout.size() + index] =
                    place(&mut self.table, entry);
            }
        }
        Ok(())
    }

    /// Adds each sheet's conductance that lets fields through to the E
    /// edges in its plane: per edge, the sheet's share of it over the dual
    /// cell's length across the plane, as a conductivity.
    fn resistive(&mut self, materials: &Materials) -> Result<(), String> {
        let size = self.layout.size();
        let mut places: HashMap<[u64; 4], u32> = self
            .table
            .iter()
            .enumerate()
            .map(|(place, entry)| (key(entry), place as u32))
            .collect();
        for sheet in &materials.resistive {
            let u = sheet.axis;
            let line = &self.lines[u];
            let Some(q) = (1..=line.len())
                .find(|&q| (line.nodes[q - 1] - sheet.at).abs() <= 1e-9 * sheet.at.abs().max(1e-3))
            else {
                return Err("a sheet's plane has no mesh line".into());
            };
            for component in Component::E {
                let v = component.axis();
                if v == u {
                    continue;
                }
                let lattice = component.lattice();
                let n: [usize; 3] = std::array::from_fn(|axis| self.lines[axis].len());
                let ranges: [Vec<usize>; 3] = std::array::from_fn(|axis| {
                    if axis == u {
                        return vec![q];
                    }
                    span(lattice[axis], n[axis])
                        .filter(|&p| {
                            let line = &self.lines[axis];
                            let (low, high) = match lattice[axis] {
                                Lattice::Cell => (line.nodes[p - 1], line.nodes[p]),
                                Lattice::Node => (line.nodes[p - 1], line.nodes[p - 1]),
                            };
                            high >= sheet.bounds[axis] && low <= sheet.bounds[axis + 3]
                        })
                        .collect()
                });
                for &pz in &ranges[2] {
                    for &py in &ranges[1] {
                        for &px in &ranges[0] {
                            let p = [px, py, pz];
                            let at = component.index() * size + self.layout.at(p);
                            if self.places[at] == 0 {
                                continue;
                            }
                            let mut point: [f64; 3] = std::array::from_fn(|axis| {
                                position(&self.lines[axis], lattice[axis], p[axis])
                            });
                            let line = &self.lines[v];
                            let (from, to) = (line.nodes[p[v] - 1], line.nodes[p[v]]);
                            let covered = (0..EDGE_SAMPLES)
                                .filter(|&k| {
                                    point[v] =
                                        from + (k as f64 + 0.5) / EDGE_SAMPLES as f64 * (to - from);
                                    sheet.outline.contains(&crate::data::geometry::Point {
                                        anchor: None,
                                        x: Some(point[0]),
                                        y: Some(point[1]),
                                        z: Some(point[2]),
                                    })
                                })
                                .count();
                            if covered == 0 {
                                continue;
                            }
                            if self.sites[component.index()]
                                .iter()
                                .any(|site| site.index == self.layout.at(p))
                            {
                                return Err("a sheet lies on a dispersive, nonlinear or varying \
                                     material, whose update its conductance cannot join"
                                    .into());
                            }
                            let across = self.length[u][Lattice::Node.index()][q];
                            let share = covered as f64 / EDGE_SAMPLES as f64;
                            let entry = self.table[self.places[at] as usize];
                            let entry = coefficients(
                                entry.value,
                                entry.sigma + sheet.conductance * share / across,
                                self.dt,
                            );
                            let table = &mut self.table;
                            self.places[at] = *places.entry(key(&entry)).or_insert_with(|| {
                                table.push(entry);
                                (table.len() - 1) as u32
                            });
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Holds tangential E at 0 on electric walls and behind each PML, and
    /// at a periodic axis' last node, which copies its first.
    fn walls(&mut self) {
        let size = self.layout.size();
        for component in Component::E {
            let lattice = component.lattice();
            for (axis, along) in lattice.into_iter().enumerate() {
                if along != Lattice::Node {
                    continue;
                }
                let line = &self.lines[axis];
                let n = line.len();
                let mut fixed = Vec::new();
                match line.ends {
                    [End::Periodic, _] => fixed.push(n),
                    [low, high] => {
                        if matches!(low, End::Electric | End::Open) {
                            fixed.push(1);
                        }
                        if matches!(high, End::Electric | End::Open) {
                            fixed.push(n);
                        }
                    }
                }
                for p in fixed {
                    for index in plane_indices(&self.layout, axis, p) {
                        self.places[component.index() * size + index] = 0;
                    }
                }
            }
        }
    }

    /// The table entry of `component` at array index `index`.
    /// Gives a point the fixed update of `value` (ε or μ, absolute) and
    /// `sigma`.
    pub fn set_entry(&mut self, component: Component, index: usize, value: f64, sigma: f64) {
        let entry = coefficients(value, sigma, self.dt);
        let found = self
            .table
            .iter()
            .position(|other| key(other) == key(&entry));
        let place = match found {
            Some(place) => place,
            None => {
                self.table.push(entry);
                self.table.len() - 1
            }
        };
        self.places[component.index() * self.layout.size() + index] = place as u32;
    }

    pub fn entry(&self, component: Component, index: usize) -> &Entry {
        &self.table[self.places[component.index() * self.layout.size() + index] as usize]
    }

    /// The volume of a point's dual cell, m³.
    pub fn volume(&self, component: Component, p: [usize; 3]) -> f64 {
        let lattice = component.lattice();
        (0..3)
            .map(|axis| self.length[axis][lattice[axis].index()][p[axis]])
            .product()
    }

    pub fn points(&self) -> usize {
        self.lines.iter().map(Line::len).product()
    }

    /// Whether the waves leave through the face at `end` of `axis`: an
    /// open face, or a fine box's.
    pub fn open(&self, axis: usize, end: usize) -> bool {
        self.boxed || self.lines[axis].ends[end] == End::Open
    }
}

/// Every array index of the plane at `p` along `axis`.
pub(super) fn plane_indices(layout: &Layout, axis: usize, p: usize) -> Vec<usize> {
    let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
    let mut indices = Vec::with_capacity(layout.s[a] * layout.s[b]);
    for qb in 0..layout.s[b] {
        for qa in 0..layout.s[a] {
            let mut point = [0; 3];
            point[axis] = p;
            point[a] = qa;
            point[b] = qb;
            indices.push(layout.at(point));
        }
    }
    indices
}

pub(super) fn key(entry: &Entry) -> [u64; 4] {
    [entry.a, entry.b, entry.value, entry.sigma].map(f64::to_bits)
}

fn automatic_threads(points: usize) -> usize {
    let hardware = std::thread::available_parallelism().map_or(1, |n| n.get());
    // Tests run side by side, each a run: at half the machine each, their
    // workers outnumber the cores many times over and wait on each other.
    let most = if cfg!(test) { 2 } else { hardware / 2 };
    (points / 16_384).clamp(1, most.max(1))
}

/// The length at each p of a lattice: dual lengths at nodes, sizes at
/// cells; 0 at ghosts.
fn lengths(line: &Line, lattice: Lattice) -> Vec<f64> {
    let n = line.len();
    let mut lengths = vec![0.0; n + 1];
    match lattice {
        Lattice::Node => {
            lengths[1..=n].copy_from_slice(&line.dual[..n]);
        }
        Lattice::Cell => {
            lengths[1..n].copy_from_slice(&line.h[..n - 1]);
        }
    }
    lengths
}

/// The materials, and per object where it surely holds every point: the
/// part of its box inside it for an untransformed box, whose test is then
/// exactly the box's (beveled, less the bevels' size all round).
struct Regions<'a> {
    materials: &'a Materials,
    filled: Vec<Option<[f64; 6]>>,
    /// Beyond tilted ports' faces.
    shears: Vec<Shear>,
    /// Per axis, the faces of untransformed boxes, sorted, with the box
    /// and whether the face lies on a mesh line: a dual cell they cross is
    /// sampled on each side of them alike, so that a layer far thinner than
    /// the cell takes its exact share, and so does a face on a node off its
    /// dual cell's middle, as on a graded axis.
    cuts: [Vec<(f64, [f64; 6], bool)>; 3],
}

impl<'a> Regions<'a> {
    fn new(materials: &'a Materials) -> Self {
        let filled = materials
            .objects
            .iter()
            .map(|(outline, b, _)| match outline {
                Outline::Solid {
                    solid: Solid::Box { min, max, bevels },
                    inverse,
                    ..
                } if *inverse == Affine::IDENTITY => {
                    // Bevels take no more than their size off any face.
                    let cut = bevels
                        .iter()
                        .flatten()
                        .map(|bevel| bevel.size)
                        .fold(0.0, f64::max);
                    Some(std::array::from_fn(|k| {
                        if k < 3 {
                            b[k].max(min[k] + cut)
                        } else {
                            b[k].min(max[k - 3] - cut)
                        }
                    }))
                }
                _ => None,
            })
            .collect();
        Self {
            materials,
            filled,
            shears: Vec::new(),
            cuts: Default::default(),
        }
    }

    fn cut(&mut self, lines: &[Line; 3]) {
        for (axis, line) in lines.iter().enumerate() {
            let smallest = line.h.iter().copied().fold(f64::INFINITY, f64::min);
            let on_line = |x: f64| {
                let at = line.nodes.partition_point(|&node| node < x);
                [at.checked_sub(1), Some(at)]
                    .into_iter()
                    .flatten()
                    .filter_map(|k| line.nodes.get(k))
                    .any(|&node| (node - x).abs() <= 1e-6 * smallest)
            };
            let mut cuts: Vec<(f64, [f64; 6], bool)> = self
                .materials
                .objects
                .iter()
                .zip(&self.filled)
                .filter_map(|((_, b, _), filled)| filled.map(|_| *b))
                .flat_map(|b| [(b[axis], b), (b[axis + 3], b)])
                .map(|(x, b)| (x, b, on_line(x)))
                .collect();
            cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
            self.cuts[axis] = cuts;
        }
    }

    /// The fractions of `span` along `axis` where cuts of boxes reaching
    /// into the whole span lie strictly inside it; faces on mesh lines
    /// only if `lines`.
    fn cuts_within(&self, axis: usize, span: &[[f64; 2]; 3], lines: bool) -> Vec<f64> {
        let [low, high] = span[axis];
        if high <= low {
            return Vec::new();
        }
        let cuts = &self.cuts[axis];
        let from = cuts.partition_point(|&(x, _, _)| x <= low);
        let mut within: Vec<f64> = cuts[from..]
            .iter()
            .take_while(|&&(x, _, _)| x < high)
            .filter(|&&(_, b, on_line)| {
                (lines || !on_line)
                    && (0..3)
                        .filter(|&a| a != axis)
                        .all(|a| b[a] <= span[a][1] && b[a + 3] >= span[a][0])
            })
            .map(|&(x, _, _)| (x - low) / (high - low))
            .collect();
        within.dedup();
        within
    }

    /// The material [`Materials::at`] finds at every point whose
    /// coordinates lie in `ranges` (low and high per axis), if it can tell
    /// without sampling them.
    fn filled(&self, ranges: [[f64; 2]; 3]) -> Option<usize> {
        let objects = &self.materials.objects;
        for ((_, b, material), filled) in objects.iter().zip(&self.filled).rev() {
            if (0..3).any(|a| ranges[a][1] < b[a] || ranges[a][0] > b[a + 3]) {
                continue;
            }
            let filled = (*filled)?;
            return (0..3)
                .all(|a| ranges[a][0] >= filled[a] && ranges[a][1] <= filled[a + 3])
                .then_some(*material);
        }
        Some(self.materials.background)
    }
}

/// What the dual cell of `component` at `p` holds, and the point's
/// position (inside the extent).
fn point_fill(
    component: Component,
    p: [usize; 3],
    lines: &[Line; 3],
    extent: &[[f64; 2]; 3],
    regions: &Regions,
    subpixel: usize,
) -> (Fill, [f64; 3], usize) {
    let materials = regions.materials;
    let lattice = component.lattice();
    let axis = component.axis();
    // Beyond a tilted port's face, the point back along its line.
    let unclamped: [f64; 3] =
        std::array::from_fn(|a| super::space::position(&lines[a], lattice[a], p[a]));
    let shift = regions
        .shears
        .iter()
        .find_map(|shear| shear.offset(unclamped))
        .unwrap_or_default();
    // The dual cell, clamped into the extent: a PML continues the
    // materials of its face.
    let span: [[f64; 2]; 3] = std::array::from_fn(|a| {
        let line = &lines[a];
        let (low, high) = match lattice[a] {
            Lattice::Cell => (line.nodes[p[a] - 1], line.nodes[p[a]]),
            Lattice::Node => line.dual_span(p[a] - 1),
        };
        [
            (low + shift[a]).clamp(extent[a][0], extent[a][1]),
            (high + shift[a]).clamp(extent[a][0], extent[a][1]),
        ]
    });
    let at = |f: [f64; 3]| -> [f64; 3] {
        std::array::from_fn(|a| span[a][0] + f[a] * (span[a][1] - span[a][0]))
    };
    // The material at the point itself, which on a graded axis is not
    // its dual cell's middle.
    let position: [f64; 3] =
        std::array::from_fn(|a| (unclamped[a] + shift[a]).clamp(extent[a][0], extent[a][1]));
    let own = materials.at(position);
    let pec = |material: usize| materials.values[material][axis].pec;
    // An E's edge along its axis; H has none.
    let (from, to) = if component.electric() {
        let line = &lines[axis];
        (
            (line.nodes[p[axis] - 1] + shift[axis]).clamp(extent[axis][0], extent[axis][1]),
            (line.nodes[p[axis]] + shift[axis]).clamp(extent[axis][0], extent[axis][1]),
        )
    } else {
        (position[axis], position[axis])
    };
    let sample = |k: usize| {
        let mut point = position;
        point[axis] = from + k as f64 / EDGE_SAMPLES as f64 * (to - from);
        point
    };
    // On the staircase a point on a conductor's face is the conductor's,
    // whichever object the face belongs to: a wall another object cuts
    // stays where it is drawn, as one drawn alone does, and its edges join
    // nodes in the conductor.
    let small: [f64; 3] = std::array::from_fn(|a| 1e-6 * (span[a][1] - span[a][0]).max(1e-12));
    let closed = |point: [f64; 3]| -> Option<usize> {
        let material = materials.at(point);
        if pec(material) {
            return Some(material);
        }
        if subpixel != 1 {
            return None;
        }
        (0..6).find_map(|k| {
            let mut near = point;
            near[k % 3] += if k < 3 { small[k % 3] } else { -small[k % 3] };
            let material = materials.at(near);
            pec(material).then_some(material)
        })
    };
    if subpixel == 1
        && component.electric()
        && !pec(own)
        && let Some(conductor) = closed(position)
        && (0..=EDGE_SAMPLES).all(|k| closed(sample(k)).is_some())
    {
        return (Fill::Conductor, position, conductor);
    }
    // An E in a conductor whose edge, ends included, is partly outside it
    // stands for the open part, which the conformal walls take; on the
    // staircase too it stays free, so that every held edge joins nodes in
    // the conductor, where its surface charge sits.
    let mut edge = None;
    if component.electric() && pec(own) {
        let mut ranges = position.map(|x| [x, x]);
        for k in 0..=EDGE_SAMPLES {
            let x = sample(k)[axis];
            ranges[axis] = [ranges[axis][0].min(x), ranges[axis][1].max(x)];
        }
        edge = match regions.filled(ranges) {
            Some(material) => (!pec(material)).then_some(material),
            None => (0..=EDGE_SAMPLES)
                .find(|&k| closed(sample(k)).is_none())
                .map(|k| materials.at(sample(k))),
        };
        if edge.is_none() {
            return (Fill::Conductor, position, own);
        }
    }
    // Its value is the open part's where a conductor cuts it.
    let side = edge.unwrap_or(own);
    let alone = |own: usize| match edge {
        Some(material) => Fill::One(material),
        None if pec(own) => Fill::Conductor,
        None => Fill::One(own),
    };
    let bounds = [
        span[0][0], span[1][0], span[2][0], span[0][1], span[1][1], span[2][1],
    ];
    // The staircase keeps a node's own material where a face lies on it.
    let cuts: [Vec<f64>; 3] = std::array::from_fn(|a| regions.cuts_within(a, &span, subpixel > 1));
    let mixed = materials.touched(bounds)
        && (cuts.iter().any(|c| !c.is_empty()) || {
            let ranges: [[f64; 2]; 3] = std::array::from_fn(|a| {
                let [x0, x1, x2] = PROBES.map(|f| at([f; 3])[a]);
                [x0.min(x1).min(x2), x0.max(x1).max(x2)]
            });
            match regions.filled(ranges) {
                Some(material) => material != own,
                None => PROBES.into_iter().any(|fz| {
                    PROBES.into_iter().any(|fy| {
                        PROBES
                            .into_iter()
                            .any(|fx| materials.at(at([fx, fy, fz])) != own)
                    })
                }),
            }
        });
    // A layer between mesh lines would vanish without samples.
    if !mixed || (subpixel == 1 && cuts.iter().all(Vec::is_empty)) {
        return (alone(own), position, side);
    }
    // Subpixel samples over the dual cell, weighed by the length each
    // stands for along each axis, between the cuts alike; conductors left
    // out. The interface's normal points from the cell's middle towards
    // where its own material gathers.
    let s = subpixel as f64;
    let samples: [Vec<(f64, f64)>; 3] = std::array::from_fn(|a| {
        let mut ends = vec![0.0];
        ends.extend(&cuts[a]);
        ends.push(1.0);
        ends.windows(2)
            .flat_map(|pair| {
                let (from, length) = (pair[0], pair[1] - pair[0]);
                (0..subpixel).map(move |k| (from + (k as f64 + 0.5) / s * length, length / s))
            })
            .collect()
    });
    let mut counts: Vec<(usize, f64)> = Vec::new();
    let mut count = 0.0;
    let mut normal = [0.0; 3];
    for &(fz, wz) in &samples[2] {
        for &(fy, wy) in &samples[1] {
            for &(fx, wx) in &samples[0] {
                let (f, weight) = ([fx, fy, fz], wx * wy * wz);
                let material = materials.at(at(f));
                if material == own {
                    for a in 0..3 {
                        normal[a] += weight * (f[a] - 0.5);
                    }
                }
                if pec(material) {
                    continue;
                }
                match counts.iter_mut().find(|(m, _)| *m == material) {
                    Some((_, n)) => *n += weight,
                    None => counts.push((material, weight)),
                }
                count += weight;
            }
        }
    }
    // A face on the node with the same material either side.
    if count <= 0.0 || matches!(counts[..], [(material, _)] if material == side) {
        return (alone(own), position, side);
    }
    // In each axis' own units, so cells of any shape weigh alike.
    let scaled: [f64; 3] = std::array::from_fn(|a| normal[a] * (span[a][1] - span[a][0]));
    let norm = scaled.iter().map(|v| v * v).sum::<f64>().sqrt();
    let across = if norm > 0.0 {
        (scaled[axis] / norm).powi(2)
    } else {
        0.5
    };
    let shares = counts
        .into_iter()
        .map(|(material, n)| (material, n / count))
        .collect();
    (Fill::Mixed { shares, across }, position, side)
}

/// The point's lossy materials, by how much of its dual cell each fills,
/// if it has any.
fn loss_site(
    component: Component,
    index: usize,
    p: [usize; 3],
    fill: &Fill,
    materials: &Materials,
) -> Option<LossSite> {
    let along = &materials.axes[component.axis()];
    let losses = |material: usize| {
        let material = &along.list[material];
        if component.electric() {
            material.electric_losses()
        } else {
            material.magnetic_losses()
        }
    };
    let lossy = |material: usize| {
        let (conduction, dispersive) = losses(material);
        conduction || dispersive
    };
    if !fill.each_side().any(|(material, _)| lossy(material)) {
        return None;
    }
    let mut shares = fill.sides();
    shares.retain(|&(material, _)| lossy(material));
    let total: f64 = shares.iter().map(|(_, share)| share).sum();
    let (mut conduction, mut dispersive) = (false, false);
    for (material, share) in &mut shares {
        *share /= total;
        let (c, d) = losses(*material);
        conduction |= c;
        dispersive |= d;
    }
    Some(LossSite {
        index,
        p,
        shares,
        conduction,
        dispersive,
    })
}

/// What a point of `fill` takes: its entry when its materials are
/// constant, a site when one is general, else its values are still to read.
fn classify(
    component: Component,
    index: usize,
    fill: Fill,
    position: [f64; 3],
    materials: &Materials,
    dt: f64,
    omega: f64,
) -> Found {
    let (electric, axis) = (component.electric(), component.axis());
    if fill
        .each_side()
        .any(|(material, _)| materials.general(electric, axis, material))
    {
        let sides = fill.sides();
        // The fixed update's coefficients at the lowest value each side
        // takes: the general step recovers its drive from them.
        let lowest = |material: usize| {
            let medium = &materials.media[material];
            if electric { medium.eps } else { medium.mu }
        };
        let value: f64 = sides.iter().map(|&(m, w)| w * lowest(m)).sum();
        // What the energy reads: the value itself where it is constant.
        let constant = |material: usize| {
            let values = materials.values[material][axis];
            let (varies, constant) = if electric {
                (
                    materials.axes[axis].list[material].eps_r.is_varying(),
                    values.eps,
                )
            } else {
                (
                    materials.axes[axis].list[material].mu_r.is_varying(),
                    values.mu,
                )
            };
            if varies { lowest(material) } else { constant }
        };
        let entry = Entry {
            value: sides.iter().map(|&(m, w)| w * constant(m)).sum(),
            ..coefficients(value, 0.0, dt)
        };
        return Found::Site(
            Site {
                index,
                sides,
                position,
            },
            entry,
        );
    }
    if fill
        .each_side()
        .any(|(material, _)| materials.space_varying(electric, axis, material))
    {
        return Found::Varying(fill, position);
    }
    let values = |material: usize| -> Result<(f64, f64), String> {
        let values = materials.values[material][axis];
        Ok(if electric {
            (values.eps, values.sigma)
        } else {
            (values.mu, values.sigma_m)
        })
    };
    Found::Entry(entry_of(&fill, electric, values, dt, omega).expect("constant values"))
}

/// The update of a point of `fill`, from each material's value and
/// conductivity there: arithmetic means along an interface, harmonic across,
/// of each material's complex value at `omega` (rad/s).
fn entry_of(
    fill: &Fill,
    electric: bool,
    values: impl Fn(usize) -> Result<(f64, f64), String>,
    dt: f64,
    omega: f64,
) -> Result<Entry, String> {
    let (value, sigma) = match fill {
        Fill::Conductor if electric => {
            return Ok(Entry {
                a: 0.0,
                b: 0.0,
                value: EPS_0,
                sigma: 0.0,
            });
        }
        Fill::Conductor => (MU_0, 0.0),
        Fill::One(material) => values(*material)?,
        Fill::Mixed { shares, across } => {
            // A conductivity averages with its material's value, as
            // ε − jσ/ω: across an interface the field normal to it sees
            // the harmonic mean, whose loss the plain mean of σ overstates.
            use odezva_core::jobs::results::Complex;
            let one = Complex::new(1.0, 0.0);
            let (mut mean, mut mean_inverse) = (Complex::ZERO, Complex::ZERO);
            for &(material, weight) in shares {
                let (value, conductivity) = values(material)?;
                let complex = Complex::new(value, -conductivity / omega);
                mean += complex * weight;
                mean_inverse += one / complex * weight;
            }
            let effective = one / (mean_inverse * *across + one / mean * (1.0 - *across));
            (effective.re, -omega * effective.im)
        }
    };
    Ok(coefficients(value, sigma, dt))
}

fn coefficients(value: f64, sigma: f64, dt: f64) -> Entry {
    let loss = sigma * dt / (2.0 * value);
    Entry {
        a: (1.0 - loss) / (1.0 + loss),
        b: dt / value / (1.0 + loss),
        value,
        sigma,
    }
}

fn place_of([x, y, z]: [f64; 3]) -> String {
    format!("at ({x:.6e}, {y:.6e}, {z:.6e}) m")
}

/// The CPML of an axis: σ = σ_max d³, κ = 1 + (κ_max − 1) d³ and
/// α = α_max (1 − d) at depth d, with σ_max = 0.8 (m + 1) / (η₀ h) for the
/// end cell h.
fn axis_pml(line: &Line, dt: f64, shift_frequency: f64) -> AxisPml {
    let n = line.len();
    let eta_0 = (MU_0 / EPS_0).sqrt();
    let alpha_max = 2.0 * std::f64::consts::PI * EPS_0 * shift_frequency;
    let ends = [line.h[0], line.h[n - 2]];
    let coefficients = |position: f64| {
        let depth = line.pml_depth(position);
        if depth <= 0.0 {
            return None;
        }
        let h = if position < line.nodes[line.first] {
            ends[0]
        } else {
            ends[1]
        };
        let sigma = 0.8 * (PML_ORDER + 1.0) / (eta_0 * h) * depth.powf(PML_ORDER);
        let alpha = alpha_max * (1.0 - depth);
        let kappa = 1.0 + (PML_KAPPA - 1.0) * depth.powf(PML_ORDER);
        let b = (-(sigma / kappa + alpha) * dt / EPS_0).exp();
        let c = if sigma > 0.0 {
            sigma / (sigma + kappa * alpha) * (b - 1.0)
        } else {
            0.0
        };
        Some((b, c, kappa))
    };
    let mut pml = AxisPml {
        b: [vec![0.0; n + 1], vec![0.0; n + 1]],
        c: [vec![0.0; n + 1], vec![0.0; n + 1]],
        slab: [vec![NONE; n + 1], vec![NONE; n + 1]],
        count: [0, 0],
        kappa: [vec![1.0; n + 1], vec![1.0; n + 1]],
    };
    for lattice in [Lattice::Node, Lattice::Cell] {
        let l = lattice.index();
        for p in span(lattice, n) {
            if let Some((b, c, kappa)) = coefficients(position(line, lattice, p)) {
                pml.kappa[l][p] = kappa;
                pml.b[l][p] = b;
                pml.c[l][p] = c;
                pml.slab[l][p] = pml.count[l] as u32;
                pml.count[l] += 1;
            }
        }
    }
    pml
}
