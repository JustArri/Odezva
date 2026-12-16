//! Lumped elements, discrete ports and sources on the 2D grid: each an
//! edge of E components that the shared [`odezva_fdtd::elements`] steps as
//! one sheet.
//!
//! An edge along y through a point is one Eᵧ (TE_y): a line along y whose
//! device sees V = Eᵧ s over a length s and carries a line current I. An
//! edge in the plane is a chain of Eₓ or E_z (TM_y) between two mesh lines,
//! extended along y: its device sees V = ∫E·dl and carries a current I' per
//! unit length in y. The scale s is a diode's, a source's or a circuit's
//! pitch, the period of its array along y, and 1 m for the rest, whose
//! values then hold for a 1 m length of line or strip.
//!
//! The engine steps a sheet's E against its current J as `E⁺ = free −
//! cb J`. Its E is V/s, and its J is I' in the plane or I/s along y. Each
//! component takes the current density J hᵢ, hᵢ being ±1 over the width
//! of its dual cell across the edge in the plane, or s over its dual area
//! along y, so with the edge's weights gᵢ (±Δᵢ/s along its cells, or 1),
//! the sheet's free E is Σ gᵢ freeᵢ and its cb Σ gᵢ bᵢ hᵢ. A sheet's
//! energy and power are its engine's times s, per unit length in y.

use super::{
    fields::Fields,
    space::{Component, Space, System},
};
use crate::{data::model::Model, jobs::solver::SolverInput};
use odezva_fdtd::elements::{Elements, Run, Totals};

/// One sheet's components: array index, weight g and coupling h.
#[derive(Debug, Clone)]
pub(super) struct Edge {
    pub component: Component,
    points: Vec<(usize, f64, f64)>,
    /// Along +y, or from its position to its end: forward.
    scale: f64,
}

/// The elements with their edges, once the grid is built.
pub(super) struct Edges {
    pub elements: Elements,
    pub list: Vec<Edge>,
}

/// How far a position may lie from a mesh line, relative to the cell.
const SNAP: f64 = 1e-6;

impl Edges {
    pub fn new(input: &SolverInput, model: &Model) -> Result<Self, String> {
        Ok(Self {
            elements: Elements::new(input, model)?,
            list: Vec::new(),
        })
    }

    pub fn is_empty(&self) -> bool {
        self.elements.is_empty()
    }

    /// Where mesh lines must lie, along x and along z.
    pub fn breakpoints(&self) -> (Vec<f64>, Vec<f64>) {
        let (mut x, mut z) = (Vec::new(), Vec::new());
        for element in &self.elements.list {
            for point in std::iter::once(element.position).chain(element.end) {
                x.push(point[0]);
                z.push(point[2]);
            }
        }
        (x, z)
    }

    /// Finds each sheet's components on the grid, and checks they can take
    /// it: not held at 0, not taking the general update, and no component
    /// shared with another edge.
    pub fn attach(&mut self, space: &Space) -> Result<(), String> {
        let node = |line: &super::grid::Line, value: f64, what: &str| {
            let i = (line.first..=line.last)
                .min_by(|&a, &b| {
                    (line.nodes[a] - value)
                        .abs()
                        .total_cmp(&(line.nodes[b] - value).abs())
                })
                .ok_or("the grid has no nodes")?;
            let cell = line.h[i.min(line.h.len() - 1)];
            if (line.nodes[i] - value).abs() > SNAP * cell {
                return Err(format!("{what} lies off the mesh lines"));
            }
            Ok(i)
        };
        let mut list = Vec::new();
        let mut used: Vec<(Component, usize)> = Vec::new();
        for element in &self.elements.list {
            let what = element.what();
            let scale = element.scale();
            let [x0, _, z0] = element.position;
            let (i0, k0) = (node(&space.x, x0, &what)?, node(&space.z, z0, &what)?);
            let edge = match element.end {
                None => Edge {
                    component: Component::Ey,
                    points: vec![(
                        space.layout.at(i0 + 1, k0 + 1),
                        1.0,
                        scale / (space.x.dual[i0] * space.z.dual[k0]),
                    )],
                    scale,
                },
                Some([x1, _, z1]) => {
                    let (i1, k1) = (node(&space.x, x1, &what)?, node(&space.z, z1, &what)?);
                    let points = if k1 == k0 && i1 != i0 {
                        let d = if i1 > i0 { 1.0 } else { -1.0 };
                        (i0.min(i1)..i0.max(i1))
                            .map(|j| {
                                (
                                    space.layout.at(j + 1, k0 + 1),
                                    d * space.x.h[j] / scale,
                                    d / space.z.dual[k0],
                                )
                            })
                            .collect()
                    } else if i1 == i0 && k1 != k0 {
                        let d = if k1 > k0 { 1.0 } else { -1.0 };
                        (k0.min(k1)..k0.max(k1))
                            .map(|j| {
                                (
                                    space.layout.at(i0 + 1, j + 1),
                                    d * space.z.h[j] / scale,
                                    d / space.x.dual[i0],
                                )
                            })
                            .collect()
                    } else {
                        return Err(format!(
                            "{what} must run along x or z over at least one cell"
                        ));
                    };
                    Edge {
                        component: if k1 == k0 {
                            Component::Ex
                        } else {
                            Component::Ez
                        },
                        points,
                        scale,
                    }
                }
            };
            let seen = space.seen(edge.component);
            for &(index, ..) in &edge.points {
                if seen.fixed[index] {
                    return Err(format!(
                        "{what} reaches into a perfect conductor or onto an electric wall"
                    ));
                }
                if space.sites[edge.component.index()]
                    .iter()
                    .any(|site| site.index == index)
                {
                    return Err(format!(
                        "{what} meets a time-varying, dispersive or nonlinear material, which \
                         2D FDTD elements cannot share a point with; put a constant material \
                         around it"
                    ));
                }
                if used.contains(&(edge.component, index)) {
                    return Err(format!("{what} shares the grid with another edge"));
                }
                used.push((edge.component, index));
            }
            list.push(edge);
        }
        self.list = list;
        Ok(())
    }

    /// Each sheet's sign: a diode, a source or a circuit at 0° runs
    /// forward along its edge, at 180° backward.
    fn signs(&self) -> Result<Vec<f64>, String> {
        self.elements
            .list
            .iter()
            .map(|element| match element.angle() {
                None => Ok(1.0),
                Some(angle) if angle.sin().abs() < 1e-9 => Ok(angle.cos().signum()),
                Some(_) => Err(format!(
                    "{} must point along its edge, at 0° or 180°",
                    element.what()
                )),
            })
            .collect()
    }

    /// The system the sheet `index` acts in.
    pub fn system(&self, index: usize) -> System {
        self.list[index].component.system()
    }

    /// A sheet's scale s, m: its powers and energies per unit length in y
    /// are its engine's times s.
    pub fn scale(&self, index: usize) -> f64 {
        self.list[index].scale
    }

    /// The elements of one run.
    pub fn run<'a>(&'a self, input: &SolverInput, space: &Space) -> Result<EdgeRun<'a>, String> {
        let couplings: Vec<Vec<f64>> = self
            .list
            .iter()
            .map(|edge| {
                let b = &space.seen(edge.component).b;
                edge.points.iter().map(|&(i, _, h)| b[i] * h).collect()
            })
            .collect();
        let cb = self
            .list
            .iter()
            .zip(&couplings)
            .map(|(edge, couplings)| {
                edge.points
                    .iter()
                    .zip(couplings)
                    .map(|(&(_, g, _), c)| g * c)
                    .sum()
            })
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
    /// Per sheet and point: bᵢ hᵢ, what the point's E takes of the sheet's
    /// current.
    couplings: Vec<Vec<f64>>,
    /// Per sheet: Σ gᵢ bᵢ hᵢ.
    cb: Vec<f64>,
    /// Per sheet: its E before the E update.
    before: Vec<f64>,
}

impl EdgeRun<'_> {
    /// Each sheet's E, 0 where the run lacks its system.
    pub fn sheets(&self, fields: &Fields) -> Vec<f64> {
        self.edges
            .list
            .iter()
            .map(|edge| {
                if !fields.has(edge.component.system()) {
                    return 0.0;
                }
                let values = fields.component(edge.component);
                edge.points.iter().map(|&(i, g, _)| g * values[i]).sum()
            })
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
            if !fields.has(edge.component.system()) {
                continue;
            }
            let current = (free[k] - e[k]) / self.cb[k];
            let values = fields.component_mut(edge.component);
            for (&(i, ..), c) in edge.points.iter().zip(&self.couplings[k]) {
                values[i] -= c * current;
            }
        }
        Ok(())
    }

    /// The energy the elements hold now, J/m.
    pub fn energy(&self, fields: &Fields) -> f64 {
        self.run
            .energy_weighted(&self.sheets(fields), |k| self.edges.scale(k))
    }

    /// The run's books, J/m.
    pub fn totals(&self, fields: &Fields) -> Totals {
        self.run
            .totals_weighted(&self.sheets(fields), |k| self.edges.scale(k))
    }

    /// A driven port's or source's voltage now and the current it drove
    /// into the structure over the last step, as V and A/m (or V/m and A
    /// along y), whose product is its power per unit length.
    pub fn delivered(&self, index: usize, fields: &Fields) -> (f64, f64) {
        let (e, current) = self.run.delivered(index, &self.sheets(fields));
        (e * self.edges.scale(index), current)
    }

    /// An element's E and current one step back, for the energy balance.
    pub fn loss(&self, index: usize) -> (f64, f64) {
        self.run.loss(index)
    }
}
