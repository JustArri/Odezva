//! Lumped elements, discrete ports and sources on the 3D grid: each a path
//! of E edges between two nodes, its device on the path's middle edge (or
//! the free edge nearest it) and the rest a perfect wire, as CST's
//! discrete edge ports are.
//!
//! A path runs from the element's position to its end along x, then y,
//! then z, through the grid's nodes. Its wire edges hold E at 0; its device
//! edge, of length Δ and dual area A, sees V = E Δ and carries a current I,
//! which enters the edge's update as the current density I / A.
//!
//! The shared [`odezva_fdtd::elements`] steps a device as a sheet of E
//! against its current J, as `E⁺ = free − cb J`. With the sheet's scale s
//! (a diode's, a source's or a circuit's pitch, 1 m for the rest), its E is
//! V/s and its J is I/s: the edge's weight g = ±Δ/s and its coupling
//! h = ±s/A, ± by the path's direction there. A device's energy and power
//! are its engine's times s².

use super::{
    fields::Fields,
    space::{Component, Lattice, Space},
};
use crate::{data::model::Model, jobs::solver::SolverInput};
use odezva_fdtd::elements::{Elements, Run, Totals};

/// A sheet as a GPU steps it: its E's place among the fields, the weight
/// g of its sheet's E and its coupling cb.
pub(super) struct GpuSheet {
    pub place: usize,
    pub g: f64,
    pub cb: f64,
}

/// A device's edge: the component and array index of its E, its weight g
/// and coupling h.
#[derive(Debug, Clone)]
pub(super) struct Edge {
    pub component: Component,
    pub index: usize,
    g: f64,
    h: f64,
    scale: f64,
}

/// The elements with their edges, once the grid is built.
pub(super) struct Edges {
    pub elements: Elements,
    pub list: Vec<Edge>,
    /// What attaching left out, for the run's warnings.
    pub notes: Vec<String>,
}

/// How far a position may lie from a mesh line, relative to the cell.
const SNAP: f64 = 1e-6;

impl Edges {
    pub fn new(input: &SolverInput, model: &Model) -> Result<Self, String> {
        Ok(Self {
            elements: Elements::new(input, model)?,
            list: Vec::new(),
            notes: Vec::new(),
        })
    }

    pub fn is_empty(&self) -> bool {
        self.elements.is_empty()
    }

    /// Where mesh lines must lie along `axis`: every path's ends.
    pub fn breakpoints(&self, axis: usize) -> Vec<f64> {
        self.elements
            .list
            .iter()
            .flat_map(|element| std::iter::once(element.position).chain(element.end))
            .map(|point| point[axis])
            .collect()
    }

    /// Whether a path crosses the plane at `at` normal to `axis`: its
    /// device cannot then sit on the plane, its edges falling evenly on
    /// either side, so the run cannot use it as a mirror plane.
    pub fn cross(&self, axis: usize, at: f64, tolerance: f64) -> bool {
        self.elements.list.iter().any(|element| {
            element.end.is_some_and(|end| {
                let (a, b) = (element.position[axis], end[axis]);
                a.min(b) < at - tolerance && a.max(b) > at + tolerance
            })
        })
    }

    /// Finds each path on the grid: holds its wire edges at 0 and checks its
    /// device edge can take the device: not held, not cut by a conductor's
    /// wall, not taking the general update, and no edge shared with another
    /// path.
    pub fn attach(
        &mut self,
        space: &mut Space,
        materials: &super::Materials,
    ) -> Result<(), String> {
        let size = space.layout.size();
        // Each edge taken: by which sheet's block, if any, and whether as a
        // wire.
        let mut used: Vec<(Component, usize, Option<usize>, bool)> = Vec::new();
        let mut wires = Vec::new();
        let mut list = Vec::new();
        let mut dispersed: Vec<String> = Vec::new();
        for element in &self.elements.list {
            let what = element.what();
            let end = element.end.ok_or_else(|| {
                format!("{what} has no end: a 3D element spans a path of edges between two points")
            })?;
            let node = |axis: usize, value: f64| -> Result<usize, String> {
                let line = &space.lines[axis];
                let k = (line.first..=line.last)
                    .min_by(|&a, &b| {
                        (line.nodes[a] - value)
                            .abs()
                            .total_cmp(&(line.nodes[b] - value).abs())
                    })
                    .ok_or("the grid has no nodes")?;
                let cell = line.h[k.min(line.h.len() - 1)];
                if (line.nodes[k] - value).abs() > SNAP * cell {
                    return Err(format!("{what} ends off the mesh lines"));
                }
                Ok(k)
            };
            let mut at = [0; 3];
            let mut to = [0; 3];
            for axis in 0..3 {
                at[axis] = node(axis, element.position[axis])?;
                to[axis] = node(axis, end[axis])?;
            }
            // The path's edges: axis, the p of each lattice, and direction.
            let mut path = Vec::new();
            for axis in 0..3 {
                while at[axis] != to[axis] {
                    let forward = to[axis] > at[axis];
                    let low = if forward { at[axis] } else { at[axis] - 1 };
                    let mut p = at.map(|k| k + 1);
                    p[axis] = low + 1;
                    path.push((axis, p, if forward { 1.0 } else { -1.0 }));
                    at[axis] = if forward { at[axis] + 1 } else { at[axis] - 1 };
                }
            }
            if path.is_empty() {
                return Err(format!("{what} ends where it starts"));
            }
            // The device takes the middle edge, or if the grid holds that one
            // at 0 or a wall cuts it, the free edge nearest the middle: a
            // part from pad center to pad center has its one free edge in
            // the gap, wherever the pads' mesh lines fall.
            let free = |&(axis, p, _): &(usize, [usize; 3], f64)| {
                let component = Component::along(true, axis);
                let index = space.layout.at(p);
                let place = component.index() * size + index;
                let entry = match space.walls.wire_edge(place) {
                    Some(before) => &space.table[before as usize],
                    None => space.entry(component, index),
                };
                let site = space.sites[component.index()]
                    .iter()
                    .any(|site| site.index == index);
                (site || entry.a != 0.0 || entry.b != 0.0)
                    && space.walls.share(component, index) >= 1.0
            };
            let middle = (0..path.len())
                .filter(|&k| free(&path[k]))
                .min_by_key(|&k| (k.abs_diff(path.len() / 2), k))
                .unwrap_or(path.len() / 2);
            for (k, &(axis, p, sign)) in path.iter().enumerate() {
                let component = Component::along(true, axis);
                let index = space.layout.at(p);
                let found = space.sites[component.index()]
                    .iter()
                    .position(|site| site.index == index);
                if let Some(k) = found {
                    // A dispersive material, as a dielectric with a loss
                    // tangent, gives the edge its value at the band and no
                    // dispersion: one edge of it, against the device's or
                    // the wire's own update.
                    let site = &space.sites[component.index()][k];
                    if !site
                        .sides
                        .iter()
                        .all(|&(material, _)| materials.dispersive_only(axis, material))
                    {
                        return Err(format!(
                            "{what} meets a time-varying or nonlinear material, which 3D FDTD \
                             elements cannot share an edge with; put a constant material \
                             around it"
                        ));
                    }
                    let (value, sigma) = site.sides.iter().fold((0.0, 0.0), |(e, s), &(m, w)| {
                        let values = materials.values[m][axis];
                        (e + w * values.eps, s + w * values.sigma)
                    });
                    space.sites[component.index()].swap_remove(k);
                    space.set_entry(component, index, value, sigma);
                    if !dispersed.contains(&what) {
                        dispersed.push(what.clone());
                    }
                }
                let block = element.block();
                let wire = k != middle;
                // A multiport block's ports may share wire, as its ports
                // share the part's ground pad; nothing else shares an edge.
                let clash = used.iter().any(|&(c, i, other, other_wire)| {
                    (c, i) == (component, index)
                        && !(wire && other_wire && block.is_some() && other == block)
                });
                if clash {
                    return Err(format!("{what} shares an edge with another element"));
                }
                used.push((component, index, block, wire));
                if k != middle {
                    wires.push(component.index() * size + index);
                    continue;
                }
                // A device in a thin wire: the wire leaves the edge to it.
                let place = component.index() * size + index;
                if let Some(before) = space.walls.wire_edge(place) {
                    space.places[place] = before;
                }
                let entry = space.entry(component, index);
                if entry.a == 0.0 && entry.b == 0.0 {
                    return Err(format!(
                        "{what} has its device on an edge the grid holds at 0: in a perfect \
                         conductor, on an electric or open face, or on the far face of a \
                         periodic axis, which copies the near one"
                    ));
                }
                if space.walls.share(component, index) < 1.0 {
                    return Err(format!(
                        "{what} has its device on an edge a conductor's wall cuts; move it \
                         clear of the conductor"
                    ));
                }
                let scale = element.scale();
                let others = [(axis + 1) % 3, (axis + 2) % 3];
                let length = space.length[axis][Lattice::Cell.index()][p[axis]];
                let area: f64 = others
                    .iter()
                    .map(|&other| space.length[other][Lattice::Node.index()][p[other]])
                    .product();
                list.push(Edge {
                    component,
                    index,
                    g: sign * length / scale,
                    h: sign * scale / area,
                    scale,
                });
            }
        }
        for place in wires {
            space.places[place] = 0;
        }
        self.list = list;
        self.notes = dispersed
            .into_iter()
            .map(|what| {
                format!(
                    "{what} lies in a dispersive material, whose dispersion its edges leave \
                     out: they take its permittivity and conductivity at the band"
                )
            })
            .collect();
        Ok(())
    }

    /// Each sheet's sign: a diode, a source or a circuit at 0° runs
    /// forward along its path, at 180° backward.
    fn signs(&self) -> Result<Vec<f64>, String> {
        self.elements
            .list
            .iter()
            .map(|element| match element.angle() {
                None => Ok(1.0),
                Some(angle) if angle.sin().abs() < 1e-9 => Ok(angle.cos().signum()),
                Some(_) => Err(format!(
                    "{} must point along its path, at 0° or 180°",
                    element.what()
                )),
            })
            .collect()
    }

    /// What a sheet's engine powers and energies are multiplied by: s², m².
    pub fn weight(&self, index: usize) -> f64 {
        self.list[index].scale.powi(2)
    }

    /// A sheet's scale s, m.
    pub fn scale(&self, index: usize) -> f64 {
        self.list[index].scale
    }

    /// The elements of one run.
    pub fn run<'a>(&'a self, input: &SolverInput, space: &Space) -> Result<EdgeRun<'a>, String> {
        let couplings: Vec<f64> = self
            .list
            .iter()
            .map(|edge| space.entry(edge.component, edge.index).b * edge.h)
            .collect();
        let cb = self
            .list
            .iter()
            .zip(&couplings)
            .map(|(edge, c)| edge.g * c)
            .collect();
        Ok(EdgeRun {
            edges: self,
            run: self.elements.run(input, self.signs()?)?,
            couplings,
            cb,
            before: vec![0.0; self.list.len()],
        })
    }
}

/// The elements during one run.
pub(super) struct EdgeRun<'a> {
    edges: &'a Edges,
    run: Run<'a>,
    /// Per sheet: b h, what its edge's E takes of the sheet's current.
    couplings: Vec<f64>,
    /// Per sheet: g b h.
    cb: Vec<f64>,
    /// Per sheet: its E before the E update.
    before: Vec<f64>,
}

impl<'a> EdgeRun<'a> {
    /// A run of the same elements that only plans their steps, for a GPU:
    /// see [`Run::affine`].
    pub fn planner(&self, input: &SolverInput) -> Result<Run<'a>, String> {
        self.edges.elements.run(input, self.edges.signs()?)
    }

    /// The sheets as a GPU steps them, in a grid of `size` points.
    pub fn gpu_sheets(&self, size: usize) -> Vec<GpuSheet> {
        self.edges
            .list
            .iter()
            .zip(&self.cb)
            .map(|(edge, &cb)| GpuSheet {
                place: edge.component.index() * size + edge.index,
                g: edge.g,
                cb,
            })
            .collect()
    }

    /// Puts each sheet's E as a GPU's update left it, its sheet's `free`,
    /// on its edge, for [`EdgeRun::step`] to take.
    pub fn set_free(&self, fields: &mut Fields, free: &[f32]) {
        for (edge, &value) in self.edges.list.iter().zip(free) {
            let now = fields.at(edge.component, edge.index);
            fields.add_at(edge.component, edge.index, value as f64 / edge.g - now);
        }
    }

    /// Each sheet's E.
    pub fn sheets(&self, fields: &Fields) -> Vec<f64> {
        self.edges
            .list
            .iter()
            .map(|edge| edge.g * fields.at(edge.component, edge.index))
            .collect()
    }

    /// Keeps the sheets' E before the E update.
    pub fn keep(&mut self, fields: &Fields) {
        self.before = self.sheets(fields);
    }

    /// What the driven sheet `index` drives for a signal of `signal`, in
    /// its engine's units.
    pub fn source(&self, index: usize, signal: f64) -> f64 {
        self.run.source(index, signal)
    }

    /// Advances the elements to `time`, with E as the update left it, and
    /// writes their currents into E. `drive` lists the driven sheets and
    /// their sources before and after the step.
    pub fn step(
        &mut self,
        dt: f64,
        fields: &mut Fields,
        time: f64,
        drive: &[(usize, f64, f64)],
    ) -> Result<(), String> {
        let free = self.sheets(fields);
        let mut e = free.clone();
        self.run
            .step(dt, &self.cb, &mut e, &self.before, time, drive)?;
        for (k, edge) in self.edges.list.iter().enumerate() {
            let current = (free[k] - e[k]) / self.cb[k];
            fields.add_at(edge.component, edge.index, -(self.couplings[k] * current));
        }
        Ok(())
    }

    /// The energy the elements hold now, J.
    pub fn energy(&self, fields: &Fields) -> f64 {
        self.run
            .energy_weighted(&self.sheets(fields), |k| self.edges.weight(k))
    }

    /// The run's books, J.
    pub fn totals(&self, fields: &Fields) -> Totals {
        self.run
            .totals_weighted(&self.sheets(fields), |k| self.edges.weight(k))
    }

    /// A driven port's or source's voltage now and the current it drove
    /// into the structure over the last step, V and A.
    pub fn delivered(&self, index: usize, fields: &Fields) -> (f64, f64) {
        let (e, current) = self.run.delivered(index, &self.sheets(fields));
        let scale = self.edges.scale(index);
        (e * scale, current * scale)
    }

    /// An element's E and current one step back, for the energy balance.
    pub fn loss(&self, index: usize) -> (f64, f64) {
        self.run.loss(index)
    }
}
