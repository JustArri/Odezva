//! The grid with its materials: what each field component sees, the time
//! step, the convolutional PML, and the update of both systems.
//!
//! With nothing varying along y the fields split into two systems that
//! never meet: TE_y (Eᵧ, Hₓ, H_z, E along y) and TM_y (Hᵧ, Eₓ, E_z, E in
//! the plane). Components sit as in 3D's Yee cell with y dropped:
//!
//! | component | x | z |
//! |---|---|---|
//! | Eᵧ | node | node |
//! | Eₓ, H_z | cell | node |
//! | E_z, Hₓ | node | cell |
//! | Hᵧ | cell | cell |
//!
//! Each component takes the material over its dual cell, averaged as Meep
//! does but kept diagonal: arithmetically along an interface, harmonically
//! across it, by the component's direction to the interface's normal.

use super::{
    grid::{End, Layout, Line},
    medium::{EPS_0, MU_0, Materials},
    walls::Walls,
};
use crate::jobs::solver::SolverInput;
use odezva_fdtd::pool::Pool;
use std::ops::Range;

/// Where a component sits along one axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lattice {
    Node,
    Cell,
}

/// A field component.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

    /// Its lattice along x and along z.
    pub fn lattice(self) -> (Lattice, Lattice) {
        use Lattice::*;
        match self {
            Component::Ey => (Node, Node),
            Component::Ex | Component::Hz => (Cell, Node),
            Component::Ez | Component::Hx => (Node, Cell),
            Component::Hy => (Cell, Cell),
        }
    }

    pub fn electric(self) -> bool {
        matches!(self, Component::Ex | Component::Ey | Component::Ez)
    }

    /// Its direction in the plane, (x, z); `None` along y.
    fn direction(self) -> Option<(f64, f64)> {
        match self {
            Component::Ex | Component::Hx => Some((1.0, 0.0)),
            Component::Ez | Component::Hz => Some((0.0, 1.0)),
            Component::Ey | Component::Hy => None,
        }
    }

    /// Which system it belongs to.
    pub fn system(self) -> System {
        match self {
            Component::Ey | Component::Hx | Component::Hz => System::Te,
            Component::Hy | Component::Ex | Component::Ez => System::Tm,
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

/// One of the two systems.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum System {
    /// E along y: Eᵧ, Hₓ, H_z.
    Te,
    /// E in the plane: Hᵧ, Eₓ, E_z.
    Tm,
}

/// Samples along an in-plane E edge that may be partly outside a
/// conductor, as the walls take them.
const EDGE_SAMPLES: usize = 32;

/// Points per thread when the thread count is automatic.
const POINTS_PER_THREAD: usize = 16_384;

/// Threads for a grid of `points`: one per [`POINTS_PER_THREAD`], and at
/// most half the hardware threads. A step waits for its slowest thread, so
/// taking every core makes it wait for whatever else the machine runs, and
/// the update is bound by memory before it runs out of cores.
fn automatic_threads(points: usize) -> usize {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    (cores / 2).min(points / POINTS_PER_THREAD).max(1)
}

/// The p range of a lattice along an axis of `n` nodes.
pub(super) fn span(lattice: Lattice, n: usize) -> Range<usize> {
    match lattice {
        Lattice::Node => 1..n + 1,
        Lattice::Cell => 1..n,
    }
}

/// A position on a lattice at p, m.
pub(super) fn position(line: &Line, lattice: Lattice, p: usize) -> f64 {
    match lattice {
        Lattice::Node => line.nodes[p - 1],
        Lattice::Cell => line.center(p - 1),
    }
}

/// What one component sees at every point: its permittivity (permeability
/// for H), conductivity, and whether it is held at 0.
#[derive(Debug, Clone, Default)]
pub(super) struct Seen {
    /// F/m or H/m.
    pub value: Vec<f64>,
    /// S/m or Ω/m.
    pub sigma: Vec<f64>,
    /// E held at 0: in a perfect conductor or on an electric wall.
    pub fixed: Vec<bool>,
    /// The update's coefficients: x ← a·x + b·curl.
    pub a: Vec<f64>,
    pub b: Vec<f64>,
    /// The material each point's value belongs to: for an E held in a
    /// conductor that conductor, for one a conductor cuts the material of
    /// its open part, else the material at the point; [`NO_SIDE`] where
    /// none was found.
    pub side: Vec<u16>,
}

/// A point of [`Seen::side`] with no material.
pub(super) const NO_SIDE: u16 = u16::MAX;

/// A point whose dual cell reaches a material that varies in time, is
/// dispersive or is nonlinear: it takes the general update.
#[derive(Debug, Clone)]
pub(super) struct Site {
    pub index: usize,
    /// `(material, fill fraction)` of its dual cell, conductors left out.
    pub sides: Vec<(usize, f64)>,
    /// (x, z), m.
    pub position: [f64; 2],
}

/// A point whose material can take energy from the field, for the energy
/// balance.
#[derive(Debug, Clone)]
pub(super) struct LossSite {
    pub index: usize,
    /// Its p along x and z.
    pub p: [usize; 2],
    /// The lossy materials of its dual cell with their shares, summing to 1.
    pub shares: Vec<(usize, f64)>,
    /// Whether it carries a conduction current.
    pub conduction: bool,
    /// Whether it has a dispersive polarization.
    pub dispersive: bool,
}

/// A sample of a dual cell: where, what is there, and its share of the
/// cell.
#[derive(Debug, Clone, Copy)]
struct Sample {
    x: f64,
    z: f64,
    material: usize,
    weight: f64,
}

/// What a component's dual cell holds.
enum Fill {
    One(usize),
    /// Samples, conductors left out for E; their weights sum to 1.
    Mixed(Vec<Sample>),
    /// E inside a conductor, or boxed in by conductors: held at 0.
    Conductor,
}

/// The CPML along one axis: per p of nodes and of cells, the recursion's
/// b and a, and the p that lie in a PML.
#[derive(Debug, Clone, Default)]
pub(super) struct Pml {
    pub node_b: Vec<f64>,
    pub node_a: Vec<f64>,
    pub cell_b: Vec<f64>,
    pub cell_a: Vec<f64>,
    pub nodes: Vec<usize>,
    pub cells: Vec<usize>,
    pub node_kappa: Vec<f64>,
    pub cell_kappa: Vec<f64>,
}

/// PML profile: σ and κ grow with the cube of the depth.
const PML_ORDER: f64 = 3.0;
/// κ at the CPML's outer end. Stretching the layer is what keeps it from
/// feeding waves near a waveguide's cutoff, whose fields barely move
/// along the layer: with κ = 1, metal walls and a scatterer let them grow
/// without end.
const PML_KAPPA: f64 = 15.0;

/// What the grid needs besides its axes.
pub(super) struct SpaceSettings {
    /// Samples per axis over each dual cell; 1 is staircasing.
    pub subpixel: usize,
    /// Threads the update may use; `None` picks by the grid.
    pub threads: Option<usize>,
    /// The frequency below which the PML's shift lets waves through
    /// less absorbed, Hz.
    pub pml_shift_frequency: f64,
    /// A matched loss inside the PML, as a share of the highest angular
    /// frequency: E and H decay at the same rate, so it reflects nothing at
    /// normal incidence and damps what the PML's stretching alone would
    /// only just not grow.
    pub pml_loss: f64,
    /// The highest frequency of the run, Hz: lossy metals' impedances are
    /// fitted up to it.
    pub max_frequency: f64,
}

/// The grid with what every component sees, its time step and its PML.
pub(super) struct Space {
    pub x: Line,
    pub z: Line,
    pub layout: Layout,
    /// Per [`Component::index`].
    pub seen: [Seen; 6],
    /// Per [`Component::index`], the points that take the general update.
    pub sites: [Vec<Site>; 6],
    /// Per [`Component::index`], the points whose materials are lossy.
    pub lossy: [Vec<LossSite>; 6],
    pub dt: f64,
    /// 1 / dual length at node p, 1 / size at cell p, along x and z.
    pub ixn: Vec<f64>,
    pub ixc: Vec<f64>,
    pub izn: Vec<f64>,
    pub izc: Vec<f64>,
    pub pml_x: Pml,
    pub pml_z: Pml,
    /// The threads the update splits its loops over.
    pub pool: Pool,
    /// Where conductors' walls cut H.
    pub walls: Walls,
}

impl Space {
    /// The grid over `x` and `z` with `materials` placed on it, its time
    /// step the stable one times `courant`, or `dt` when given.
    pub fn new(
        input: &SolverInput,
        x: Line,
        z: Line,
        materials: &Materials,
        settings: &SpaceSettings,
        courant: f64,
        dt: Option<f64>,
    ) -> Result<Self, String> {
        let layout = Layout::new(&x, &z);
        let threads = settings
            .threads
            .unwrap_or_else(|| automatic_threads(x.len() * z.len()));
        let mut space = Self {
            ixn: inverse_lengths(&x, Lattice::Node),
            ixc: inverse_lengths(&x, Lattice::Cell),
            izn: inverse_lengths(&z, Lattice::Node),
            izc: inverse_lengths(&z, Lattice::Cell),
            x,
            z,
            layout,
            seen: Default::default(),
            sites: Default::default(),
            lossy: Default::default(),
            dt: 0.0,
            pml_x: Pml::default(),
            pml_z: Pml::default(),
            pool: Pool::new(threads),
            walls: Walls::default(),
        };
        for component in Component::ALL {
            let (seen, sites, lossy) =
                space.average(input, materials, component, settings.subpixel)?;
            space.seen[component.index()] = seen;
            space.sites[component.index()] = sites;
            space.lossy[component.index()] = lossy;
        }
        space.resistive(materials)?;
        space.walls();
        space.dt = match dt {
            Some(dt) => dt,
            None => courant * space.stable_dt()?,
        };
        space.coefficients();
        space.walls = Walls::new(
            &mut space,
            materials,
            settings.subpixel > 1,
            settings.max_frequency,
        )?;
        space.pml_x = pml(&space.x, space.dt, settings.pml_shift_frequency);
        space.pml_z = pml(&space.z, space.dt, settings.pml_shift_frequency);
        // Derivatives in the PML divide by its stretch κ.
        let stretch = |inverse: &mut [f64], kappa: &[f64]| {
            for (inverse, kappa) in inverse.iter_mut().zip(kappa) {
                *inverse /= kappa;
            }
        };
        stretch(&mut space.ixn, &space.pml_x.node_kappa);
        stretch(&mut space.ixc, &space.pml_x.cell_kappa);
        stretch(&mut space.izn, &space.pml_z.node_kappa);
        stretch(&mut space.izc, &space.pml_z.cell_kappa);
        if settings.pml_loss > 0.0 {
            space.pml_loss(settings.pml_loss, settings.max_frequency);
        }
        Ok(space)
    }

    /// Adds each sheet's conductance that lets fields through to the E
    /// points along its line: the sheet's share of each point's length
    /// along the line (of its dual cell, for Eᵧ) over its dual cell's
    /// length across it, as a conductivity.
    fn resistive(&mut self, materials: &Materials) -> Result<(), String> {
        let (nx, nz) = (self.x.len(), self.z.len());
        for sheet in &materials.resistive {
            let lines = [&self.x, &self.z];
            let (u, v) = (sheet.axis, 1 - sheet.axis);
            let across = lines[u];
            let Some(q) = (1..=across.len()).find(|&q| {
                (across.nodes[q - 1] - sheet.at).abs() <= 1e-9 * sheet.at.abs().max(1e-3)
            }) else {
                return Err("a sheet's line has no mesh line".into());
            };
            let thick = across.dual[q - 1];
            let along_v = if v == 0 { Component::Ex } else { Component::Ez };
            for component in [along_v, Component::Ey] {
                let (lx, lz) = component.lattice();
                let lattice = [lx, lz];
                let (n_along, line) = ([nx, nz][v], lines[v]);
                for p in span(lattice[v], n_along) {
                    let (low, high) = match lattice[v] {
                        Lattice::Cell => (line.nodes[p - 1], line.nodes[p]),
                        Lattice::Node => line.dual_span(p - 1),
                    };
                    if high < sheet.bounds[v] || low > sheet.bounds[v + 2] {
                        continue;
                    }
                    let covered = (0..EDGE_SAMPLES)
                        .filter(|&k| {
                            let t = low + (k as f64 + 0.5) / EDGE_SAMPLES as f64 * (high - low);
                            let mut at = [0.0; 2];
                            at[u] = sheet.at;
                            at[v] = t;
                            sheet
                                .outline
                                .contains(&crate::data::geometry::Point::xz(at[0], at[1]))
                        })
                        .count();
                    if covered == 0 {
                        continue;
                    }
                    let (px, pz) = if u == 0 { (q, p) } else { (p, q) };
                    let i = self.layout.at(px, pz);
                    if self.sites[component.index()]
                        .iter()
                        .any(|site| site.index == i)
                    {
                        return Err("a sheet lies on a dispersive, nonlinear or varying \
                                    material, whose update its conductance cannot join"
                            .into());
                    }
                    let seen = &mut self.seen[component.index()];
                    if seen.fixed[i] {
                        continue;
                    }
                    seen.sigma[i] +=
                        sheet.conductance * covered as f64 / EDGE_SAMPLES as f64 / thick;
                }
            }
        }
        Ok(())
    }

    /// Adds a loss to every point inside the PML, a rate shared by E and
    /// H that grows as the PML's σ to `share` of the angular frequency of
    /// `max_frequency` per wavelength of the PML's thickness, at its back.
    /// A loss matched so reflects nothing at normal incidence only, and the
    /// more the steeper it rises: tied to the cells as σ is, it grew past ω
    /// on fine meshes and sent back much of what crossed the PML steeply.
    /// Rising as much per wavelength on any mesh, it reflects alike.
    fn pml_loss(&mut self, share: f64, max_frequency: f64) {
        let omega = 2.0 * std::f64::consts::PI * max_frequency;
        let wavelength = super::medium::C_0 / max_frequency;
        let rate = |line: &Line, position: f64| {
            let depth = line.pml_depth(position);
            if depth <= 0.0 {
                return 0.0;
            }
            let thickness = if position < line.nodes[line.first] {
                line.nodes[line.first] - line.nodes[0]
            } else {
                line.nodes[line.len() - 1] - line.nodes[line.last]
            };
            share * omega * thickness / wavelength * depth.powf(PML_ORDER)
        };
        let (nx, nz) = (self.x.len(), self.z.len());
        for component in Component::ALL {
            let (lx, lz) = component.lattice();
            for pz in span(lz, nz) {
                for px in span(lx, nx) {
                    let (x, z) = (position(&self.x, lx, px), position(&self.z, lz, pz));
                    let loss = (rate(&self.x, x) + rate(&self.z, z)) * self.dt / 2.0;
                    if loss == 0.0 {
                        continue;
                    }
                    let i = self.layout.at(px, pz);
                    let seen = &mut self.seen[component.index()];
                    let (a, b) = (seen.a[i], seen.b[i]);
                    if b == 0.0 {
                        continue;
                    }
                    // a = (1 − s)/(1 + s), b = (dt/ε)/(1 + s): s grows by
                    // the loss.
                    let s = (1.0 - a) / (1.0 + a);
                    let step = b * (1.0 + s);
                    seen.a[i] = (1.0 - s - loss) / (1.0 + s + loss);
                    seen.b[i] = step / (1.0 + s + loss);
                }
            }
        }
    }

    /// Every point's material for `component`, averaged over its dual cell,
    /// and the points that take the general update instead.
    fn average(
        &self,
        input: &SolverInput,
        materials: &Materials,
        component: Component,
        subpixel: usize,
    ) -> Result<(Seen, Vec<Site>, Vec<LossSite>), String> {
        let (lx, lz) = component.lattice();
        let (nx, nz) = (self.x.len(), self.z.len());
        let size = self.layout.size();
        let electric = component.electric();
        let axis = materials.along(component);
        // (conduction, dispersive) of each material on this side.
        let losses = |material: usize| {
            let material = &axis.list[material];
            if electric {
                material.electric_losses()
            } else {
                material.magnetic_losses()
            }
        };
        let vacuum = if electric { EPS_0 } else { MU_0 };
        let properties = |material: usize| {
            let material = &axis.list[material];
            if electric {
                (&material.eps_r, &material.sigma)
            } else {
                (&material.mu_r, &material.sigma_m)
            }
        };
        let general = |material: usize| materials.general(component, material);
        let varying = |material: usize| {
            let (value, sigma) = properties(material);
            !general(material) && (value.is_varying() || sigma.is_varying())
        };
        let rect = |line: &Line, lattice: Lattice, p: usize| match lattice {
            Lattice::Node => line.dual_span(p - 1),
            Lattice::Cell => (line.nodes[p - 1], line.nodes[p]),
        };
        let pec = |material: usize| materials.material(material).pec;

        // What each dual cell holds.
        let mut fills = Vec::new();
        for pz in span(lz, nz) {
            let (z0, z1) = rect(&self.z, lz, pz);
            let zc = position(&self.z, lz, pz);
            for px in span(lx, nx) {
                let (x0, x1) = rect(&self.x, lx, px);
                let xc = position(&self.x, lx, px);
                let at = |x: f64, z: f64| materials.at(self.x.clamp(x), self.z.clamp(z));
                let bounds = [
                    self.x.clamp(x0),
                    self.z.clamp(z0),
                    self.x.clamp(x1),
                    self.z.clamp(z1),
                ];
                let mut side = materials.background;
                let fill = if !materials.touched(bounds) {
                    Fill::One(materials.background)
                } else {
                    let center = at(xc, zc);
                    // A coarse look first: most dual cells hold one material.
                    let coarse = samples(x0, x1, z0, z1, 3);
                    let one = coarse.iter().all(|&(x, z)| at(x, z) == center);
                    // An in-plane E edge partly outside a conductor stands
                    // for its open part.
                    let open_edge = || -> Option<usize> {
                        let (from, to) = match component {
                            Component::Ex => ((x0, zc), (x1, zc)),
                            Component::Ez => ((xc, z0), (xc, z1)),
                            _ => return None,
                        };
                        (0..EDGE_SAMPLES)
                            .map(|k| {
                                let t = (k as f64 + 0.5) / EDGE_SAMPLES as f64;
                                at(from.0 + t * (to.0 - from.0), from.1 + t * (to.1 - from.1))
                            })
                            .find(|&material| !pec(material))
                    };
                    let edge = if electric && pec(center) && subpixel > 1 {
                        open_edge()
                    } else {
                        None
                    };
                    // Its value is the open part's where a conductor cuts it.
                    side = edge.unwrap_or(center);
                    if electric && pec(center) && edge.is_none() {
                        Fill::Conductor
                    } else if let Some(material) = edge
                        && one
                    {
                        Fill::One(material)
                    } else if one || subpixel <= 1 {
                        Fill::One(center)
                    } else {
                        let mut points: Vec<Sample> =
                            weighted_samples([x0, xc, x1], [z0, zc, z1], subpixel)
                                .into_iter()
                                .map(|(x, z, weight)| Sample {
                                    x,
                                    z,
                                    material: at(x, z),
                                    weight,
                                })
                                // E does not average into a conductor it is
                                // outside of: what is left fills its cell.
                                .filter(|sample| !(electric && pec(sample.material)))
                                .collect();
                        let total: f64 = points.iter().map(|sample| sample.weight).sum();
                        for sample in &mut points {
                            sample.weight /= total;
                        }
                        match (points.is_empty(), edge) {
                            (true, Some(material)) => Fill::One(material),
                            (true, None) => Fill::Conductor,
                            _ => Fill::Mixed(points),
                        }
                    }
                };
                fills.push((self.layout.at(px, pz), [px, pz], [xc, zc], fill, side));
            }
        }

        // Properties that vary in space, evaluated once where they are
        // sampled. Positions are clamped to the extent, so the PML
        // continues them outward.
        let mut positions = Vec::new();
        for (_, _, [xc, zc], fill, _) in &fills {
            match fill {
                Fill::One(material) if varying(*material) => positions.push([*xc, *zc]),
                // A cell with a general material takes no values here.
                Fill::Mixed(points) if !points.iter().any(|sample| general(sample.material)) => {
                    positions.extend(
                        points
                            .iter()
                            .filter(|sample| varying(sample.material))
                            .map(|sample| [sample.x, sample.z]),
                    )
                }
                _ => {}
            }
        }
        let place = |[x, z]: [f64; 2]| [self.x.clamp(x), 0.0, self.z.clamp(z)];
        let mut runtime = if positions.is_empty() {
            None
        } else {
            axis.runtime(input, positions.iter().map(|&p| place(p)))?
        };
        if let Some(runtime) = &mut runtime {
            axis.evaluate(runtime, 0.0)?;
        }
        let mut next = 0;
        let mut value_at = |material: usize, at: [f64; 2]| -> Result<(f64, f64), String> {
            let (value, sigma) = properties(material);
            let coordinate = if varying(material) {
                next += 1;
                next - 1
            } else {
                0
            };
            let (value, sigma) = (
                value.value(runtime.as_ref(), coordinate),
                sigma.value(runtime.as_ref(), coordinate),
            );
            if !(value > 0.0 && sigma >= 0.0) {
                return Err(format!(
                    "material '{}' has a relative {} of {value} and a conductivity of {sigma} \
                     {}; it must be positive and the conductivity at least 0",
                    axis.list[material].name,
                    if electric {
                        "permittivity"
                    } else {
                        "permeability"
                    },
                    axis.place(place(at))
                ));
            }
            Ok((vacuum * value, sigma))
        };
        // A general point's value bounds it from below, for the time step:
        // each side's smallest over space, time and the axes.
        let lowest = |material: usize| {
            let medium = &materials.media[material];
            if electric { medium.eps } else { medium.mu }
        };

        let mut seen = Seen {
            value: vec![0.0; size],
            sigma: vec![0.0; size],
            fixed: vec![false; size],
            a: vec![0.0; size],
            b: vec![0.0; size],
            side: vec![NO_SIDE; size],
        };
        let mut sites = Vec::new();
        let mut lossy = Vec::new();
        for (index, p, center, fill, side) in fills {
            seen.side[index] = u16::try_from(side).unwrap_or(NO_SIDE);
            // The lossy materials of the dual cell, by how much of it each
            // fills.
            let mut shares: Vec<(usize, f64)> = Vec::new();
            match &fill {
                Fill::Conductor => {}
                Fill::One(material) => shares.push((*material, 1.0)),
                Fill::Mixed(points) => {
                    for sample in points {
                        match shares.iter_mut().find(|(m, _)| *m == sample.material) {
                            Some((_, weight)) => *weight += sample.weight,
                            None => shares.push((sample.material, sample.weight)),
                        }
                    }
                }
            }
            shares.retain(|&(material, _)| {
                let (conduction, dispersive) = losses(material);
                conduction || dispersive
            });
            if !shares.is_empty() {
                let total: f64 = shares.iter().map(|(_, weight)| weight).sum();
                for (_, weight) in &mut shares {
                    *weight /= total;
                }
                let (conduction, dispersive) =
                    shares
                        .iter()
                        .fold((false, false), |(c, d), &(material, _)| {
                            let (conduction, dispersive) = losses(material);
                            (c || conduction, d || dispersive)
                        });
                lossy.push(LossSite {
                    index,
                    p,
                    shares,
                    conduction,
                    dispersive,
                });
            }
            let (value, sigma, fixed) = match fill {
                Fill::Conductor => (vacuum, 0.0, true),
                Fill::One(material) if general(material) => {
                    sites.push(Site {
                        index,
                        sides: vec![(material, 1.0)],
                        position: center,
                    });
                    (lowest(material), 0.0, false)
                }
                Fill::One(material) => {
                    let (value, sigma) = value_at(material, center)?;
                    (value, sigma, false)
                }
                Fill::Mixed(points) if points.iter().any(|sample| general(sample.material)) => {
                    let mut sides: Vec<(usize, f64)> = Vec::new();
                    for sample in &points {
                        match sides.iter_mut().find(|(m, _)| *m == sample.material) {
                            Some((_, weight)) => *weight += sample.weight,
                            None => sides.push((sample.material, sample.weight)),
                        }
                    }
                    let value = sides.iter().map(|&(m, w)| w * lowest(m)).sum();
                    sites.push(Site {
                        index,
                        sides,
                        position: center,
                    });
                    (value, 0.0, false)
                }
                Fill::Mixed(points) => {
                    let valued = points
                        .iter()
                        .map(|sample| {
                            let (value, sigma) = value_at(sample.material, [sample.x, sample.z])?;
                            Ok((sample.x, sample.z, value, sigma, sample.weight))
                        })
                        .collect::<Result<Vec<_>, String>>()?;
                    let (value, sigma) = mixed(&valued, (center[0], center[1]), component);
                    (value, sigma, false)
                }
            };
            seen.value[index] = value;
            seen.sigma[index] = sigma;
            seen.fixed[index] = fixed;
        }
        Ok((seen, sites, lossy))
    }

    /// Tangential E on electric walls, and the PML's backing walls, is
    /// held at 0.
    fn walls(&mut self) {
        let (nx, nz) = (self.x.len(), self.z.len());
        let layout = self.layout;
        let x_walls = self
            .x
            .ends
            .map(|end| matches!(end, End::Electric | End::Open));
        let z_walls = self
            .z
            .ends
            .map(|end| matches!(end, End::Electric | End::Open));
        // On x faces Eᵧ and E_z are tangential; on z faces Eᵧ and Eₓ.
        for component in [Component::Ey, Component::Ez] {
            let (_, lz) = component.lattice();
            let seen = &mut self.seen[component.index()];
            for pz in span(lz, nz) {
                for (side, px) in [(0, 1), (1, nx)] {
                    if x_walls[side] {
                        seen.fixed[layout.at(px, pz)] = true;
                    }
                }
            }
        }
        for component in [Component::Ey, Component::Ex] {
            let (lx, _) = component.lattice();
            let seen = &mut self.seen[component.index()];
            for px in span(lx, nx) {
                for (side, pz) in [(0, 1), (1, nz)] {
                    if z_walls[side] {
                        seen.fixed[layout.at(px, pz)] = true;
                    }
                }
            }
        }
    }

    /// The largest stable time step: from Gershgorin's bound on the
    /// curl–curl operator of each system, ω² ≤ 2 max_i A_ii.
    fn stable_dt(&self) -> Result<f64, String> {
        let (nx, nz) = (self.x.len(), self.z.len());
        let at = |px, pz| self.layout.at(px, pz);
        let inverse = |component: Component, index: usize| {
            let seen = &self.seen[component.index()];
            if seen.fixed[index] || seen.value[index] <= 0.0 {
                0.0
            } else {
                1.0 / seen.value[index]
            }
        };
        // A ghost cell stands for the wrapped one on a periodic axis.
        let cell = |line: &Line, inverse: &[f64], p: usize| -> Option<(usize, f64)> {
            let n = line.len();
            if (1..n).contains(&p) {
                Some((p, inverse[p]))
            } else if line.periodic() {
                let wrapped = if p == 0 { n - 1 } else { 1 };
                Some((wrapped, inverse[wrapped]))
            } else {
                None
            }
        };
        let mut largest: f64 = 0.0;
        // Eᵧ couples to Hₓ above and below, H_z left and right.
        for pz in span(Lattice::Node, nz) {
            for px in span(Lattice::Node, nx) {
                let index = at(px, pz);
                let e = inverse(Component::Ey, index);
                if e == 0.0 {
                    continue;
                }
                let mut sum = 0.0;
                for p in [pz - 1, pz] {
                    if let Some((p, length)) = cell(&self.z, &self.izc, p) {
                        sum += self.izn[pz] * length * inverse(Component::Hx, at(px, p));
                    }
                }
                for p in [px - 1, px] {
                    if let Some((p, length)) = cell(&self.x, &self.ixc, p) {
                        sum += self.ixn[px] * length * inverse(Component::Hz, at(p, pz));
                    }
                }
                largest = largest.max(e * sum);
            }
        }
        // Hᵧ couples to Eₓ above and below, E_z left and right.
        for pz in span(Lattice::Cell, nz) {
            for px in span(Lattice::Cell, nx) {
                let index = at(px, pz);
                let h = inverse(Component::Hy, index);
                let mut sum = 0.0;
                for node in [pz, pz + 1] {
                    sum += self.izc[pz] * self.izn[node] * inverse(Component::Ex, at(px, node));
                }
                for node in [px, px + 1] {
                    sum += self.ixc[px] * self.ixn[node] * inverse(Component::Ez, at(node, pz));
                }
                largest = largest.max(h * sum);
            }
        }
        if !(largest > 0.0 && largest.is_finite()) {
            return Err("the grid has no field to step".into());
        }
        Ok(2.0 / (2.0 * largest).sqrt())
    }

    /// The update's coefficients, conductivity centered in time.
    fn coefficients(&mut self) {
        let dt = self.dt;
        for seen in &mut self.seen {
            for index in 0..seen.value.len() {
                let value = seen.value[index];
                if seen.fixed[index] || value <= 0.0 {
                    seen.a[index] = 0.0;
                    seen.b[index] = 0.0;
                    continue;
                }
                let loss = seen.sigma[index] * dt / (2.0 * value);
                seen.a[index] = (1.0 - loss) / (1.0 + loss);
                seen.b[index] = dt / value / (1.0 + loss);
            }
        }
    }

    /// Fails if a general point's dual cell reaches an open face: the PML
    /// continues each cell's material outward, which only materials that
    /// are constant in time, linear and not dispersive survive.
    pub fn open_faces_plain(&self, materials: &Materials) -> Result<(), String> {
        let faces = [(&self.x, 0, "x"), (&self.z, 1, "z")];
        for sites in &self.sites {
            for site in sites {
                for &(line, axis, name) in &faces {
                    let at = site.position[axis];
                    let low = line.ends[0] == End::Open && at < line.nodes[line.first + 1];
                    let high = line.ends[1] == End::Open && at > line.nodes[line.last - 1];
                    if !(low || high) {
                        continue;
                    }
                    let (material, _) = site.sides[0];
                    return Err(format!(
                        "material '{}' reaches the open {name}_{} face; the PML there takes only \
                         materials that are constant in time, linear and not dispersive, so pad \
                         the face with one",
                        materials.material(material).name,
                        if low { "min" } else { "max" }
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn seen(&self, component: Component) -> &Seen {
        &self.seen[component.index()]
    }

    /// How many points of each system the update touches, for its cost.
    pub fn points(&self) -> usize {
        self.x.len() * self.z.len()
    }

    /// Each node's share of the extent along an axis, m: its dual length
    /// inside the extent, a wrapped node counted once.
    pub fn weights(line: &Line, lattice: Lattice) -> Vec<f64> {
        let n = line.len();
        let mut weights = vec![0.0; n + 1];
        match lattice {
            Lattice::Node => {
                for i in line.first..=line.last {
                    let left = if i > line.first { line.h[i - 1] } else { 0.0 };
                    let right = if i < line.last { line.h[i] } else { 0.0 };
                    weights[i + 1] = (left + right) / 2.0;
                }
                if line.periodic() {
                    weights[1] = line.dual[0];
                    weights[n] = 0.0;
                }
            }
            Lattice::Cell => {
                weights[line.first + 1..line.last + 1]
                    .copy_from_slice(&line.h[line.first..line.last]);
            }
        }
        weights
    }
}

/// `count` × `count` points at the centers of equal parts of a rectangle.
fn samples(x0: f64, x1: f64, z0: f64, z1: f64, count: usize) -> Vec<(f64, f64)> {
    let mut points = Vec::with_capacity(count * count);
    for j in 0..count {
        let z = z0 + (j as f64 + 0.5) / count as f64 * (z1 - z0);
        for i in 0..count {
            let x = x0 + (i as f64 + 0.5) / count as f64 * (x1 - x0);
            points.push((x, z));
        }
    }
    points
}

/// `count` × `count` samples of the dual cell from `x[0]` to `x[2]` and
/// `z[0]` to `z[2]`, with their shares of its area. Where the point,
/// `x[1]` or `z[1]`, is a node inside the cell, each half is sampled on its
/// own: a mesh line is where an object's edge is, so a face on it splits
/// the cell exactly however unequal its halves.
fn weighted_samples(x: [f64; 3], z: [f64; 3], count: usize) -> Vec<(f64, f64, f64)> {
    let axis = |[low, point, high]: [f64; 3]| -> Vec<(f64, f64)> {
        let length = high - low;
        let inside = point > low + 1e-9 * length && point < high - 1e-9 * length;
        let pieces: Vec<(f64, f64, usize)> = if inside && count >= 2 {
            let half = count.div_ceil(2);
            vec![(low, point, half), (point, high, half)]
        } else {
            vec![(low, high, count)]
        };
        pieces
            .into_iter()
            .flat_map(|(start, end, n)| {
                (0..n).map(move |k| {
                    let at = start + (k as f64 + 0.5) / n as f64 * (end - start);
                    (at, (end - start) / n as f64 / length)
                })
            })
            .collect()
    };
    let (xs, zs) = (axis(x), axis(z));
    let mut points = Vec::with_capacity(xs.len() * zs.len());
    for &(z, wz) in &zs {
        for &(x, wx) in &xs {
            points.push((x, z, wx * wz));
        }
    }
    points
}

/// The diagonal average of a mixed dual cell for `component`: with n the
/// interface's normal, 1/ε = (u·n)² ⟨1/ε⟩ + (1 − (u·n)²) / ⟨ε⟩.
fn mixed(
    points: &[(f64, f64, f64, f64, f64)],
    (xc, zc): (f64, f64),
    component: Component,
) -> (f64, f64) {
    let (mut mean, mut mean_inverse, mut sigma) = (0.0, 0.0, 0.0);
    let (mut gx, mut gz, mut sxx, mut szz) = (0.0, 0.0, 0.0, 0.0);
    // The weights sum to 1.
    for &(x, z, value, conductivity, weight) in points {
        mean += weight * value;
        mean_inverse += weight / value;
        sigma += weight * conductivity;
        let (dx, dz) = (x - xc, z - zc);
        gx += weight * value * dx;
        gz += weight * value * dz;
        sxx += weight * dx * dx;
        szz += weight * dz * dz;
    }
    let value = match component.direction() {
        // Along y every interface is tangential.
        None => mean,
        Some((ux, uz)) => {
            let (nx, nz) = (
                if sxx > 0.0 { gx / sxx } else { 0.0 },
                if szz > 0.0 { gz / szz } else { 0.0 },
            );
            let norm = (nx * nx + nz * nz).sqrt();
            let across = if norm > 0.0 {
                let dot = (ux * nx + uz * nz) / norm;
                dot * dot
            } else {
                0.5
            };
            1.0 / (across * mean_inverse + (1.0 - across) / mean)
        }
    };
    (value, sigma)
}

/// 1 / length per p: dual lengths at nodes, sizes at cells; 0 at ghosts.
fn inverse_lengths(line: &Line, lattice: Lattice) -> Vec<f64> {
    let n = line.len();
    let mut inverse = vec![0.0; n + 1];
    match lattice {
        Lattice::Node => {
            for i in 0..n {
                inverse[i + 1] = 1.0 / line.dual[i];
            }
        }
        Lattice::Cell => {
            for c in 0..n - 1 {
                inverse[c + 1] = 1.0 / line.h[c];
            }
        }
    }
    inverse
}

/// The CPML of an axis: σ = σ_max d³, κ = 1 + (κ_max − 1) d³ and
/// α = α_max (1 − d) at depth d, with σ_max = 0.8 (m + 1) / (η₀ h) for the
/// end cell h.
fn pml(line: &Line, dt: f64, shift_frequency: f64) -> Pml {
    let n = line.len();
    let eta_0 = (super::medium::MU_0 / EPS_0).sqrt();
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
        let a = if sigma > 0.0 {
            sigma / (sigma + kappa * alpha) * (b - 1.0)
        } else {
            0.0
        };
        Some((b, a, kappa))
    };
    let mut pml = Pml {
        node_b: vec![0.0; n + 1],
        node_a: vec![0.0; n + 1],
        cell_b: vec![0.0; n + 1],
        cell_a: vec![0.0; n + 1],
        nodes: Vec::new(),
        cells: Vec::new(),
        node_kappa: vec![1.0; n + 1],
        cell_kappa: vec![1.0; n + 1],
    };
    for p in span(Lattice::Node, n) {
        if let Some((b, a, kappa)) = coefficients(position(line, Lattice::Node, p)) {
            pml.node_kappa[p] = kappa;
            pml.node_b[p] = b;
            pml.node_a[p] = a;
            pml.nodes.push(p);
        }
    }
    for p in span(Lattice::Cell, n) {
        if let Some((b, a, kappa)) = coefficients(position(line, Lattice::Cell, p)) {
            pml.cell_kappa[p] = kappa;
            pml.cell_b[p] = b;
            pml.cell_a[p] = a;
            pml.cells.push(p);
        }
    }
    pml
}
