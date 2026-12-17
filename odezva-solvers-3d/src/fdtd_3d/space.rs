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

use super::medium::{EPS_0, MU_0, Materials, Values};
use odezva_fdtd::{
    grid::{End, Line},
    pool::Pool,
};
use std::{collections::HashMap, ops::Range};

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
}

pub(super) struct Space {
    pub lines: [Line; 3],
    pub layout: Layout,
    pub dt: f64,
    /// Per component, each point's place in `table`, at `c · size + i`.
    pub places: Vec<u32>,
    pub table: Vec<Entry>,
    /// Per axis and lattice, 1 / length at each p: the dual length at
    /// nodes, the cell at cells; 0 at ghosts.
    pub inverse: [[Vec<f64>; 2]; 3],
    /// Per axis and lattice, the length at each p.
    pub length: [[Vec<f64>; 2]; 3],
    pub pml: [AxisPml; 3],
    pub pool: Pool,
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

impl Space {
    pub fn new(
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

        // The time step: the 3D Courant limit on the smallest cells, for
        // the fastest material.
        let fastest = materials
            .media
            .iter()
            .filter(|medium| !medium.pec)
            .map(|medium| 1.0 / (medium.eps * medium.mu).sqrt())
            .fold(0.0, f64::max)
            .max(f64::MIN_POSITIVE);
        let smallest = |line: &Line| line.h.iter().copied().fold(f64::INFINITY, f64::min);
        let sum: f64 = lines.iter().map(|line| smallest(line).powi(-2)).sum();
        let dt = courant / (fastest * sum.sqrt());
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
            table: vec![Entry {
                a: 0.0,
                b: 0.0,
                value: EPS_0,
                sigma: 0.0,
            }],
            inverse,
            length,
            pml,
            pool,
        };
        space.average(materials, settings.subpixel.max(1));
        space.walls();
        Ok(space)
    }

    /// Fills each component's places with its dual cell's material,
    /// averaged where materials meet.
    fn average(&mut self, materials: &Materials, subpixel: usize) {
        let layout = self.layout;
        let dt = self.dt;
        let lines = &self.lines;
        let extent: [[f64; 2]; 3] = std::array::from_fn(|axis| {
            let line = &lines[axis];
            [line.nodes[line.first], line.nodes[line.last]]
        });
        // Each z plane's components on a task of its own; the table
        // merges after.
        let planes = layout.s[2];
        let results: Vec<std::sync::Mutex<Vec<(usize, Entry)>>> = (0..planes)
            .map(|_| std::sync::Mutex::new(Vec::new()))
            .collect();
        let tasks = self.pool.threads() * 4;
        let task = |k: usize| {
            let first = k * planes / tasks;
            let stretch = &results[first..(k + 1) * planes / tasks];
            for (pz, result) in (first..).zip(stretch) {
                let mut found = Vec::new();
                for component in Component::ALL {
                    let lattice = component.lattice();
                    let [nx, ny, nz] = std::array::from_fn(|axis| lines[axis].len());
                    if !span(lattice[2], nz).contains(&pz) {
                        continue;
                    }
                    for py in span(lattice[1], ny) {
                        for px in span(lattice[0], nx) {
                            let p = [px, py, pz];
                            let entry =
                                point_entry(component, p, lines, &extent, materials, subpixel, dt);
                            found.push((component.index() * layout.size() + layout.at(p), entry));
                        }
                    }
                }
                *result.lock().expect("a plane") = found;
            }
        };
        self.pool.run(tasks, &task);
        let mut places: HashMap<[u64; 4], u32> = HashMap::new();
        places.insert(key(&self.table[0]), 0);
        for plane in results {
            for (index, entry) in plane.into_inner().expect("a plane") {
                let place = *places.entry(key(&entry)).or_insert_with(|| {
                    self.table.push(entry);
                    (self.table.len() - 1) as u32
                });
                self.places[index] = place;
            }
        }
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

fn key(entry: &Entry) -> [u64; 4] {
    [entry.a, entry.b, entry.value, entry.sigma].map(f64::to_bits)
}

fn automatic_threads(points: usize) -> usize {
    let hardware = std::thread::available_parallelism().map_or(1, |n| n.get());
    (points / 16_384).clamp(1, (hardware / 2).max(1))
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

/// The update of `component` at `p`: its dual cell's material, averaged
/// where several meet.
fn point_entry(
    component: Component,
    p: [usize; 3],
    lines: &[Line; 3],
    extent: &[[f64; 2]; 3],
    materials: &Materials,
    subpixel: usize,
    dt: f64,
) -> Entry {
    let lattice = component.lattice();
    let axis = component.axis();
    // The dual cell, clamped into the extent: a PML continues the
    // materials of its face.
    let span: [[f64; 2]; 3] = std::array::from_fn(|a| {
        let line = &lines[a];
        let (low, high) = match lattice[a] {
            Lattice::Cell => (line.nodes[p[a] - 1], line.nodes[p[a]]),
            Lattice::Node => line.dual_span(p[a] - 1),
        };
        [
            low.clamp(extent[a][0], extent[a][1]),
            high.clamp(extent[a][0], extent[a][1]),
        ]
    });
    let at = |f: [f64; 3]| -> [f64; 3] {
        std::array::from_fn(|a| span[a][0] + f[a] * (span[a][1] - span[a][0]))
    };
    // The material at the point itself, which on a graded axis is not
    // its dual cell's middle.
    let own = materials.at(std::array::from_fn(|a| {
        position(&lines[a], lattice[a], p[a]).clamp(extent[a][0], extent[a][1])
    }));
    let electric = component.electric();
    let values = |material: usize| materials.values[material][axis];
    if electric && values(own).pec {
        return Entry {
            a: 0.0,
            b: 0.0,
            value: EPS_0,
            sigma: 0.0,
        };
    }
    let bounds = [
        span[0][0], span[1][0], span[2][0], span[0][1], span[1][1], span[2][1],
    ];
    let mut mixed = false;
    if materials.touched(bounds) {
        'probe: for fz in PROBES {
            for fy in PROBES {
                for fx in PROBES {
                    if materials.at(at([fx, fy, fz])) != own {
                        mixed = true;
                        break 'probe;
                    }
                }
            }
        }
    }
    let (value, sigma) = if !mixed || subpixel == 1 {
        let own = values(own);
        if own.pec {
            (MU_0, 0.0)
        } else if electric {
            (own.eps, own.sigma)
        } else {
            (own.mu, own.sigma_m)
        }
    } else {
        // Subpixel samples over the dual cell; conductors left out. The
        // interface's normal points from the cell's middle towards where
        // its own material gathers.
        let mut sum = 0.0;
        let mut sum_inverse = 0.0;
        let mut sum_sigma = 0.0;
        let mut count = 0usize;
        let mut normal = [0.0; 3];
        let s = subpixel as f64;
        for kz in 0..subpixel {
            for ky in 0..subpixel {
                for kx in 0..subpixel {
                    let f = [kx, ky, kz].map(|k| (k as f64 + 0.5) / s);
                    let material = materials.at(at(f));
                    if material == own {
                        for a in 0..3 {
                            normal[a] += f[a] - 0.5;
                        }
                    }
                    let here: Values = values(material);
                    if here.pec {
                        continue;
                    }
                    let (value, sigma) = if electric {
                        (here.eps, here.sigma)
                    } else {
                        (here.mu, here.sigma_m)
                    };
                    sum += value;
                    sum_inverse += 1.0 / value;
                    sum_sigma += sigma;
                    count += 1;
                }
            }
        }
        if count == 0 {
            (if electric { EPS_0 } else { MU_0 }, 0.0)
        } else {
            let n = count as f64;
            let (mean, mean_inverse) = (sum / n, sum_inverse / n);
            // In each axis' own units, so cells of any shape weigh alike.
            let scaled: [f64; 3] = std::array::from_fn(|a| normal[a] * (span[a][1] - span[a][0]));
            let norm = scaled.iter().map(|v| v * v).sum::<f64>().sqrt();
            let across = if norm > 0.0 {
                (scaled[axis] / norm).powi(2)
            } else {
                0.5
            };
            (
                1.0 / (across * mean_inverse + (1.0 - across) / mean),
                sum_sigma / n,
            )
        }
    };
    let loss = sigma * dt / (2.0 * value);
    Entry {
        a: (1.0 - loss) / (1.0 + loss),
        b: dt / value / (1.0 + loss),
        value,
        sigma,
    }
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
