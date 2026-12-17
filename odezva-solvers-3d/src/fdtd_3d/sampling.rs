//! What the recording asks of the 3D FDTD: where its values are, and what
//! they are at a step.
//!
//! Probes take each component trilinearly from its own lattice at the
//! probe's point; monitors take every node of the extent inside their
//! region, components interpolated there alike. Outside the total-field
//! box the grid holds only the scattered field, so a sample there adds the
//! incident one.

use super::{
    fields::Fields,
    port::Ports,
    source::{Frame, Incident},
    space::{Component, Lattice, Space, position, span},
};
use crate::{
    jobs::results::{Array, Grid as ResultGrid},
    recording::{
        Exit, ExitKind, Fields as RecordedFields, Frame as Sample, Loss, Lossy, Mesh, Needs,
        Placement, ReferencePlane,
    },
};
use odezva_fdtd::grid::Line;

/// Taps with fewer points are sampled on one thread.
const PARALLEL_POINTS: usize = 4096;

/// One array value a sample takes, with its weight, and where its incident
/// field is when it lies outside the total-field box.
#[derive(Debug, Clone, Copy)]
struct Weight {
    index: usize,
    weight: f64,
    incident: Option<[f64; 3]>,
}

/// A sample point: per component, the values it interpolates.
#[derive(Debug, Clone, Default)]
struct Point {
    components: [Vec<Weight>; 6],
}

/// The grid as the recording sees it.
pub(super) struct GridMesh<'a> {
    space: &'a Space,
    frame: Frame,
    ports: &'a Ports,
    taps: Vec<Vec<Point>>,
}

impl<'a> GridMesh<'a> {
    pub fn new(space: &'a Space, frame: Frame, ports: &'a Ports) -> Self {
        Self {
            space,
            frame,
            ports,
            taps: Vec::new(),
        }
    }

    fn point(&self, at: [f64; 3]) -> Point {
        let space = self.space;
        let mut point = Point::default();
        for component in Component::ALL {
            let lattice = component.lattice();
            let brackets: [Vec<(usize, f64)>; 3] =
                std::array::from_fn(|axis| bracket(&space.lines[axis], lattice[axis], at[axis]));
            for &(pz, wz) in &brackets[2] {
                for &(py, wy) in &brackets[1] {
                    for &(px, wx) in &brackets[0] {
                        let weight = wx * wy * wz;
                        if weight == 0.0 {
                            continue;
                        }
                        let p = [px, py, pz];
                        let incident = (!self.frame.total(component, p)).then(|| {
                            std::array::from_fn(|axis| {
                                position(&space.lines[axis], lattice[axis], p[axis])
                            })
                        });
                        point.components[component.index()].push(Weight {
                            index: space.layout.at(p),
                            weight,
                            incident,
                        });
                    }
                }
            }
        }
        point
    }

    /// The fields' array values the ports' measurements read, each once.
    pub fn exit_reads(&self) -> Vec<u32> {
        let mut reads: Vec<u32> = self
            .ports
            .modes
            .iter()
            .flat_map(|mode| mode.reads())
            .map(|index| index as u32)
            .collect();
        reads.sort_unstable();
        reads.dedup();
        reads
    }

    pub fn tap_count(&self) -> usize {
        self.taps.len()
    }

    /// The fields' array values `tap`'s samples read, for what they
    /// `needs`, each once.
    pub fn tap_reads(&self, tap: usize, needs: Needs) -> Vec<u32> {
        let size = self.space.layout.size();
        let wanted = |component: Component| match needs {
            Needs::Electric => component.electric(),
            Needs::Magnetic => !component.electric(),
            Needs::Both => true,
        };
        let mut reads: Vec<u32> = self.taps[tap]
            .iter()
            .flat_map(|point| {
                Component::ALL
                    .into_iter()
                    .filter(|&component| wanted(component))
                    .flat_map(move |component| {
                        point.components[component.index()]
                            .iter()
                            .map(move |weight| (component.index() * size + weight.index) as u32)
                    })
            })
            .collect();
        reads.sort_unstable();
        reads.dedup();
        reads
    }
}

/// The p on each side of `value` along a lattice, with their weights,
/// clamped to the extent.
fn bracket(line: &Line, lattice: Lattice, value: f64) -> Vec<(usize, f64)> {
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
        let lines = &self.space.lines;
        let (points, grid) = match placement {
            Placement::Point(point) => {
                let at = [
                    point.x.unwrap_or(0.0),
                    point.y.unwrap_or(0.0),
                    point.z.unwrap_or(0.0),
                ];
                (
                    vec![self.point(at)],
                    ResultGrid::Rectilinear {
                        x: Some(Array::real("m", vec![at[0]])),
                        y: Some(Array::real("m", vec![at[1]])),
                        z: Some(Array::real("m", vec![at[2]])),
                    },
                )
            }
            Placement::Region(region) => {
                let range = |line: &Line, low: Option<f64>, high: Option<f64>| {
                    let nodes: Vec<usize> = (line.first..=line.last)
                        .filter(|&i| {
                            let at = line.nodes[i];
                            low.is_none_or(|low| at >= low - 1e-12)
                                && high.is_none_or(|high| at <= high + 1e-12)
                        })
                        .collect();
                    if nodes.is_empty() {
                        // A region thinner than a cell takes the nearest
                        // node: a plane between two.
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
                let xs = range(&lines[0], bound(|r| r.min.x), bound(|r| r.max.x));
                let ys = range(&lines[1], bound(|r| r.min.y), bound(|r| r.max.y));
                let zs = range(&lines[2], bound(|r| r.min.z), bound(|r| r.max.z));
                let mut points = Vec::with_capacity(xs.len() * ys.len() * zs.len());
                // Values index x first, then y, then z.
                for &i in &xs {
                    for &j in &ys {
                        for &k in &zs {
                            points.push(self.point([
                                lines[0].nodes[i],
                                lines[1].nodes[j],
                                lines[2].nodes[k],
                            ]));
                        }
                    }
                }
                let coordinates = |line: &Line, nodes: &[usize]| {
                    Array::real("m", nodes.iter().map(|&i| line.nodes[i]).collect())
                };
                (
                    points,
                    ResultGrid::Rectilinear {
                        x: Some(coordinates(&lines[0], &xs)),
                        y: Some(coordinates(&lines[1], &ys)),
                        z: Some(coordinates(&lines[2], &zs)),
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

/// The fields at a step, as the recording reads them.
pub(super) struct View<'a> {
    pub mesh: &'a GridMesh<'a>,
    pub fields: &'a Fields,
    pub incident: &'a [Incident],
}

impl View<'_> {
    /// `component` at a sample point, and its flux density (D or B).
    fn value(&self, point: &Point, component: Component) -> (f64, f64) {
        let values = self.fields.component(component);
        let space = self.mesh.space;
        point.components[component.index()]
            .iter()
            .fold((0.0, 0.0), |(field, flux), weight| {
                let incident = weight.incident.map_or(0.0, |at| {
                    self.incident
                        .iter()
                        .map(|wave| wave.at(component, at))
                        .sum::<f64>()
                });
                let value = weight.weight * (values[weight.index] + incident);
                let entry = space.entry(component, weight.index);
                (field + value, flux + entry.value * value)
            })
    }

    /// A conductivity at a sample point, from the lattice of `component`.
    fn conductivity(&self, point: &Point, component: Component) -> f64 {
        let space = self.mesh.space;
        point.components[component.index()]
            .iter()
            .map(|weight| weight.weight * space.entry(component, weight.index).sigma)
            .sum()
    }
}

/// One task's stretch of a frame.
struct Chunk<'a> {
    e: &'a mut [[f64; 3]],
    h: &'a mut [[f64; 3]],
    d: &'a mut [[f64; 3]],
    b: &'a mut [[f64; 3]],
    sigma: &'a mut [f64],
    sigma_m: &'a mut [f64],
}

impl RecordedFields<f64> for View<'_> {
    fn sample(&self, tap: usize, frame: &mut Sample<f64>) {
        let points = &self.mesh.taps[tap];
        let wants = frame.wants;
        let space = self.mesh.space;
        let tasks = if points.len() < PARALLEL_POINTS {
            1
        } else {
            space.pool.threads() * 4
        };
        let count = points.len();
        let bounds: Vec<usize> = (0..=tasks).map(|k| k * count / tasks).collect();
        let Sample {
            e,
            h,
            d,
            b,
            sigma,
            sigma_m,
            ..
        } = frame;
        let (mut e, mut h, mut d, mut b) = (&mut e[..], &mut h[..], &mut d[..], &mut b[..]);
        let (mut sigma, mut sigma_m) = (&mut sigma[..], &mut sigma_m[..]);
        let mut chunks = Vec::with_capacity(tasks);
        for k in 0..tasks {
            let length = bounds[k + 1] - bounds[k];
            macro_rules! cut {
                ($rows:ident) => {{
                    let (head, tail) = std::mem::take(&mut $rows).split_at_mut(length);
                    $rows = tail;
                    head
                }};
            }
            chunks.push(std::sync::Mutex::new(Some(Chunk {
                e: cut!(e),
                h: cut!(h),
                d: cut!(d),
                b: cut!(b),
                sigma: cut!(sigma),
                sigma_m: cut!(sigma_m),
            })));
        }
        let task = |k: usize| {
            use Component::*;
            let chunk = chunks[k]
                .lock()
                .expect("a chunk")
                .take()
                .expect("a chunk per task");
            for (j, point) in points[bounds[k]..bounds[k + 1]].iter().enumerate() {
                if wants.electric {
                    let e = [Ex, Ey, Ez].map(|c| self.value(point, c));
                    chunk.e[j] = e.map(|(field, _)| field);
                    chunk.d[j] = e.map(|(_, flux)| flux);
                }
                if wants.magnetic {
                    let h = [Hx, Hy, Hz].map(|c| self.value(point, c));
                    chunk.h[j] = h.map(|(field, _)| field);
                    chunk.b[j] = h.map(|(_, flux)| flux);
                }
                if wants.conductivity {
                    chunk.sigma[j] = self.conductivity(point, Ex);
                    chunk.sigma_m[j] = self.conductivity(point, Hx);
                }
            }
        };
        if tasks == 1 {
            task(0);
        } else {
            space.pool.run(tasks, &task);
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
