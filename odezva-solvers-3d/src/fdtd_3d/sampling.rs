//! What the recording asks of the 3D FDTD: where its values are, and what
//! they are at a step.
//!
//! Probes take each component trilinearly from its own lattice at the
//! probe's point; monitors take every node of the extent inside their
//! region, components interpolated there alike. Outside the total-field
//! box the grid holds only the scattered field, so a sample there adds the
//! incident one.
//!
//! The energy balance measures the flux through a closed surface one cell
//! inside every open face, as in 2D
//! ([design](../../../book/src/design/fdtd-2d-energy-balance.md)).

use super::{
    bloch::{BlochWave, Part},
    edges::{EdgeRun, Edges},
    fields::Fields,
    general::General,
    medium::Materials,
    port::Ports,
    source::{Frame, Incident},
    space::{Component, Lattice, Space, position, span},
    surfaces::{cell_at, conductor_facets},
    walls::WallState,
};
use crate::{
    data::{
        domain::Face,
        excitation::{ExcitationKind, Terminal},
        geometry::Region,
        material::MaterialId,
        model::Model,
    },
    jobs::results::{Array, ArrayData, Grid as ResultGrid},
    recording::{
        Exit, ExitKind, Fields as RecordedFields, FluxLine, FluxOwner, Frame as Sample, Huygens,
        HuygensTerm, Integral, Loss, Lossy, Mesh, Mirror, Needs, Placement, ReferencePlane, Wants,
        edge_grid,
    },
};
use odezva_fdtd::grid::{End, Line};
use std::cell::RefCell;

/// The flux surfaces lie this many cells inside each open face: outside the
/// plane waves' total-field box and the ports' launch planes, two cells in.
const FLUX_CELLS: usize = 1;

/// Where the ports measure, for the power their launch puts in.
const MEASURE_CELLS: usize = 3;

/// One flux term: tangential E at a node of the surface, and the tangential
/// H across it, the mean of the two cells beside the surface, with where
/// a plane wave's incident field is taken at each (`None` inside the
/// total-field box).
#[derive(Debug, Clone)]
struct FluxTerm {
    e: Component,
    e_index: usize,
    /// The open share of E's edge, which the flux takes it by.
    e_share: f64,
    e_at: Option<[f64; 3]>,
    h: Component,
    h_index: [usize; 2],
    h_at: [Option<[f64; 3]>; 2],
}

/// Where a sample has the incident field taken off: `Some` inside the
/// total-field box.
type TakenOff = Option<[f64; 3]>;

/// A far-field surface's samples: tangential E on its nodes, and H the
/// mean of the cells on either side.
#[derive(Debug, Clone, Default)]
struct Surface {
    electric: Vec<(Component, usize, TakenOff)>,
    magnetic: Vec<(Component, [usize; 2], [TakenOff; 2])>,
}

/// A point whose loss the balance takes: a lossy material's, or a lossy
/// metal's wall by its place among the surfaces.
#[derive(Debug, Clone, Copy)]
enum LossPoint {
    Material(Component, usize),
    Wall(usize),
    /// An element's sheet.
    Element(usize),
    /// A lossy straight wire's segment.
    Wire(usize),
}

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

/// A sample point: per component, the values it interpolates, and what
/// mixes the interpolated E and H after.
#[derive(Debug, Clone, Default)]
struct Point {
    components: [Vec<Weight>; 6],
    mix: Option<Box<[[[f64; 3]; 3]; 2]>>,
}

/// The grid as the recording sees it.
pub(super) struct GridMesh<'a> {
    space: &'a Space,
    frame: Frame,
    ports: &'a Ports,
    edges: &'a Edges,
    /// Each discrete port's terminal, sheet and resistance, Ω.
    discrete: Vec<(Terminal, usize, f64)>,
    taps: Vec<Vec<Point>>,
    /// Each material's id, by its index.
    ids: Vec<MaterialId>,
    /// The lossy scalars the balance asked for.
    lossy: Vec<LossPoint>,
    fluxes: Vec<FluxTerm>,
    surfaces: Vec<Surface>,
    /// The background's relative ε and μ, if constant and linear.
    background: Option<(f64, f64)>,
    /// The materials' geometry, which sample points take their side from.
    materials: Option<&'a Materials>,

    /// Each tap's images through a half run's planes, by tap and the
    /// planes' parities, made at the first sample.
    images: std::sync::Mutex<Vec<(usize, Vec<(usize, f64)>, std::sync::Arc<Images>)>>,

    /// The flux terms' and lossy points' reads folded through a half
    /// run's planes, by the planes' parities: per flux term its E's and
    /// two H's, per lossy point its value's (none if not a material's).
    folded: std::sync::Mutex<Vec<(Vec<(usize, f64)>, std::sync::Arc<Folded>)>>,
}

/// [`GridMesh::folded`]'s reads: each an index and its sign.
struct Folded {
    fluxes: Vec<[(usize, f64); 3]>,
    lossy: Vec<(usize, f64)>,
    /// Per port mode, the reads of its overlaps: E's, then H's.
    modes: Vec<[Vec<(usize, f64)>; 2]>,
}

/// A tap's points that are another's image through a half run's planes:
/// each with the point it copies and the sign of each component, E's
/// then H's. The others are interpolated.
struct Images {
    copies: Vec<(usize, usize, [f64; 6])>,
    own: Vec<bool>,
}

impl Images {
    /// The points of `points` whose folded weights are another's, sign
    /// for sign per component, reading the same materials, in a run
    /// without incident waves; points with a mix are always interpolated.
    fn new(space: &Space, mirror: &super::symmetry::Mirror, points: &[Point]) -> Self {
        type Folded = Vec<(usize, f64, u32)>;
        let size = space.layout.size();
        let fold = |point: &Point| -> Option<[Folded; 6]> {
            if point.mix.is_some() {
                return None;
            }
            let mut out: [Folded; 6] = Default::default();
            for component in Component::ALL {
                let c = component.index();
                for weight in &point.components[c] {
                    let (source, sign) = mirror.fold(component, weight.index);
                    let place = space.places[c * size + weight.index];
                    out[c].push((source, sign * weight.weight, place));
                }
                out[c].sort_by_key(|(source, ..)| *source);
            }
            Some(out)
        };
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-12 * a.abs().max(b.abs());
        let mut seen: std::collections::HashMap<Vec<usize>, Vec<(usize, [Folded; 6])>> =
            std::collections::HashMap::new();
        let mut copies = Vec::new();
        let mut own = vec![true; points.len()];
        for (j, point) in points.iter().enumerate() {
            let Some(folded) = fold(point) else { continue };
            let key: Vec<usize> = folded
                .iter()
                .flat_map(|list| list.iter().map(|(source, ..)| *source).chain([usize::MAX]))
                .collect();
            let candidates = seen.entry(key).or_default();
            let found = candidates.iter().find_map(|(i, other)| {
                let mut signs = [1.0; 6];
                for c in 0..6 {
                    let (mine, theirs) = (&folded[c], &other[c]);
                    let sign = match (mine.first(), theirs.first()) {
                        (Some(a), Some(b)) if b.1 != 0.0 => (a.1 / b.1).signum(),
                        _ => 1.0,
                    };
                    let alike = mine.len() == theirs.len()
                        && mine
                            .iter()
                            .zip(theirs)
                            .all(|(a, b)| a.0 == b.0 && a.2 == b.2 && close(a.1, sign * b.1));
                    if !alike {
                        return None;
                    }
                    signs[c] = sign;
                }
                Some((*i, signs))
            });
            match found {
                Some((i, signs)) => {
                    own[j] = false;
                    copies.push((j, i, signs));
                }
                None => candidates.push((j, folded)),
            }
        }
        Self { copies, own }
    }
}

impl<'a> GridMesh<'a> {
    pub fn new(
        space: &'a Space,
        frame: Frame,
        (ports, edges, model): (&'a Ports, &'a Edges, &Model),
        ids: Vec<MaterialId>,
    ) -> Self {
        let discrete = model
            .excitations
            .iter()
            .filter(|excitation| matches!(excitation.kind, ExcitationKind::DiscretePort { .. }))
            .filter_map(|excitation| {
                let (sheet, resistance) = edges.elements.port(excitation.source())?;
                Some((excitation.terminal(0), sheet, resistance))
            })
            .collect();
        Self {
            space,
            frame,
            ports,
            edges,
            discrete,
            taps: Vec::new(),
            ids,
            lossy: Vec::new(),
            fluxes: Vec::new(),
            surfaces: Vec::new(),
            background: None,
            materials: None,
            images: std::sync::Mutex::new(Vec::new()),
            folded: std::sync::Mutex::new(Vec::new()),
        }
    }

    /// The same mesh with the materials, so that samples interpolate only
    /// within their own: see [`GridMesh::point`].
    pub fn with_materials(mut self, materials: &'a Materials) -> Self {
        self.materials = Some(materials);
        self
    }

    /// The materials of samples at `points`, by id, as [`Self::side_at`]
    /// gives them; `None` without the materials.
    fn materials_at(
        &self,
        shape: Vec<usize>,
        points: impl Iterator<Item = [f64; 3]>,
    ) -> Option<Array> {
        self.materials?;
        let ids = points
            .map(|at| {
                self.side_at(at)
                    .and_then(|side| self.ids.get(side))
                    .map_or(f64::NAN, |id| id.0 as f64)
            })
            .collect();
        Some(Array::new(shape, "", ArrayData::Real(ids)))
    }

    /// The material a sample at `at` belongs to: the one there, except
    /// that a point on a perfect conductor's surface takes the side outside
    /// it, where its field is.
    fn side_at(&self, at: [f64; 3]) -> Option<usize> {
        let materials = self.materials?;
        let conductor = |material: usize| materials.values[material].iter().all(|v| v.pec);
        let own = materials.at(at);
        if !conductor(own) {
            return Some(own);
        }
        for axis in 0..3 {
            let line = &self.space.lines[axis];
            let nudge = 1e-6 * (line.nodes[line.last] - line.nodes[line.first]);
            for sign in [-1.0, 1.0] {
                let mut near = at;
                near[axis] += sign * nudge;
                let material = materials.at(near);
                if !conductor(material) {
                    return Some(material);
                }
            }
        }
        Some(own)
    }

    /// The same mesh with the background's relative ε and μ, which far
    /// fields are transformed in.
    pub fn with_background(mut self, background: Option<(f64, f64)>) -> Self {
        self.background = background;
        self
    }

    /// Where `component` at `p` has the incident field taken off, if it
    /// lies inside the total-field box.
    fn total_at(&self, component: Component, p: [usize; 3]) -> Option<[f64; 3]> {
        let lattice = component.lattice();
        self.frame.total(component, p).then(|| {
            std::array::from_fn(|axis| position(&self.space.lines[axis], lattice[axis], p[axis]))
        })
    }

    /// Whether the balance needs a polarization the GPU keeps to itself.
    pub fn dispersive_losses(&self) -> bool {
        self.lossy.iter().any(|point| match *point {
            LossPoint::Material(component, index) => self.space.lossy[component.index()]
                .iter()
                .any(|site| site.index == index && site.dispersive),
            LossPoint::Wall(_) | LossPoint::Element(_) | LossPoint::Wire(_) => false,
        })
    }

    /// Where `component` at `p` takes the incident field, if it lies
    /// outside the total-field box.
    fn incident_at(&self, component: Component, p: [usize; 3]) -> Option<[f64; 3]> {
        let lattice = component.lattice();
        (!self.frame.total(component, p)).then(|| {
            std::array::from_fn(|axis| position(&self.space.lines[axis], lattice[axis], p[axis]))
        })
    }

    /// The flux surface of one open face `depth` cells inside it, split by
    /// the ports whose stretches it crosses, with its terms.
    fn face_surface(&self, face: Face, depth: usize) -> Vec<(FluxOwner, Vec<f64>, Vec<FluxTerm>)> {
        let space = self.space;
        let n = face.axis() as usize;
        let (a, b) = ((n + 1) % 3, (n + 2) % 3);
        let normal = &space.lines[n];
        let min = matches!(face, Face::XMin | Face::YMin | Face::ZMin);
        let row = if min {
            normal.first + depth
        } else {
            normal.last - depth
        };
        let outward = if min { -1.0 } else { 1.0 };
        // Per tangent: its nodes, inside the surfaces of open faces beside
        // it so that the surfaces meet at the edges, each node's share of
        // the surface, and its cells.
        let tangent = |axis: usize| {
            let line = &space.lines[axis];
            if line.periodic() {
                let hi = line.len() - 2;
                let nodes: Vec<(usize, f64)> = (0..=hi).map(|i| (i, line.dual[i])).collect();
                let cells: Vec<(usize, f64)> = (0..=hi).map(|c| (c, line.h[c])).collect();
                return (nodes, cells);
            }
            let lo = line.first + usize::from(space.open(axis, 0)) * FLUX_CELLS;
            let hi = line.last - usize::from(space.open(axis, 1)) * FLUX_CELLS;
            let nodes = (lo..=hi)
                .map(|i| {
                    let left = if i > lo { line.h[i - 1] } else { 0.0 };
                    let right = if i < hi { line.h[i] } else { 0.0 };
                    (i, (left + right) / 2.0)
                })
                .collect();
            let cells = (lo..hi).map(|c| (c, line.h[c])).collect();
            (nodes, cells)
        };
        let (nodes_a, cells_a) = tangent(a);
        let (nodes_b, cells_b) = tangent(b);
        let owner = |p: [usize; 3], lattice: [Lattice; 3]| {
            self.ports
                .planes
                .iter()
                .enumerate()
                .find(|(_, plane)| plane.face == face && plane.holds(p, lattice))
                .and_then(|(index, _)| {
                    self.ports
                        .modes
                        .iter()
                        .find(|mode| mode.plane == index)
                        .map(|mode| FluxOwner::Port(mode.terminal.source()))
                })
                .unwrap_or(FluxOwner::Face(face))
        };
        let mut surfaces: Vec<(FluxOwner, Vec<f64>, Vec<FluxTerm>)> = Vec::new();
        // S_n = E_a H_b − E_b H_a, (a, b, n) right-handed: E on the node
        // plane, H the mean of the cells on either side.
        let mut add = |e: Component, h: Component, [i, j]: [usize; 2], weight: f64| {
            let mut p = [0; 3];
            p[n] = row + 1;
            p[a] = i + 1;
            p[b] = j + 1;
            let below = {
                let mut below = p;
                below[n] -= 1;
                below
            };
            let term = FluxTerm {
                e,
                e_index: space.layout.at(p),
                e_share: space.walls.share(e, space.layout.at(p)),
                e_at: self.incident_at(e, p),
                h,
                h_index: [space.layout.at(below), space.layout.at(p)],
                h_at: [self.incident_at(h, below), self.incident_at(h, p)],
            };
            let owner = owner(p, e.lattice());
            match surfaces.iter_mut().find(|(known, _, _)| *known == owner) {
                Some((_, weights, terms)) => {
                    weights.push(weight);
                    terms.push(term);
                }
                None => surfaces.push((owner, vec![weight], vec![term])),
            }
        };
        let (ea, eb) = (Component::along(true, a), Component::along(true, b));
        let (ha, hb) = (Component::along(false, a), Component::along(false, b));
        for &(j, wb) in &nodes_b {
            for &(i, wa) in &cells_a {
                add(ea, hb, [i, j], outward * wa * wb);
            }
        }
        for &(j, wb) in &cells_b {
            for &(i, wa) in &nodes_a {
                add(eb, ha, [i, j], -outward * wa * wb);
            }
        }
        surfaces
    }

    /// The lossy metals' walls whose loss the balance takes, by their
    /// place among the walls with a surface.
    pub fn wall_losses(&self) -> Vec<usize> {
        self.lossy
            .iter()
            .filter_map(|point| match *point {
                LossPoint::Wall(k) => Some(k),
                _ => None,
            })
            .collect()
    }

    /// The lossy straight wires' segments whose loss the balance takes.
    pub fn wire_losses(&self) -> Vec<usize> {
        self.lossy
            .iter()
            .filter_map(|point| match *point {
                LossPoint::Wire(k) => Some(k),
                _ => None,
            })
            .collect()
    }

    /// The array values every step's recording reads besides taps: the
    /// ports' measuring planes, and for an energy balance the flux
    /// surfaces and the lossy points.
    pub fn step_reads(&self) -> Vec<u32> {
        let size = self.space.layout.size();
        let at = |component: Component, index: usize| (component.index() * size + index) as u32;
        let mut reads: Vec<u32> = self
            .ports
            .modes
            .iter()
            .flat_map(|mode| mode.reads())
            .map(|index| index as u32)
            .collect();
        for term in &self.fluxes {
            reads.push(at(term.e, term.e_index));
            reads.extend(term.h_index.map(|index| at(term.h, index)));
        }
        for point in &self.lossy {
            if let LossPoint::Material(component, index) = *point {
                reads.push(at(component, index));
            }
        }
        for surface in &self.surfaces {
            for &(component, index, _) in &surface.electric {
                reads.push(at(component, index));
            }
            for &(component, indices, _) in &surface.magnetic {
                reads.extend(indices.map(|index| at(component, index)));
            }
        }
        reads.sort_unstable();
        reads.dedup();
        reads
    }

    /// A sample of one component at `p` alone, as it lies on the grid.
    fn edge(&self, component: Component, p: [usize; 3]) -> Point {
        let lattice = component.lattice();
        let mut point = Point::default();
        point.components[component.index()].push(Weight {
            index: self.space.layout.at(p),
            weight: 1.0,
            incident: (!self.frame.total(component, p)).then(|| {
                std::array::from_fn(|axis| {
                    position(&self.space.lines[axis], lattice[axis], p[axis])
                })
            }),
        });
        point
    }

    /// A sample at `at`. Each component interpolates the grid's values
    /// around it of the sample's own material only, where it has some:
    /// across an interface the normal field jumps, and an E a conductor
    /// cuts holds the field of its open part. Inside a perfect conductor
    /// every field is 0.
    fn point(&self, at: [f64; 3]) -> Point {
        let space = self.space;
        let mut point = Point::default();
        let side = self.side_at(at);
        if let (Some(side), Some(materials)) = (side, self.materials)
            && materials.values[side].iter().all(|v| v.pec)
        {
            return point;
        }
        let size = space.layout.size();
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
            let Some(side) = side.and_then(|side| u16::try_from(side).ok()) else {
                continue;
            };
            let weights = &mut point.components[component.index()];
            let own =
                |weight: &Weight| space.sides[component.index() * size + weight.index] == side;
            let total: f64 = weights.iter().filter(|w| own(w)).map(|w| w.weight).sum();
            if total > 0.0 && weights.iter().any(|w| !own(w)) {
                weights.retain(own);
                for weight in weights.iter_mut() {
                    weight.weight /= total;
                }
            }
        }
        point
    }

    /// A surface tap: the conductors' facets inside `region`, each
    /// sampled at its point moved out along its normal by half the local
    /// step, d = ½ Σ |nᵢ| Δᵢ, so that a face along grid lines reads the H
    /// beside it where Yee puts it. Each component takes only its lattice
    /// points on the facet's outer side that the walls leave open,
    /// reweighted.
    ///
    /// On a curved face the field changes over d: H around a wire of radius
    /// a falls as a / (a + d). With no current or charge just outside a
    /// conductor, and H's normal part 0 on it, the tangential H and the
    /// normal D at the surface are, to first order, (I + d S) H and
    /// (1 + d tr S) D_n at d, S being the facet's shape operator; exact for
    /// a wire or a bore.
    fn surface(
        &self,
        region: Option<&Region<f64>>,
    ) -> Result<(Vec<Point>, ResultGrid<Array>), String> {
        let materials = self
            .materials
            .ok_or("a surface monitor needs the model's materials")?;
        let space = self.space;
        let lines = &space.lines;
        let facets = conductor_facets(materials, lines, region);
        let size = space.layout.size();
        let mut points = Vec::with_capacity(facets.len());
        let (mut vertices, mut cells, mut normals, mut areas, mut ids) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for (k, conductor) in facets.iter().enumerate() {
            let n = conductor.normal;
            let base = conductor.facet.at;
            let d: f64 = (0..3)
                .map(|axis| n[axis].abs() * cell_at(&lines[axis], base[axis]))
                .sum::<f64>()
                / 2.0;
            let at: [f64; 3] = std::array::from_fn(|i| base[i] + d * n[i]);
            let mut point = self.point(at);
            let s = conductor.shape;
            let trace = s[0][0] + s[1][1] + s[2][2];
            let identity = |i: usize, j: usize| f64::from(i == j);
            point.mix = Some(Box::new([
                std::array::from_fn(|i| {
                    std::array::from_fn(|j| identity(i, j) + d * trace * n[i] * n[j])
                }),
                std::array::from_fn(|i| std::array::from_fn(|j| identity(i, j) + d * s[i][j])),
            ]));
            for component in Component::ALL {
                let lattice = component.lattice();
                let weights = &mut point.components[component.index()];
                let keep = |weight: &Weight| {
                    let place = component.index() * size + weight.index;
                    if space.places[place] == 0 {
                        return false;
                    }
                    if !component.electric() && space.walls.open(component, weight.index) == 0.0 {
                        return false;
                    }
                    let [px, py, pz] = space.layout.point(weight.index);
                    let p = [px, py, pz];
                    let x: [f64; 3] =
                        std::array::from_fn(|axis| position(&lines[axis], lattice[axis], p[axis]));
                    (0..3).map(|i| (x[i] - base[i]) * n[i]).sum::<f64>() >= -1e-9 * d
                };
                let total: f64 = weights.iter().map(|w| w.weight).sum();
                let kept: f64 = weights.iter().filter(|w| keep(w)).map(|w| w.weight).sum();
                if kept > 0.0 && kept < total {
                    weights.retain(keep);
                    for weight in weights.iter_mut() {
                        weight.weight /= kept;
                    }
                }
            }
            points.push(point);
            for corner in conductor.facet.corners {
                vertices.extend(corner);
            }
            cells.extend([3 * k, 3 * k + 1, 3 * k + 2].map(|i| i as f64));
            normals.extend(n);
            areas.push(conductor.facet.area());
            ids.push(
                self.ids
                    .get(conductor.material)
                    .map_or(f64::NAN, |id| id.0 as f64),
            );
        }
        let count = facets.len();
        let grid = ResultGrid::Surface {
            vertices: Array::new(vec![3 * count, 3], "m", ArrayData::Real(vertices)),
            cells: Array::new(vec![count, 3], "", ArrayData::Real(cells)),
            normals: Array::new(vec![count, 3], "", ArrayData::Real(normals)),
            areas: Array::new(vec![count], "m^2", ArrayData::Real(areas)),
            materials: Array::new(vec![count], "", ArrayData::Real(ids)),
        };
        Ok((points, grid))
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
    fn edges(&mut self, integral: &Integral) -> Result<(ResultGrid<Array>, Vec<[f64; 3]>), String> {
        let lines = &self.space.lines;
        let mut points = Vec::new();
        let mut midpoints = Vec::new();
        let mut lengths = Vec::new();
        let coordinates = |point: &crate::data::geometry::Point<f64>| {
            [point.x, point.y, point.z].map(|value| value.unwrap_or(0.0))
        };
        match integral {
            Integral::Path { position, end } => {
                let (from, to) = (coordinates(position), coordinates(end));
                let target: [usize; 3] = std::array::from_fn(|a| lines[a].nearest_node(to[a]));
                let mut node: [usize; 3] = std::array::from_fn(|a| lines[a].nearest_node(from[a]));
                if node == target {
                    return Err("its two ends take the same node".into());
                }
                // Along x, then y, then z.
                for axis in 0..3 {
                    let line = &lines[axis];
                    let sign = if target[axis] > node[axis] { 1.0 } else { -1.0 };
                    for c in node[axis].min(target[axis])..node[axis].max(target[axis]) {
                        let mut p = node.map(|i| i + 1);
                        p[axis] = c + 1;
                        points.push(self.edge(Component::along(true, axis), p));
                        let mut midpoint: [f64; 3] =
                            std::array::from_fn(|a| lines[a].nodes[node[a]]);
                        midpoint[axis] = line.center(c);
                        midpoints.push(midpoint);
                        let mut length = [0.0; 3];
                        length[axis] = sign * line.h[c];
                        lengths.push(length);
                    }
                    node[axis] = target[axis];
                }
            }
            Integral::Loop(region) => {
                let (min, max) = (coordinates(&region.min), coordinates(&region.max));
                // Flat along the axis it is thinnest along.
                let flat = (0..3)
                    .min_by(|&a, &b| (max[a] - min[a]).total_cmp(&(max[b] - min[b])))
                    .expect("three axes");
                let (b, c) = ((flat + 1) % 3, (flat + 2) % 3);
                let plane = lines[flat].nearest_cell((min[flat] + max[flat]) / 2.0);
                let (b0, b1) = (lines[b].nearest_cell(min[b]), lines[b].nearest_cell(max[b]));
                let (c0, c1) = (lines[c].nearest_cell(min[c]), lines[c].nearest_cell(max[c]));
                if b1 <= b0 || c1 <= c0 {
                    return Err(
                        "the loop is narrower than a cell: its sides take the same cell centers"
                            .into(),
                    );
                }
                let gap = |line: &Line, node: usize| line.center(node) - line.center(node - 1);
                // Counterclockwise seen from the flat axis' positive side:
                // along b at c's low side, along c at b's high side, then back.
                let mut side = |along: usize,
                                across: usize,
                                (first, last): (usize, usize),
                                at: usize,
                                sign: f64| {
                    for node in first + 1..=last {
                        let mut cell = [0; 3];
                        cell[flat] = plane;
                        cell[across] = at;
                        cell[along] = node;
                        let p = cell.map(|i| i + 1);
                        points.push(self.edge(Component::along(false, along), p));
                        let mut midpoint: [f64; 3] =
                            std::array::from_fn(|a| lines[a].center(cell[a]));
                        midpoint[along] = lines[along].nodes[node];
                        midpoints.push(midpoint);
                        let mut length = [0.0; 3];
                        length[along] = sign * gap(&lines[along], node);
                        lengths.push(length);
                    }
                };
                side(b, c, (b0, b1), c0, 1.0);
                side(c, b, (c0, c1), b1, 1.0);
                side(b, c, (b0, b1), c1, -1.0);
                side(c, b, (c0, c1), b0, -1.0);
            }
        }
        self.taps.push(points);
        Ok((edge_grid(&midpoints), lengths))
    }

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
                        materials: self.materials_at(vec![1, 1, 1], [at].into_iter()),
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
                // Values index x first, then y, then z.
                let mut nodes = Vec::with_capacity(xs.len() * ys.len() * zs.len());
                for &i in &xs {
                    for &j in &ys {
                        for &k in &zs {
                            nodes.push([lines[0].nodes[i], lines[1].nodes[j], lines[2].nodes[k]]);
                        }
                    }
                }
                let points: Vec<Point> = nodes.iter().map(|&at| self.point(at)).collect();
                let materials =
                    self.materials_at(vec![xs.len(), ys.len(), zs.len()], nodes.into_iter());
                let coordinates = |line: &Line, nodes: &[usize]| {
                    Array::real("m", nodes.iter().map(|&i| line.nodes[i]).collect())
                };
                (
                    points,
                    ResultGrid::Rectilinear {
                        x: Some(coordinates(&lines[0], &xs)),
                        y: Some(coordinates(&lines[1], &ys)),
                        z: Some(coordinates(&lines[2], &zs)),
                        materials,
                    },
                )
            }
            Placement::Surface(region) => self.surface(region.as_ref())?,
        };
        self.taps.push(points);
        Ok(grid)
    }

    fn exits(&self) -> Vec<Exit> {
        self.ports
            .modes
            .iter()
            .map(|mode| Exit {
                // Unit-power modes are their own reference, unless a path
                // or loop gives them a line impedance.
                kind: ExitKind::Port {
                    terminal: mode.terminal,
                    reference_impedance: mode.reference_impedance(),
                    reference: ReferencePlane::Phases(mode.phases.clone()),
                },
                eta: mode.eta,
                basis: mode.basis_frequencies(),
                scales: mode.scales.clone(),
                cutoff: mode.cutoff,
                phased: mode.tilted.then_some(mode.launch.frequency),
                line: mode.line_impedance.clone(),
            })
            .chain(self.discrete.iter().map(|&(terminal, _, resistance)| Exit {
                // Its waves are referred to its own resistance.
                kind: ExitKind::Port {
                    terminal,
                    reference_impedance: resistance,
                    reference: ReferencePlane::Delay(0.0),
                },
                eta: resistance,
                basis: Vec::new(),
                scales: Vec::new(),
                cutoff: 0.0,
                phased: None,
                line: None,
            }))
            .collect()
    }

    fn lossy(&mut self) -> Vec<Lossy> {
        let space = self.space;
        let mut lossy = Vec::new();
        self.lossy.clear();
        // Each point's share of the extent: the PML is not a material.
        let weights: [[Vec<f64>; 2]; 3] = std::array::from_fn(|axis| {
            [Lattice::Node, Lattice::Cell]
                .map(|lattice| extent_weights(&space.lines[axis], lattice))
        });
        for component in Component::ALL {
            let lattice = component.lattice();
            for site in &space.lossy[component.index()] {
                let volume: f64 = (0..3)
                    .map(|axis| weights[axis][lattice[axis].index()][site.p[axis]])
                    .product();
                if volume == 0.0 {
                    continue;
                }
                self.lossy.push(LossPoint::Material(component, site.index));
                lossy.push(Lossy {
                    magnetic: !component.electric(),
                    volume,
                    shares: site
                        .shares
                        .iter()
                        .map(|&(material, share)| (self.ids[material], share))
                        .collect(),
                    conduction: site.conduction,
                    dispersive: site.dispersive,
                    element: None,
                    booked: false,
                });
            }
        }
        // Lossy metals' walls: the wall's E against the H beside it, over
        // the wall's area, its length across the face times the face's
        // depth along H.
        for (k, wall) in space.walls.surfaces().enumerate() {
            let surface = wall.surface.as_ref().expect("a surface");
            let axis = wall.component.axis();
            let strides = space.layout.strides();
            let p = wall.index / strides[axis] % space.layout.s[axis];
            let area = surface.length * weights[axis][Lattice::Node.index()][p];
            if area == 0.0 {
                continue;
            }
            self.lossy.push(LossPoint::Wall(k));
            lossy.push(Lossy {
                magnetic: true,
                volume: area,
                shares: vec![(self.ids[surface.material], 1.0)],
                conduction: true,
                dispersive: false,
                element: None,
                booked: false,
            });
        }
        // A lossy straight wire: its current against its impedance's
        // voltage per length, along the segment.
        for (k, segment) in space.oblique.segments.iter().enumerate() {
            if segment.terms.is_empty() {
                continue;
            }
            self.lossy.push(LossPoint::Wire(k));
            lossy.push(Lossy {
                magnetic: false,
                volume: segment.length,
                shares: vec![(self.ids[segment.material], 1.0)],
                conduction: true,
                dispersive: false,
                element: None,
                booked: false,
            });
        }
        // An element: its sheet's E and current, times s².
        for (k, element) in self.edges.elements.list.iter().enumerate() {
            let odezva_fdtd::elements::Owner::Element(id) = element.owner else {
                continue;
            };
            self.lossy.push(LossPoint::Element(k));
            lossy.push(Lossy {
                magnetic: false,
                volume: self.edges.weight(k),
                shares: Vec::new(),
                conduction: true,
                dispersive: false,
                element: Some(id),
                booked: true,
            });
        }
        lossy
    }

    fn fluxes(&mut self) -> Vec<FluxLine> {
        let space = self.space;
        let mut lines = Vec::new();
        self.fluxes.clear();
        for face in [
            Face::XMin,
            Face::XMax,
            Face::YMin,
            Face::YMax,
            Face::ZMin,
            Face::ZMax,
        ] {
            let end = usize::from(matches!(face, Face::XMax | Face::YMax | Face::ZMax));
            if !space.open(face.axis() as usize, end) {
                continue;
            }
            for (owner, weights, terms) in self.face_surface(face, FLUX_CELLS) {
                self.fluxes.extend(terms);
                lines.push(FluxLine { owner, weights });
            }
            // Across each port past its launch, inward.
            for (owner, weights, terms) in self.face_surface(face, MEASURE_CELLS) {
                let FluxOwner::Port(id) = owner else {
                    continue;
                };
                self.fluxes.extend(terms);
                lines.push(FluxLine {
                    owner: FluxOwner::Launch(id),
                    weights: weights.into_iter().map(|weight| -weight).collect(),
                });
            }
        }
        lines
    }

    fn huygens(&mut self, region: Option<&Region<f64>>) -> Result<Huygens, String> {
        let space = self.space;
        let medium = self.background.ok_or(
            "far fields are transformed in the background, which must be constant, linear, \
             not dispersive and the same along every axis",
        )?;
        let names = ["x", "y", "z"];
        // Per axis, the box's first and last node, and per side whether it
        // is a face of the box or a wall it leans on.
        let mut bounds = [[0usize; 2]; 3];
        let mut mirrors = Vec::new();
        for axis in 0..3 {
            let line = &space.lines[axis];
            if line.periodic() {
                return Err(format!(
                    "the domain is periodic along {}: a far field needs open faces or walls",
                    names[axis]
                ));
            }
            let inner = |end: usize| usize::from(space.open(axis, end)) * FLUX_CELLS;
            let (lo, hi) = (line.first + inner(0), line.last - inner(1));
            let wanted = region.map(|region| {
                let pick = |point: &crate::data::geometry::Point<f64>| {
                    [point.x, point.y, point.z][axis].unwrap_or(0.0)
                };
                [pick(&region.min), pick(&region.max)]
            });
            let nearest = |at: f64| {
                (lo..=hi)
                    .min_by(|&a, &b| {
                        (line.nodes[a] - at)
                            .abs()
                            .total_cmp(&(line.nodes[b] - at).abs())
                    })
                    .unwrap_or(lo)
            };
            let [first, last] = match wanted {
                Some([min, max]) => [nearest(min.min(max)), nearest(min.max(max))],
                None => [lo, hi],
            };
            if last <= first {
                return Err(format!(
                    "the far field's box has no cells along {}",
                    names[axis]
                ));
            }
            bounds[axis] = [first, last];
            for (end, node) in [(0, first), (1, last)] {
                let wall = match line.ends[end] {
                    _ if space.boxed => None,
                    End::Electric => Some(true),
                    End::Magnetic => Some(false),
                    End::Open | End::Periodic => None,
                };
                let on_wall = node == if end == 0 { line.first } else { line.last };
                if let (Some(electric), true) = (wall, on_wall) {
                    mirrors.push(Mirror {
                        axis,
                        at: line.nodes[node],
                        electric,
                        min: end == 0,
                    });
                }
            }
        }
        if let Some(axis) =
            (0..3).find(|&axis| mirrors.iter().filter(|m| m.axis == axis).count() > 1)
        {
            return Err(format!(
                "the far field's box lies between two walls along {}, whose images never end; \
                 make one of them open",
                names[axis]
            ));
        }
        let mut surface = Surface::default();
        let mut huygens = Huygens {
            mirrors,
            medium,
            ..Huygens::default()
        };
        for n in 0..3 {
            let (a, b) = ((n + 1) % 3, (n + 2) % 3);
            for end in 0..2 {
                if huygens
                    .mirrors
                    .iter()
                    .any(|m| m.axis == n && m.min == (end == 0))
                {
                    continue;
                }
                let row = bounds[n][end];
                let sign = if end == 0 { -1.0 } else { 1.0 };
                let face = [
                    [Face::XMin, Face::XMax],
                    [Face::YMin, Face::YMax],
                    [Face::ZMin, Face::ZMax],
                ][n][end];
                // A port's stretch of the face carries guided waves, not
                // radiation.
                let in_port = |p: [usize; 3], lattice: [Lattice; 3]| {
                    self.ports
                        .planes
                        .iter()
                        .any(|plane| plane.face == face && plane.holds(p, lattice))
                };
                let nodes = |axis: usize| {
                    let line = &space.lines[axis];
                    let [lo, hi] = bounds[axis];
                    (lo..=hi)
                        .map(|i| {
                            let left = if i > lo { line.h[i - 1] } else { 0.0 };
                            let right = if i < hi { line.h[i] } else { 0.0 };
                            (i, (left + right) / 2.0)
                        })
                        .collect::<Vec<_>>()
                };
                let cells = |axis: usize| {
                    let [lo, hi] = bounds[axis];
                    (lo..hi)
                        .map(|c| (c, space.lines[axis].h[c]))
                        .collect::<Vec<_>>()
                };
                // E_t at (i, j) and H across the face beside it: J = n̂ × H,
                // M = −n̂ × E, with n̂ × ê_a = ê_b and n̂ × ê_b = −ê_a.
                let mut add = |t: usize, [i, j]: [usize; 2], area: f64| {
                    let (along, other) = if t == a { (a, b) } else { (b, a) };
                    let mut p = [0; 3];
                    p[n] = row + 1;
                    p[a] = i + 1;
                    p[b] = j + 1;
                    let e = Component::along(true, along);
                    let h = Component::along(false, other);
                    if in_port(p, e.lattice()) {
                        return;
                    }
                    let at: [f64; 3] = std::array::from_fn(|axis| {
                        position(&space.lines[axis], e.lattice()[axis], p[axis])
                    });
                    let mut below = p;
                    below[n] -= 1;
                    // n̂ × ê_along, as a signed unit along `other`.
                    let turn = if along == a { 1.0 } else { -1.0 };
                    let mut m = [0.0; 3];
                    m[other] = -sign * turn * area;
                    let mut j_current = [0.0; 3];
                    // n̂ × ê_other = −turn ê_along.
                    j_current[along] = -sign * turn * area;
                    huygens.electric.push(HuygensTerm { at, current: m });
                    huygens.magnetic.push(HuygensTerm {
                        at,
                        current: j_current,
                    });
                    let index = space.layout.at(p);
                    surface.electric.push((e, index, self.total_at(e, p)));
                    surface.magnetic.push((
                        h,
                        [space.layout.at(below), index],
                        [self.total_at(h, below), self.total_at(h, p)],
                    ));
                };
                for &(j, wb) in &nodes(b) {
                    for &(i, wa) in &cells(a) {
                        add(a, [i, j], wa * wb);
                    }
                }
                for &(j, wb) in &cells(b) {
                    for &(i, wa) in &nodes(a) {
                        add(b, [i, j], wa * wb);
                    }
                }
            }
        }
        self.surfaces.push(surface);
        Ok(huygens)
    }
}

/// Each point's share of the extent along an axis, m: its dual length
/// inside the extent, a wrapped node counted once.
fn extent_weights(line: &Line, lattice: Lattice) -> Vec<f64> {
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
            weights[line.first + 1..line.last + 1].copy_from_slice(&line.h[line.first..line.last]);
        }
    }
    weights
}

/// The fields at a step, as the recording reads them.
pub(super) struct View<'a> {
    pub mesh: &'a GridMesh<'a>,
    pub fields: &'a Fields,
    pub incident: &'a [Incident],
    /// A Bloch-periodic run's plane waves, and the part of the complex
    /// field `fields` holds.
    pub bloch: &'a [BlochWave],
    pub part: Part,
    pub general: &'a General,
    pub walls: &'a WallState,
    pub edges: Option<&'a EdgeRun<'a>>,
    /// Per drive, the sheet it drives, if one, and its source now in the
    /// sheet's units.
    pub sheets: &'a [Option<(usize, f64)>],
    /// A run stepped as mirror parts: every part and what it counts for.
    /// The recording reads their weighted sum; `fields` and the rest
    /// above are then the first part's, unread.
    pub mix: Option<&'a [(f64, PartRef<'a>)]>,
}

/// One mirror part's state, as a [`View`] mixes it in.
#[derive(Clone, Copy)]
pub(super) struct PartRef<'a> {
    pub fields: &'a Fields,
    pub general: &'a General,
    pub walls: &'a WallState,
    pub edges: Option<&'a EdgeRun<'a>>,
}

impl View<'_> {
    /// The parts with their weights: this view's own state alone, or
    /// the mix.
    fn parts(&self) -> Vec<(f64, PartRef<'_>)> {
        match self.mix {
            Some(mix) => mix.to_vec(),
            None => vec![(
                1.0,
                PartRef {
                    fields: self.fields,
                    general: self.general,
                    walls: self.walls,
                    edges: self.edges,
                },
            )],
        }
    }

    /// The fields' array value at `index`, the parts' together.
    fn get(&self, index: usize) -> f64 {
        match self.mix {
            None => self.fields.get(index),
            Some(mix) => mix
                .iter()
                .map(|(weight, part)| weight * part.fields.get(index))
                .sum(),
        }
    }

    /// `component` at array index `index`, the parts' together.
    #[inline]
    fn at(&self, component: Component, index: usize) -> f64 {
        match self.mix {
            None => self.fields.at(component, index),
            Some(mix) => mix
                .iter()
                .map(|(weight, part)| weight * part.fields.at(component, index))
                .sum(),
        }
    }

    /// The values port mode `k`'s overlaps read, the parts' together.
    fn mode_values(&self, k: usize) -> (Vec<f64>, Vec<f64>) {
        if let Some(folded) = self.folded() {
            let [e, h] = &folded.modes[k];
            let read = |list: &[(usize, f64)]| {
                list.iter()
                    .map(|&(at, sign)| sign * self.fields.value(at))
                    .collect()
            };
            return (read(e), read(h));
        }
        let (e, h) = self.mesh.ports.modes[k].measured();
        let read = |list: &[usize]| list.iter().map(|&at| self.get(at)).collect();
        (read(e), read(h))
    }

    /// The port modes' outgoing waves, the first of `outgoing`.
    fn mode_waves(&self, outgoing: &mut [f64]) {
        for (k, (wave, mode)) in outgoing.iter_mut().zip(&self.mesh.ports.modes).enumerate() {
            *wave = mode.outgoing(&self.mode_values(k));
        }
    }

    /// The discrete ports' waves, past the modes' in `outgoing`.
    fn sheet_waves(&self, outgoing: &mut [f64]) {
        // A discrete port's V − V_s/2 over √R, V_s while it drives.
        let Some(sheets) = self.sheet_values() else {
            return;
        };
        let rest = &mut outgoing[self.mesh.ports.modes.len()..];
        for (wave, &(_, sheet, resistance)) in rest.iter_mut().zip(&self.mesh.discrete) {
            let own: f64 = self
                .sheets
                .iter()
                .flatten()
                .filter(|(driven, _)| *driven == sheet)
                .map(|(_, source)| source / 2.0)
                .sum();
            let scale = self.mesh.edges.scale(sheet);
            *wave = scale * (sheets[sheet] - own) / resistance.sqrt();
        }
    }

    /// The flux terms' and lossy points' reads folded through this
    /// view's planes, when it reads one half run alone.
    fn folded(&self) -> Option<std::sync::Arc<Folded>> {
        let mirror = self.fields.mirror().filter(|_| self.mix.is_none())?;
        let key: Vec<(usize, f64)> = mirror
            .planes
            .iter()
            .map(|(plane, parity)| (plane.axis, *parity))
            .collect();
        let mut cache = self.mesh.folded.lock().expect("the folded reads");
        if let Some((_, folded)) = cache.iter().find(|(k, _)| *k == key) {
            return Some(folded.clone());
        }
        let folded = std::sync::Arc::new(Folded {
            fluxes: self
                .mesh
                .fluxes
                .iter()
                .map(|term| {
                    [
                        mirror.fold(term.e, term.e_index),
                        mirror.fold(term.h, term.h_index[0]),
                        mirror.fold(term.h, term.h_index[1]),
                    ]
                })
                .collect(),
            lossy: self
                .mesh
                .lossy
                .iter()
                .map(|point| match *point {
                    LossPoint::Material(component, index) => mirror.fold(component, index),
                    _ => (0, 0.0),
                })
                .collect(),
            modes: self
                .mesh
                .ports
                .modes
                .iter()
                .map(|mode| {
                    let (e, h) = mode.measured();
                    let fold = |list: &[usize]| list.iter().map(|&i| self.fields.fold(i)).collect();
                    [fold(e), fold(h)]
                })
                .collect(),
        });
        cache.push((key, folded.clone()));
        Some(folded)
    }

    /// Each sheet's E, the parts' together.
    fn sheet_values(&self) -> Option<Vec<f64>> {
        let mut sum: Option<Vec<f64>> = None;
        for (weight, part) in self.parts() {
            let sheets = part.edges?.sheets(part.fields);
            match &mut sum {
                None => sum = Some(sheets.iter().map(|value| weight * value).collect()),
                Some(sum) => {
                    for (sum, value) in sum.iter_mut().zip(sheets) {
                        *sum += weight * value;
                    }
                }
            }
        }
        sum
    }

    /// The plane waves' incident `component` at `at`.
    fn incident(&self, component: Component, at: [f64; 3]) -> f64 {
        self.incident
            .iter()
            .map(|wave| wave.at(component, at))
            .chain(
                self.bloch
                    .iter()
                    .map(|wave| wave.at(component, at, self.part)),
            )
            .sum()
    }

    /// `component` at a sample point, and its flux density (D or B).
    fn value(&self, point: &Point, component: Component) -> (f64, f64) {
        let space = self.mesh.space;
        point.components[component.index()]
            .iter()
            .fold((0.0, 0.0), |(field, flux), weight| {
                let incident = weight
                    .incident
                    .map_or(0.0, |at| self.incident(component, at));
                let value = weight.weight * (self.at(component, weight.index) + incident);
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
        let waves = !self.incident.is_empty() || !self.bloch.is_empty();
        // A view of several parts reads each through its own planes.
        let alone = self.mix.is_none();
        let images = self
            .fields
            .mirror()
            .filter(|_| alone && !waves)
            .map(|mirror| {
                let key: Vec<(usize, f64)> = mirror
                    .planes
                    .iter()
                    .map(|(plane, parity)| (plane.axis, *parity))
                    .collect();
                let mut cache = self.mesh.images.lock().expect("the images");
                match cache.iter().find(|(t, k, _)| *t == tap && *k == key) {
                    Some((.., images)) => images.clone(),
                    None => {
                        let images = std::sync::Arc::new(Images::new(space, mirror, points));
                        cache.push((tap, key, images.clone()));
                        images
                    }
                }
            });
        let own = images.as_ref().map(|images| &images.own[..]);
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
                if own.is_some_and(|own| !own[bounds[k] + j]) {
                    continue;
                }
                let mix = |side: usize, v: [f64; 3]| match &point.mix {
                    Some(mix) => {
                        std::array::from_fn(|i| (0..3).map(|k| mix[side][i][k] * v[k]).sum())
                    }
                    None => v,
                };
                if wants.electric {
                    let e = [Ex, Ey, Ez].map(|c| self.value(point, c));
                    chunk.e[j] = mix(0, e.map(|(field, _)| field));
                    chunk.d[j] = mix(0, e.map(|(_, flux)| flux));
                }
                if wants.magnetic {
                    let h = [Hx, Hy, Hz].map(|c| self.value(point, c));
                    chunk.h[j] = mix(1, h.map(|(field, _)| field));
                    chunk.b[j] = mix(1, h.map(|(_, flux)| flux));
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
        drop(chunks);
        if let Some(images) = images {
            let times = |v: [f64; 3], signs: &[f64]| std::array::from_fn(|i| signs[i] * v[i]);
            for &(j, i, signs) in &images.copies {
                if wants.electric {
                    frame.e[j] = times(frame.e[i], &signs[..3]);
                    frame.d[j] = times(frame.d[i], &signs[..3]);
                }
                if wants.magnetic {
                    frame.h[j] = times(frame.h[i], &signs[3..]);
                    frame.b[j] = times(frame.b[i], &signs[3..]);
                }
                if wants.conductivity {
                    frame.sigma[j] = frame.sigma[i];
                    frame.sigma_m[j] = frame.sigma_m[i];
                }
            }
        }
    }

    fn waves(&self, outgoing: &mut [f64]) {
        self.mode_waves(outgoing);
        self.sheet_waves(outgoing);
    }

    fn source(&self, drive: usize) -> Option<(f64, f64)> {
        let (sheet, _) = (*self.sheets.get(drive)?)?;
        let mut delivered = None;
        for (weight, part) in self.parts() {
            let (voltage, current) = part.edges?.delivered(sheet, part.fields);
            let (v, i) = delivered.get_or_insert((0.0, 0.0));
            *v += weight * voltage;
            *i += weight * current;
        }
        delivered
    }

    fn quadrature_waves(&self, values: &mut [f64]) {
        for (k, (value, mode)) in values.iter_mut().zip(&self.mesh.ports.modes).enumerate() {
            *value = match mode.tilted {
                true => mode.quadrature(&self.mode_values(k)),
                false => 0.0,
            };
        }
    }

    fn basis_waves(&self, electric: &mut [f64], magnetic: &mut [f64]) {
        let mut at = 0;
        for (k, mode) in self.mesh.ports.modes.iter().enumerate() {
            let count = mode.basis.len() * mode.parts();
            mode.basis_overlaps(
                &self.mode_values(k),
                &mut electric[at..at + count],
                &mut magnetic[at..at + count],
            );
            at += count;
        }
    }

    fn losses(&self, losses: &mut [Loss<f64>]) {
        let space = self.mesh.space;
        let parts = self.parts();
        let points = &self.mesh.lossy;
        let bounds = bounds(&space.pool, points.len());
        let chunks = split(losses, &bounds);
        let folded = self.folded();
        let task = |task: usize| {
            let losses = take(&chunks[task]);
            let first = bounds[task];
            for (j, (loss, point)) in losses
                .iter_mut()
                .zip(&points[first..bounds[task + 1]])
                .enumerate()
            {
                let mut sum = Loss {
                    field: 0.0,
                    current: 0.0,
                    polarization: 0.0,
                };
                for (weight, part) in &parts {
                    let one = match *point {
                        LossPoint::Element(k) => {
                            let (field, current) =
                                part.edges.map_or((0.0, 0.0), |edges| edges.loss(k));
                            Loss {
                                field,
                                current,
                                polarization: 0.0,
                            }
                        }
                        LossPoint::Wall(k) => Loss {
                            field: part.walls.middle[k],
                            current: part.walls.field[k],
                            polarization: 0.0,
                        },
                        LossPoint::Wire(k) => Loss {
                            field: part.fields.wires.middle[k],
                            current: part.fields.wires.field[k],
                            polarization: 0.0,
                        },
                        LossPoint::Material(component, index) => {
                            let field = match &folded {
                                Some(folded) => {
                                    let (at, sign) = folded.lossy[first + j];
                                    sign * part.fields.raw(component, at)
                                }
                                None => part.fields.at(component, index),
                            };
                            match part.general.at(component, index) {
                                Some(point) => Loss {
                                    field,
                                    current: point.conductivity() * field,
                                    polarization: point.polarization(),
                                },
                                None => Loss {
                                    field,
                                    current: space.entry(component, index).sigma * field,
                                    polarization: 0.0,
                                },
                            }
                        }
                    };
                    sum.field += weight * one.field;
                    sum.current += weight * one.current;
                    sum.polarization += weight * one.polarization;
                }
                *loss = sum;
            }
        };
        space.pool.run(bounds.len() - 1, &task);
    }

    fn huygens(&self, surface: usize, e: &mut [f64], h: &mut [f64]) {
        let surface = &self.mesh.surfaces[surface];
        let waves = !(self.incident.is_empty() && self.bloch.is_empty());
        let incident = |component: Component, at: Option<[f64; 3]>| match at {
            Some(at) if waves => self.incident(component, at),
            _ => 0.0,
        };
        for (value, &(component, index, at)) in e.iter_mut().zip(&surface.electric) {
            *value = self.at(component, index) - incident(component, at);
        }
        for (value, &(component, indices, at)) in h.iter_mut().zip(&surface.magnetic) {
            *value = (self.at(component, indices[0]) - incident(component, at[0])
                + self.at(component, indices[1])
                - incident(component, at[1]))
                / 2.0;
        }
    }

    fn fluxes(&self, e: &mut [f64], h: &mut [f64], incident_e: &mut [f64], incident_h: &mut [f64]) {
        let incident = |component: Component, at: Option<[f64; 3]>| {
            at.map_or(0.0, |at| self.incident(component, at))
        };
        let waves = !(self.incident.is_empty() && self.bloch.is_empty());
        let folded = self.folded();
        let terms = &self.mesh.fluxes;
        let bounds = bounds(&self.mesh.space.pool, terms.len());
        let chunks: Vec<_> = [e, h, incident_e, incident_h]
            .map(|values| split(values, &bounds))
            .into_iter()
            .collect();
        let task = |task: usize| {
            let [e, h, incident_e, incident_h] = std::array::from_fn(|i| take(&chunks[i][task]));
            let first = bounds[task];
            for (j, term) in terms[first..bounds[task + 1]].iter().enumerate() {
                match &folded {
                    Some(folded) => {
                        let [(e_at, e_sign), (h0, s0), (h1, s1)] = folded.fluxes[first + j];
                        e[j] = term.e_share * e_sign * self.fields.raw(term.e, e_at);
                        h[j] = (s0 * self.fields.raw(term.h, h0)
                            + s1 * self.fields.raw(term.h, h1))
                            / 2.0;
                    }
                    None => {
                        e[j] = term.e_share * self.at(term.e, term.e_index);
                        h[j] = term
                            .h_index
                            .iter()
                            .map(|&index| self.at(term.h, index))
                            .sum::<f64>()
                            / 2.0;
                    }
                }
                if !waves {
                    continue;
                }
                incident_e[j] = incident(term.e, term.e_at);
                incident_h[j] = term
                    .h_at
                    .iter()
                    .map(|&at| incident(term.h, at))
                    .sum::<f64>()
                    / 2.0;
            }
        };
        self.mesh.space.pool.run(bounds.len() - 1, &task);
    }
}

/// What the mirror parts gave at a step, each read once for every run of
/// the group: per part, the frames of each tap, the losses, the far-field
/// surfaces' terms and the flux terms, each with whether it is this
/// step's. The buffers stay from step to step.
#[derive(Default)]
pub(super) struct PartReads {
    frames: RefCell<Vec<(usize, Wants, bool, Vec<Sample<f64>>)>>,
    losses: RefCell<(bool, Vec<Vec<Loss<f64>>>)>,
    huygens: RefCell<Vec<(usize, bool, Vec<(Vec<f64>, Vec<f64>)>)>>,
    fluxes: RefCell<(bool, Vec<[Vec<f64>; 4]>)>,
    /// Per part, the port modes' outgoing waves, their quadratures, and
    /// their basis overlaps on E then on H.
    waves: RefCell<(bool, Vec<Vec<f64>>)>,
    quadratures: RefCell<(bool, Vec<Vec<f64>>)>,
    basis: RefCell<(bool, Vec<Vec<f64>>)>,
}

impl PartReads {
    /// Starts a step: every read is stale.
    pub fn next_step(&mut self) {
        for entry in self.frames.get_mut() {
            entry.2 = false;
        }
        self.losses.get_mut().0 = false;
        self.waves.get_mut().0 = false;
        self.quadratures.get_mut().0 = false;
        self.basis.get_mut().0 = false;
        for entry in self.huygens.get_mut() {
            entry.1 = false;
        }
        self.fluxes.get_mut().0 = false;
    }
}

/// A run of a group as the recording reads it: its mix of the parts,
/// whose reads that every run shares come from `reads`, filled by the
/// first run to ask, and combined with the run's weights.
pub(super) struct Mixed<'a> {
    /// The run's own view, which mixes what is particular to it: its
    /// ports' waves and drives.
    pub view: View<'a>,
    /// Each part alone.
    pub parts: &'a [View<'a>],
    pub weights: &'a [f64],
    pub reads: &'a PartReads,
}

impl Mixed<'_> {
    /// `out` from reads every run of the group shares: each part's read
    /// once a step into `cache` by `read`, and summed with the run's
    /// weights.
    fn shared(
        &self,
        cache: &RefCell<(bool, Vec<Vec<f64>>)>,
        out: &mut [f64],
        read: impl Fn(&View<'_>, &mut [f64]),
    ) {
        let mut cache = cache.borrow_mut();
        let (fresh, parts) = &mut *cache;
        if !*fresh {
            parts.resize_with(self.parts.len(), Vec::new);
            for (part, one) in self.parts.iter().zip(parts.iter_mut()) {
                one.resize(out.len(), 0.0);
                read(part, one);
            }
            *fresh = true;
        }
        out.fill(0.0);
        for (one, &weight) in parts.iter().zip(self.weights) {
            add(out, one, weight);
        }
    }
}

/// `sum` += `weight` · `value`, element by element.
fn add(sum: &mut [f64], value: &[f64], weight: f64) {
    for (sum, value) in sum.iter_mut().zip(value) {
        *sum += weight * value;
    }
}

fn add3(sum: &mut [[f64; 3]], value: &[[f64; 3]], weight: f64) {
    for (sum, value) in sum.iter_mut().zip(value) {
        for k in 0..3 {
            sum[k] += weight * value[k];
        }
    }
}

impl RecordedFields<f64> for Mixed<'_> {
    fn sample(&self, tap: usize, frame: &mut Sample<f64>) {
        let wants = frame.wants;
        let mut cache = self.reads.frames.borrow_mut();
        let at = match cache.iter().position(|(t, w, ..)| *t == tap && *w == wants) {
            Some(at) => at,
            None => {
                cache.push((tap, wants, false, vec![frame.clone(); self.parts.len()]));
                cache.len() - 1
            }
        };
        let (_, _, fresh, frames) = &mut cache[at];
        if !*fresh {
            for (part, one) in self.parts.iter().zip(frames.iter_mut()) {
                part.sample(tap, one);
            }
            *fresh = true;
        }
        for list in [
            &mut frame.e,
            &mut frame.h,
            &mut frame.d,
            &mut frame.b,
            &mut frame.p,
            &mut frame.m,
        ] {
            list.fill([0.0; 3]);
        }
        for (one, &weight) in frames.iter().zip(self.weights) {
            add3(&mut frame.e, &one.e, weight);
            add3(&mut frame.h, &one.h, weight);
            add3(&mut frame.d, &one.d, weight);
            add3(&mut frame.b, &one.b, weight);
            add3(&mut frame.p, &one.p, weight);
            add3(&mut frame.m, &one.m, weight);
        }
        // The materials are every part's.
        frame.sigma.clone_from(&frames[0].sigma);
        frame.sigma_m.clone_from(&frames[0].sigma_m);
    }

    fn waves(&self, outgoing: &mut [f64]) {
        let modes = self.view.mesh.ports.modes.len();
        self.shared(&self.reads.waves, &mut outgoing[..modes], |part, out| {
            part.mode_waves(out)
        });
        self.view.sheet_waves(outgoing);
    }

    fn losses(&self, losses: &mut [Loss<f64>]) {
        let mut cache = self.reads.losses.borrow_mut();
        let (fresh, parts) = &mut *cache;
        if !*fresh {
            parts.resize_with(self.parts.len(), Vec::new);
            for (part, one) in self.parts.iter().zip(parts.iter_mut()) {
                one.resize(losses.len(), Loss::default());
                part.losses(one);
            }
            *fresh = true;
        }
        for (k, loss) in losses.iter_mut().enumerate() {
            let mut sum = Loss::default();
            for (one, &weight) in parts.iter().zip(self.weights) {
                sum.field += weight * one[k].field;
                sum.current += weight * one[k].current;
                sum.polarization += weight * one[k].polarization;
            }
            *loss = sum;
        }
    }

    fn fluxes(&self, e: &mut [f64], h: &mut [f64], incident_e: &mut [f64], incident_h: &mut [f64]) {
        let mut cache = self.reads.fluxes.borrow_mut();
        let (fresh, parts) = &mut *cache;
        if !*fresh {
            parts.resize_with(self.parts.len(), Default::default);
            for (part, one) in self.parts.iter().zip(parts.iter_mut()) {
                let [a, b, c, d] = one;
                a.resize(e.len(), 0.0);
                b.resize(h.len(), 0.0);
                c.resize(incident_e.len(), 0.0);
                d.resize(incident_h.len(), 0.0);
                part.fluxes(a, b, c, d);
            }
            *fresh = true;
        }
        e.fill(0.0);
        h.fill(0.0);
        for (one, &weight) in parts.iter().zip(self.weights) {
            add(e, &one[0], weight);
            add(h, &one[1], weight);
        }
        // Runs of parts have no incident waves.
        incident_e.copy_from_slice(&parts[0][2]);
        incident_h.copy_from_slice(&parts[0][3]);
    }

    fn basis_waves(&self, electric: &mut [f64], magnetic: &mut [f64]) {
        let split = electric.len();
        let mut both = vec![0.0; split + magnetic.len()];
        self.shared(&self.reads.basis, &mut both, |part, out| {
            let (e, h) = out.split_at_mut(split);
            part.basis_waves(e, h);
        });
        electric.copy_from_slice(&both[..split]);
        magnetic.copy_from_slice(&both[split..]);
    }

    fn quadrature_waves(&self, values: &mut [f64]) {
        self.shared(&self.reads.quadratures, values, |part, out| {
            part.quadrature_waves(out)
        });
    }

    fn huygens(&self, surface: usize, e: &mut [f64], h: &mut [f64]) {
        let mut cache = self.reads.huygens.borrow_mut();
        let at = match cache.iter().position(|(s, ..)| *s == surface) {
            Some(at) => at,
            None => {
                let parts = vec![(vec![0.0; e.len()], vec![0.0; h.len()]); self.parts.len()];
                cache.push((surface, false, parts));
                cache.len() - 1
            }
        };
        let (_, fresh, parts) = &mut cache[at];
        if !*fresh {
            for (part, (a, b)) in self.parts.iter().zip(parts.iter_mut()) {
                part.huygens(surface, a, b);
            }
            *fresh = true;
        }
        e.fill(0.0);
        h.fill(0.0);
        for ((a, b), &weight) in parts.iter().zip(self.weights) {
            add(e, a, weight);
            add(h, b, weight);
        }
    }

    fn source(&self, drive: usize) -> Option<(f64, f64)> {
        self.view.source(drive)
    }
}

/// Where a list of `count` cheap reads splits into the pool's tasks: one
/// task below [`PARALLEL_POINTS`]. A step's reads take about as long as
/// the pool takes to wake, so they gain some 2×, not the threads' count.
fn bounds(pool: &odezva_fdtd::pool::Pool, count: usize) -> Vec<usize> {
    let tasks = if count < PARALLEL_POINTS {
        1
    } else {
        pool.threads() * 4
    };
    (0..=tasks).map(|k| k * count / tasks).collect()
}

/// `values` cut at `bounds`, each piece for one task to take.
fn split<'a, T>(
    mut values: &'a mut [T],
    bounds: &[usize],
) -> Vec<std::sync::Mutex<Option<&'a mut [T]>>> {
    bounds
        .windows(2)
        .map(|pair| {
            let (head, tail) = std::mem::take(&mut values).split_at_mut(pair[1] - pair[0]);
            values = tail;
            std::sync::Mutex::new(Some(head))
        })
        .collect()
}

/// A task's piece from [`split`].
fn take<'a, T>(piece: &std::sync::Mutex<Option<&'a mut [T]>>) -> &'a mut [T] {
    piece
        .lock()
        .expect("a piece")
        .take()
        .expect("a piece per task")
}
