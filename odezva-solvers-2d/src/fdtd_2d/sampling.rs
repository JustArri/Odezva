//! What the recording asks of the 2D FDTD: where its values are, and what
//! they are at a step.
//!
//! Probes take each component bilinearly from its own lattice at the
//! probe's point; monitors take every node of the extent inside their
//! region, components interpolated there alike. Outside the total-field
//! box the grid holds only the scattered field, so a sample there adds the
//! incident one.

use super::{
    fields::Fields,
    general::General,
    port::{PortIncident, Ports},
    source::{Box2, Incident, Source, Tap},
    space::{Component, Lattice, Space, position, span},
};
use crate::{
    jobs::results::{Array, Grid as ResultGrid},
    recording::{
        Exit, ExitKind, Fields as RecordedFields, Frame, Loss, Lossy, Mesh, Placement,
        ReferencePlane,
    },
};

/// One array value a sample takes, with its weight; `incident` when it
/// lies outside the total-field box, where the incident field is added.
#[derive(Debug, Clone, Copy)]
struct Weight {
    index: usize,
    weight: f64,
    incident: Option<Tap>,
}

/// A sample point: per component, the values it interpolates.
#[derive(Debug, Clone, Default)]
struct Point {
    components: [Vec<Weight>; 6],
}

/// The grid as the recording sees it.
pub(super) struct GridMesh<'a> {
    space: &'a Space,
    frame: Box2,
    ports: &'a Ports,
    taps: Vec<Vec<Point>>,
}

impl<'a> GridMesh<'a> {
    pub fn new(space: &'a Space, frame: Box2, ports: &'a Ports) -> Self {
        Self {
            space,
            frame,
            ports,
            taps: Vec::new(),
        }
    }

    /// The point (x, z) as each component's bilinear stencil.
    fn point(&self, x: f64, z: f64) -> Point {
        let space = self.space;
        let mut point = Point::default();
        for component in Component::ALL {
            let (lx, lz) = component.lattice();
            let along_x = bracket(&space.x, lx, x);
            let along_z = bracket(&space.z, lz, z);
            for &(pz, wz) in &along_z {
                for &(px, wx) in &along_x {
                    let weight = wx * wz;
                    if weight == 0.0 {
                        continue;
                    }
                    let incident = (!self.frame.total(component, px, pz)).then(|| Tap {
                        component,
                        x: position(&space.x, lx, px),
                        z: position(&space.z, lz, pz),
                        px,
                        pz,
                    });
                    point.components[component.index()].push(Weight {
                        index: space.layout.at(px, pz),
                        weight,
                        incident,
                    });
                }
            }
        }
        point
    }
}

/// The p on each side of `value` along a lattice, with their weights,
/// clamped to the extent.
fn bracket(line: &super::grid::Line, lattice: Lattice, value: f64) -> Vec<(usize, f64)> {
    let value = line.clamp(value);
    let points: Vec<usize> = span(lattice, line.len())
        .filter(|&p| {
            let at = position(line, lattice, p);
            at >= line.nodes[line.first] - 1e-12 && at <= line.nodes[line.last] + 1e-12
        })
        .collect();
    let at = |p| position(line, lattice, p);
    let Some(&first) = points.first() else {
        return Vec::new();
    };
    if value <= at(first) {
        return vec![(first, 1.0)];
    }
    for pair in points.windows(2) {
        let (a, b) = (at(pair[0]), at(pair[1]));
        if value <= b {
            let w = (value - a) / (b - a);
            return vec![(pair[0], 1.0 - w), (pair[1], w)];
        }
    }
    vec![(*points.last().expect("not empty"), 1.0)]
}

impl Mesh for GridMesh<'_> {
    fn tap(&mut self, placement: &Placement) -> Result<ResultGrid<Array>, String> {
        let space = self.space;
        let (x, z) = (&space.x, &space.z);
        let (points, grid) = match placement {
            Placement::Point(point) => {
                let (px, pz) = (point.x.unwrap_or(0.0), point.z.unwrap_or(0.0));
                (
                    vec![self.point(px, pz)],
                    ResultGrid::Rectilinear {
                        x: Some(Array::real("m", vec![px])),
                        y: None,
                        z: Some(Array::real("m", vec![pz])),
                    },
                )
            }
            Placement::Region(region) => {
                let range = |line: &super::grid::Line, low: Option<f64>, high: Option<f64>| {
                    let nodes: Vec<usize> = (line.first..=line.last)
                        .filter(|&i| {
                            let at = line.nodes[i];
                            low.is_none_or(|low| at >= low - 1e-12)
                                && high.is_none_or(|high| at <= high + 1e-12)
                        })
                        .collect();
                    if nodes.is_empty() {
                        // A region thinner than a cell takes the nearest node.
                        let middle = match (low, high) {
                            (Some(low), Some(high)) => (low + high) / 2.0,
                            _ => line.nodes[line.first],
                        };
                        let nearest = (line.first..=line.last)
                            .min_by(|&a, &b| {
                                (line.nodes[a] - middle)
                                    .abs()
                                    .total_cmp(&(line.nodes[b] - middle).abs())
                            })
                            .expect("an extent has nodes");
                        vec![nearest]
                    } else {
                        nodes
                    }
                };
                let bound = |pick: fn(&crate::data::geometry::Region<f64>) -> Option<f64>| {
                    region.as_ref().and_then(pick)
                };
                let xs = range(x, bound(|r| r.min.x), bound(|r| r.max.x));
                let zs = range(z, bound(|r| r.min.z), bound(|r| r.max.z));
                let mut points = Vec::with_capacity(xs.len() * zs.len());
                // Values index x first, then z.
                for &i in &xs {
                    for &k in &zs {
                        points.push(self.point(x.nodes[i], z.nodes[k]));
                    }
                }
                (
                    points,
                    ResultGrid::Rectilinear {
                        x: Some(Array::real("m", xs.iter().map(|&i| x.nodes[i]).collect())),
                        y: None,
                        z: Some(Array::real("m", zs.iter().map(|&k| z.nodes[k]).collect())),
                    },
                )
            }
        };
        self.taps.push(points);
        Ok(grid)
    }

    fn exits(&self) -> Vec<Exit> {
        self.ports
            .modes
            .iter()
            .map(|mode| Exit {
                // Unit-power modes are their own reference.
                kind: ExitKind::Port {
                    terminal: mode.terminal,
                    reference_impedance: mode.eta,
                    reference: ReferencePlane::Phases(mode.phases.clone()),
                },
                eta: mode.eta,
                basis: mode.basis_frequencies(),
                scales: mode.scales.clone(),
                cutoff: mode.cutoff,
            })
            .collect()
    }

    fn lossy(&mut self) -> Vec<Lossy> {
        Vec::new()
    }
}

/// The fields of a run at a step, for the recording.
pub(super) struct View<'a> {
    pub mesh: &'a GridMesh<'a>,
    pub fields: &'a Fields,
    pub incident: &'a [Incident],
    /// The port modes being launched.
    pub launched: &'a [PortIncident],
    pub general: &'a General,
}

impl View<'_> {
    /// `component` at a sample point, its flux density (D or B; a general
    /// point's own) and the polarization of dispersion terms (P or μ₀M).
    fn value(&self, point: &Point, component: Component) -> (f64, f64, f64) {
        let values = self.fields.component(component);
        if values.is_empty() {
            return (0.0, 0.0, 0.0);
        }
        let seen = self.mesh.space.seen(component);
        point.components[component.index()].iter().fold(
            (0.0, 0.0, 0.0),
            |(field, flux, polarization), weight| {
                let incident = weight.incident.map_or(0.0, |tap| {
                    self.incident.iter().map(|wave| wave.at(tap)).sum::<f64>()
                        + self
                            .launched
                            .iter()
                            .map(|port| port.scattered(tap))
                            .sum::<f64>()
                });
                let value = weight.weight * (values[weight.index] + incident);
                match self.general.at(component, weight.index) {
                    Some(general) => (
                        field + value,
                        flux + weight.weight * general.flux(),
                        polarization + weight.weight * general.polarization(),
                    ),
                    None => (
                        field + value,
                        flux + seen.value[weight.index] * value,
                        polarization,
                    ),
                }
            },
        )
    }

    /// A conductivity at a sample point, from the lattice of `component`.
    fn conductivity(&self, point: &Point, component: Component) -> f64 {
        let seen = self.mesh.space.seen(component);
        point.components[component.index()]
            .iter()
            .map(|weight| {
                weight.weight
                    * self
                        .general
                        .at(component, weight.index)
                        .map_or(seen.sigma[weight.index], |point| point.conductivity())
            })
            .sum()
    }
}

impl RecordedFields<f64> for View<'_> {
    fn sample(&self, tap: usize, frame: &mut Frame<f64>) {
        use Component::*;
        for (k, point) in self.mesh.taps[tap].iter().enumerate() {
            let e = [Ex, Ey, Ez].map(|c| self.value(point, c));
            let h = [Hx, Hy, Hz].map(|c| self.value(point, c));
            frame.e[k] = e.map(|(field, _, _)| field);
            frame.d[k] = e.map(|(_, flux, _)| flux);
            frame.p[k] = e.map(|(_, _, polarization)| polarization);
            frame.h[k] = h.map(|(field, _, _)| field);
            frame.b[k] = h.map(|(_, flux, _)| flux);
            frame.m[k] = h.map(|(_, _, polarization)| polarization);
            frame.sigma[k] = self.conductivity(point, Ey);
            frame.sigma_m[k] = self.conductivity(point, Hy);
        }
    }

    fn waves(&self, outgoing: &mut [f64]) {
        for (wave, mode) in outgoing.iter_mut().zip(&self.mesh.ports.modes) {
            *wave = mode.outgoing(self.fields);
        }
    }

    fn basis_waves(&self, electric: &mut [f64], magnetic: &mut [f64]) {
        let mut at = 0;
        for mode in &self.mesh.ports.modes {
            let count = mode.basis.len();
            mode.basis_overlaps(
                self.fields,
                &mut electric[at..at + count],
                &mut magnetic[at..at + count],
            );
            at += count;
        }
    }

    fn losses(&self, _losses: &mut [Loss<f64>]) {}
}
