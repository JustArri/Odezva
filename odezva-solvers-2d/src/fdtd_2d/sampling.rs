//! What the recording asks of the 2D FDTD: where its values are, and what
//! they are at a step.
//!
//! Probes take each component bilinearly from its own lattice at the
//! probe's point; monitors take every node of the extent inside their
//! region, components interpolated there alike. Outside the total-field
//! box the grid holds only the scattered field, so a sample there adds the
//! incident one.

use super::{
    edges::{EdgeRun, Edges},
    fields::Fields,
    general::General,
    grid::End,
    medium::Materials,
    port::{MEASURE_CELLS, PortIncident, Ports},
    source::{Box2, Incident, Part, Source, Tap},
    space::{Component, Lattice, Space, position, span},
    surfaces::{cell_at, conductor_edges},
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
        Exit, ExitKind, Fields as RecordedFields, FluxLine, FluxOwner, Frame, Huygens, HuygensTerm,
        Integral, Loss, Lossy, Mesh, Mirror, Needs, Placement, ReferencePlane, edge_grid,
    },
};

/// Taps with fewer points are sampled on one thread.
const PARALLEL_POINTS: usize = 4096;

/// One task's stretch of a frame.
struct Chunk<'a> {
    e: &'a mut [[f64; 3]],
    h: &'a mut [[f64; 3]],
    d: &'a mut [[f64; 3]],
    b: &'a mut [[f64; 3]],
    p: &'a mut [[f64; 3]],
    m: &'a mut [[f64; 3]],
    sigma: &'a mut [f64],
    sigma_m: &'a mut [f64],
}

/// The flux lines lie this many cells inside each open face: outside the
/// plane waves' total-field box and the ports' launch lines, two cells in.
const FLUX_CELLS: usize = 1;

/// One flux term: E at a point of the line's row, and H the mean of the
/// two rows of cells beside it, with the taps a plane wave's incident
/// field is taken at.
#[derive(Debug, Clone)]
struct FluxTerm {
    e: Component,
    e_index: usize,
    e_tap: Tap,
    h: Component,
    h_index: [usize; 2],
    h_taps: [Tap; 2],
}

/// A far-field contour's samples: tangential E on its row, and H the mean
/// of the rows of cells beside it, with their taps.
#[derive(Debug, Clone, Default)]
struct Contour {
    electric: Vec<(usize, Tap)>,
    magnetic: Vec<([usize; 2], [Tap; 2])>,
}

/// a × b.
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The unit vector along `component`'s axis.
fn unit(component: Component) -> [f64; 3] {
    use Component::*;
    match component {
        Ex | Hx => [1.0, 0.0, 0.0],
        Ey | Hy => [0.0, 1.0, 0.0],
        Ez | Hz => [0.0, 0.0, 1.0],
    }
}

/// One array value a sample takes, with its weight; `incident` when it
/// lies outside the total-field box, where the incident field is added.
#[derive(Debug, Clone, Copy)]
struct Weight {
    index: usize,
    weight: f64,
    incident: Option<Tap>,
}

/// A sample point: per component, the values it interpolates. A point
/// off a curved surface for a surface monitor also has the matrices that
/// carry its E and H back onto the surface.
#[derive(Debug, Clone, Default)]
struct Point {
    components: [Vec<Weight>; 6],
    mix: Option<Box<[[[f64; 3]; 3]; 2]>>,
}

/// The grid as the recording sees it.
pub(super) struct GridMesh<'a> {
    space: &'a Space,
    frame: Box2,
    ports: &'a Ports,
    edges: &'a Edges,
    /// Each discrete port's terminal, sheet and resistance, Ω.
    discrete: Vec<(Terminal, usize, f64)>,
    taps: Vec<Vec<Point>>,
    /// Each material's id, by its index.
    ids: Vec<MaterialId>,
    /// The lossy scalars the balance asked for: component and array index.
    lossy: Vec<LossPoint>,
    fluxes: Vec<FluxTerm>,
    contours: Vec<Contour>,
    /// The background's relative ε and μ, if constant and linear.
    background: Option<(f64, f64)>,
    /// The materials' geometry, which sample points take their side from.
    materials: Option<&'a Materials>,
}

impl<'a> GridMesh<'a> {
    pub fn new(
        space: &'a Space,
        frame: Box2,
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
            contours: Vec::new(),
            background: None,
            materials: None,
        }
    }

    /// The same mesh with the materials, so that samples interpolate only
    /// within their own: see [`GridMesh::point`].
    pub fn with_materials(mut self, materials: &'a Materials) -> Self {
        self.materials = Some(materials);
        self
    }

    /// The materials of samples at `points` (x, z), by id, as
    /// [`Self::side_at`] gives them; `None` without the materials.
    fn materials_at(
        &self,
        shape: Vec<usize>,
        points: impl Iterator<Item = (f64, f64)>,
    ) -> Option<Array> {
        self.materials?;
        let ids = points
            .map(|(x, z)| {
                self.side_at(x, z)
                    .and_then(|side| self.ids.get(side))
                    .map_or(f64::NAN, |id| id.0 as f64)
            })
            .collect();
        Some(Array::new(shape, "", ArrayData::Real(ids)))
    }

    /// The material a sample at (x, z) belongs to: the one there, except
    /// that a point on a perfect conductor's surface takes the side outside
    /// it, where its field is.
    fn side_at(&self, x: f64, z: f64) -> Option<usize> {
        let materials = self.materials?;
        let conductor = |material: usize| materials.material(material).pec;
        let own = materials.at(x, z);
        if !conductor(own) {
            return Some(own);
        }
        let nudge =
            |line: &super::grid::Line| 1e-6 * (line.nodes[line.last] - line.nodes[line.first]);
        let (dx, dz) = (nudge(&self.space.x), nudge(&self.space.z));
        [(-dx, 0.0), (dx, 0.0), (0.0, -dz), (0.0, dz)]
            .into_iter()
            .map(|(ox, oz)| materials.at(x + ox, z + oz))
            .find(|&material| !conductor(material))
            .or(Some(own))
    }

    /// Samples on every conductor's surface inside `region`: each piece's
    /// own a half cell out along its normal, from points on that side of
    /// it only, carried back to the surface by its curvature (see the
    /// [design](../../../book/src/design/surface-currents.md)).
    fn surface(
        &self,
        region: Option<&Region<f64>>,
    ) -> Result<(Vec<Point>, ResultGrid<Array>), String> {
        let materials = self
            .materials
            .ok_or("a surface monitor needs the model's materials")?;
        let space = self.space;
        let lines = [&space.x, &space.z];
        let edges = conductor_edges(materials, lines, region);
        let mut points = Vec::with_capacity(edges.len());
        let (mut vertices, mut cells, mut normals, mut lengths, mut ids) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for (k, conductor) in edges.iter().enumerate() {
            let [nx, nz] = conductor.normal;
            let base = conductor.edge.at;
            // Half the local step along the normal.
            let d = (nx.abs() * cell_at(&space.x, base[0]) + nz.abs() * cell_at(&space.z, base[1]))
                / 2.0;
            let mut point = self.point(base[0] + d * nx, base[1] + d * nz);
            // In (x, y, z): the normal, and the tangent the curve bends along.
            let n = [nx, 0.0, nz];
            let t = [-nz, 0.0, nx];
            let kappa = conductor.curvature;
            let identity = |i: usize, j: usize| f64::from(i == j);
            point.mix = Some(Box::new([
                std::array::from_fn(|i| {
                    std::array::from_fn(|j| identity(i, j) + d * kappa * n[i] * n[j])
                }),
                std::array::from_fn(|i| {
                    std::array::from_fn(|j| identity(i, j) + d * kappa * t[i] * t[j])
                }),
            ]));
            for component in Component::ALL {
                let (lx, lz) = component.lattice();
                let seen = space.seen(component);
                let weights = &mut point.components[component.index()];
                let keep = |weight: &Weight| {
                    if component.electric() && seen.fixed[weight.index] {
                        return false;
                    }
                    let (px, pz) = (
                        weight.index % space.layout.sx,
                        weight.index / space.layout.sx,
                    );
                    let x = position(&space.x, lx, px);
                    let z = position(&space.z, lz, pz);
                    (x - base[0]) * nx + (z - base[1]) * nz >= -1e-9 * d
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
            for corner in conductor.edge.ends {
                vertices.extend([corner[0], 0.0, corner[1]]);
            }
            cells.extend([2 * k, 2 * k + 1].map(|i| i as f64));
            normals.extend(n);
            lengths.push(conductor.edge.length());
            ids.push(
                self.ids
                    .get(conductor.material)
                    .map_or(f64::NAN, |id| id.0 as f64),
            );
        }
        let count = edges.len();
        let grid = ResultGrid::Surface {
            vertices: Array::new(vec![2 * count, 3], "m", ArrayData::Real(vertices)),
            cells: Array::new(vec![count, 2], "", ArrayData::Real(cells)),
            normals: Array::new(vec![count, 3], "", ArrayData::Real(normals)),
            areas: Array::new(vec![count], "m", ArrayData::Real(lengths)),
            materials: Array::new(vec![count], "", ArrayData::Real(ids)),
        };
        Ok((points, grid))
    }

    /// The same mesh with the background's relative ε and μ, which far
    /// fields are transformed in.
    pub fn with_background(mut self, background: Option<(f64, f64)>) -> Self {
        self.background = background;
        self
    }

    pub fn tap_count(&self) -> usize {
        self.taps.len()
    }

    /// The array values `tap`'s samples read, for what they `needs`.
    pub fn tap_reads(&self, tap: usize, needs: Needs) -> Vec<(Component, usize)> {
        let wanted = |component: Component| match needs {
            Needs::Electric => component.electric(),
            Needs::Magnetic => !component.electric(),
            Needs::Both => true,
        };
        let mut reads: Vec<(Component, usize)> = self.taps[tap]
            .iter()
            .flat_map(|point| {
                Component::ALL
                    .into_iter()
                    .filter(|&component| wanted(component))
                    .flat_map(move |component| {
                        point.components[component.index()]
                            .iter()
                            .map(move |weight| (component, weight.index))
                    })
            })
            .collect();
        reads.sort_unstable_by_key(|&(component, index)| (component.index(), index));
        reads.dedup_by_key(|&mut (component, index)| (component.index(), index));
        reads
    }

    /// The array values every step's recording reads besides taps: ports'
    /// lines, flux lines and lossy points.
    pub fn step_reads(&self) -> Vec<(Component, usize)> {
        let mut reads: Vec<(Component, usize)> = Vec::new();
        for mode in &self.ports.modes {
            reads.extend(mode.reads());
        }
        for term in &self.fluxes {
            reads.push((term.e, term.e_index));
            reads.extend(term.h_index.map(|index| (term.h, index)));
        }
        for point in &self.lossy {
            if let LossPoint::Material(component, index) = *point {
                reads.push((component, index));
            }
        }
        for contour in &self.contours {
            for (index, tap) in &contour.electric {
                reads.push((tap.component, *index));
            }
            for (indices, taps) in &contour.magnetic {
                reads.extend(indices.map(|index| (taps[0].component, index)));
            }
        }
        reads.sort_unstable_by_key(|&(component, index)| (component.index(), index));
        reads.dedup_by_key(|&mut (component, index)| (component.index(), index));
        reads
    }

    /// A component's tap at (px, pz), for its incident field.
    fn tap(&self, component: Component, px: usize, pz: usize) -> Tap {
        let (lx, lz) = component.lattice();
        Tap {
            component,
            x: position(&self.space.x, lx, px),
            z: position(&self.space.z, lz, pz),
            px,
            pz,
        }
    }

    /// The flux lines of one open face `depth` cells inside it, its ports'
    /// stretches apart, and their terms.
    fn face_lines(&self, face: Face, depth: usize) -> Vec<(FluxOwner, Vec<f64>, Vec<FluxTerm>)> {
        use Component::*;
        let space = self.space;
        let normal_z = matches!(face, Face::ZMin | Face::ZMax);
        let (normal, tangent) = if normal_z {
            (&space.z, &space.x)
        } else {
            (&space.x, &space.z)
        };
        let min = matches!(face, Face::XMin | Face::ZMin);
        let row = if min {
            normal.first + depth
        } else {
            normal.last - depth
        };
        // Outward along the normal.
        let outward = if min { -1.0 } else { 1.0 };
        let at = |tp: usize, np: usize| {
            if normal_z { (tp, np) } else { (np, tp) }
        };
        let periodic = tangent.periodic();
        // The line's tangent nodes: inside the lines of open faces beside
        // it, so that the lines meet at the corners.
        let (lo, hi) = if periodic {
            (0, tangent.len() - 2)
        } else {
            (
                tangent.first + usize::from(tangent.ends[0] == End::Open) * FLUX_CELLS,
                tangent.last - usize::from(tangent.ends[1] == End::Open) * FLUX_CELLS,
            )
        };
        let node_weight = |i: usize| {
            if periodic {
                tangent.dual[i]
            } else {
                let left = if i > lo { tangent.h[i - 1] } else { 0.0 };
                let right = if i < hi { tangent.h[i] } else { 0.0 };
                (left + right) / 2.0
            }
        };
        let cells_end = if periodic { hi + 1 } else { hi };
        // (E, H, sign of E H along the normal), per system: S_z = Ex Hy −
        // Ey Hx and S_x = Ey Hz − Ez Hy.
        let te = if normal_z {
            (Ey, Hx, -1.0)
        } else {
            (Ey, Hz, 1.0)
        };
        let tm = if normal_z {
            (Ex, Hy, 1.0)
        } else {
            (Ez, Hy, -1.0)
        };
        let owner = |node: bool, i: usize| {
            self.ports
                .lines
                .iter()
                .enumerate()
                .find(|(_, line)| line.face == face && line.holds(node, i))
                .and_then(|(index, _)| {
                    self.ports
                        .modes
                        .iter()
                        .find(|mode| mode.line == index)
                        .map(|mode| FluxOwner::Port(mode.terminal.source()))
                })
                .unwrap_or(FluxOwner::Face(face))
        };
        let mut lines: Vec<(FluxOwner, Vec<f64>, Vec<FluxTerm>)> = Vec::new();
        let mut push = |owner: FluxOwner, weight: f64, term: FluxTerm| match lines
            .iter_mut()
            .find(|(known, _, _)| *known == owner)
        {
            Some((_, weights, terms)) => {
                weights.push(weight);
                terms.push(term);
            }
            None => lines.push((owner, vec![weight], vec![term])),
        };
        let term = |(e, h, _): (Component, Component, f64), tp: usize| {
            let (ex, ez) = at(tp, row + 1);
            let below = at(tp, row);
            FluxTerm {
                e,
                e_index: space.layout.at(ex, ez),
                e_tap: GridMesh::tap(self, e, ex, ez),
                h,
                h_index: [space.layout.at(below.0, below.1), space.layout.at(ex, ez)],
                h_taps: [
                    GridMesh::tap(self, h, below.0, below.1),
                    GridMesh::tap(self, h, ex, ez),
                ],
            }
        };
        for i in lo..=hi {
            push(
                owner(true, i),
                outward * te.2 * node_weight(i),
                term(te, i + 1),
            );
        }
        for c in lo..cells_end {
            push(
                owner(false, c),
                outward * tm.2 * tangent.h[c],
                term(tm, c + 1),
            );
        }
        lines
    }

    /// The point (x, z) as each component's bilinear stencil, over the
    /// grid's values of the sample's own material only where it has some:
    /// across an interface the normal field jumps, and an E a conductor
    /// cuts holds the field of its open part. Inside a perfect conductor
    /// every field is 0.
    fn point(&self, x: f64, z: f64) -> Point {
        let space = self.space;
        let mut point = Point::default();
        let side = self.side_at(x, z);
        if let (Some(side), Some(materials)) = (side, self.materials)
            && materials.material(side).pec
        {
            return point;
        }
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
            let Some(side) = side.and_then(|side| u16::try_from(side).ok()) else {
                continue;
            };
            let sides = &space.seen[component.index()].side;
            let weights = &mut point.components[component.index()];
            let own = |weight: &Weight| sides[weight.index] == side;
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
}

impl GridMesh<'_> {
    /// A sample of one component at (px, pz) alone, as it lies on the grid.
    fn edge(&self, component: Component, px: usize, pz: usize) -> Point {
        let mut point = Point::default();
        point.components[component.index()].push(Weight {
            index: self.space.layout.at(px, pz),
            weight: 1.0,
            incident: (!self.frame.total(component, px, pz))
                .then(|| GridMesh::tap(self, component, px, pz)),
        });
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
                        materials: self.materials_at(vec![1, 1], [(px, pz)].into_iter()),
                    },
                )
            }
            Placement::Surface(region) => self.surface(region.as_ref())?,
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
                // Values index x first, then z.
                let nodes: Vec<(f64, f64)> = xs
                    .iter()
                    .flat_map(|&i| zs.iter().map(move |&k| (x.nodes[i], z.nodes[k])))
                    .collect();
                let points: Vec<Point> = nodes.iter().map(|&(x, z)| self.point(x, z)).collect();
                let materials = self.materials_at(vec![xs.len(), zs.len()], nodes.into_iter());
                (
                    points,
                    ResultGrid::Rectilinear {
                        x: Some(Array::real("m", xs.iter().map(|&i| x.nodes[i]).collect())),
                        y: None,
                        z: Some(Array::real("m", zs.iter().map(|&k| z.nodes[k]).collect())),
                        materials,
                    },
                )
            }
        };
        self.taps.push(points);
        Ok(grid)
    }

    fn edges(&mut self, integral: &Integral) -> Result<(ResultGrid<Array>, Vec<[f64; 3]>), String> {
        let space = self.space;
        let (x, z) = (&space.x, &space.z);
        let mut points = Vec::new();
        let mut midpoints = Vec::new();
        let mut lengths = Vec::new();
        match integral {
            Integral::Path { position, end } => {
                let node = |point: &crate::data::geometry::Point<f64>| {
                    (
                        x.nearest_node(point.x.unwrap_or(0.0)),
                        z.nearest_node(point.z.unwrap_or(0.0)),
                    )
                };
                let ((i0, k0), (i1, k1)) = (node(position), node(end));
                if (i0, k0) == (i1, k1) {
                    return Err("its two ends take the same node".into());
                }
                // Along x at z's first node, then along z at x's last.
                let sign = if i1 > i0 { 1.0 } else { -1.0 };
                for c in i0.min(i1)..i0.max(i1) {
                    points.push(self.edge(Component::Ex, c + 1, k0 + 1));
                    midpoints.push([x.center(c), 0.0, z.nodes[k0]]);
                    lengths.push([sign * x.h[c], 0.0, 0.0]);
                }
                let sign = if k1 > k0 { 1.0 } else { -1.0 };
                for c in k0.min(k1)..k0.max(k1) {
                    points.push(self.edge(Component::Ez, i1 + 1, c + 1));
                    midpoints.push([x.nodes[i1], 0.0, z.center(c)]);
                    lengths.push([0.0, 0.0, sign * z.h[c]]);
                }
            }
            Integral::Loop(region) => {
                let cells = |line: &super::grid::Line, low: Option<f64>, high: Option<f64>| {
                    let (low, high) = (low.unwrap_or(0.0), high.unwrap_or(0.0));
                    (line.nearest_cell(low), line.nearest_cell(high))
                };
                let (cx0, cx1) = cells(x, region.min.x, region.max.x);
                let (cz0, cz1) = cells(z, region.min.z, region.max.z);
                if cx1 <= cx0 || cz1 <= cz0 {
                    return Err(
                        "the loop is narrower than a cell: its sides take the same cell centers"
                            .into(),
                    );
                }
                // Counterclockwise seen from +y, that is from +z towards +x:
                // up z at its low x, along x at its high z, back down z, back
                // along x.
                let gap = |line: &super::grid::Line, node: usize| {
                    line.center(node) - line.center(node - 1)
                };
                let mut side_z = |cx: usize, sign: f64| {
                    for k in cz0 + 1..=cz1 {
                        points.push(self.edge(Component::Hz, cx + 1, k + 1));
                        midpoints.push([x.center(cx), 0.0, z.nodes[k]]);
                        lengths.push([0.0, 0.0, sign * gap(z, k)]);
                    }
                };
                side_z(cx0, 1.0);
                side_z(cx1, -1.0);
                let mut side_x = |cz: usize, sign: f64| {
                    for i in cx0 + 1..=cx1 {
                        points.push(self.edge(Component::Hx, i + 1, cz + 1));
                        midpoints.push([x.nodes[i], 0.0, z.center(cz)]);
                        lengths.push([sign * gap(x, i), 0.0, 0.0]);
                    }
                };
                side_x(cz1, 1.0);
                side_x(cz0, -1.0);
            }
        }
        self.taps.push(points);
        Ok((edge_grid(&midpoints), lengths))
    }

    fn exits(&self) -> Vec<Exit> {
        self.ports
            .modes
            .iter()
            .map(|mode| Exit {
                // Unit-power modes are their own reference, unless a
                // voltage path gives them a line impedance.
                kind: ExitKind::Port {
                    terminal: mode.terminal,
                    reference_impedance: mode.reference_impedance(),
                    reference: ReferencePlane::Phases(mode.phases.clone()),
                },
                eta: mode.eta,
                basis: mode.basis_frequencies(),
                scales: mode.scales.clone(),
                cutoff: mode.cutoff,
                phased: None,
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
        for component in Component::ALL {
            let (lx, lz) = component.lattice();
            let wx = Space::weights(&space.x, lx);
            let wz = Space::weights(&space.z, lz);
            for site in &space.lossy[component.index()] {
                // Inside the extent only: the PML is not a material.
                let area = wx[site.p[0]] * wz[site.p[1]];
                if area == 0.0 {
                    continue;
                }
                self.lossy.push(LossPoint::Material(component, site.index));
                lossy.push(Lossy {
                    magnetic: !component.electric(),
                    volume: area,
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
        // Lossy metals' walls: what E on the wall does against the H
        // beside it.
        for (k, wall) in space.walls.surfaces().enumerate() {
            let surface = wall.surface.as_ref().expect("a surface");
            let (lx, lz) = wall.component.lattice();
            let (px, pz) = (wall.index % space.layout.sx, wall.index / space.layout.sx);
            let area = Space::weights(&space.x, lx)[px] * Space::weights(&space.z, lz)[pz];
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
        // An element: its sheet's E and current, times its scale per unit
        // length in y.
        for (k, element) in self.edges.elements.list.iter().enumerate() {
            let odezva_fdtd::elements::Owner::Element(id) = element.owner else {
                continue;
            };
            self.lossy.push(LossPoint::Element(k));
            lossy.push(Lossy {
                magnetic: false,
                volume: self.edges.scale(k),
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
        for face in [Face::XMin, Face::XMax, Face::ZMin, Face::ZMax] {
            let (line, end) = match face {
                Face::XMin => (&space.x, 0),
                Face::XMax => (&space.x, 1),
                Face::ZMin => (&space.z, 0),
                Face::ZMax => (&space.z, 1),
                Face::YMin | Face::YMax => unreachable!("2D has no y faces"),
            };
            if line.ends[end] != End::Open {
                continue;
            }
            for (owner, weights, terms) in self.face_lines(face, FLUX_CELLS) {
                self.fluxes.extend(terms);
                lines.push(FluxLine { owner, weights });
            }
            // Across each port inside its launch, inward.
            for (owner, weights, terms) in self.face_lines(face, MEASURE_CELLS) {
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
        use Component::*;
        let space = self.space;
        let medium = self.background.ok_or(
            "far fields are transformed in the background, which must be constant, linear, \
             not dispersive and the same along every axis",
        )?;
        // Per axis (x, z): the contour's first and last node.
        let mut bounds = [[0usize; 2]; 2];
        let mut mirrors = Vec::new();
        for (slot, (line, name, axis)) in [(&space.x, "x", 0), (&space.z, "z", 2)]
            .into_iter()
            .enumerate()
        {
            if line.periodic() {
                return Err(format!(
                    "the domain is periodic along {name}: a far field needs open faces or walls"
                ));
            }
            let inner = |end: usize| usize::from(line.ends[end] == End::Open) * FLUX_CELLS;
            let (lo, hi) = (line.first + inner(0), line.last - inner(1));
            let nearest = |at: f64| {
                (lo..=hi)
                    .min_by(|&a, &b| {
                        (line.nodes[a] - at)
                            .abs()
                            .total_cmp(&(line.nodes[b] - at).abs())
                    })
                    .unwrap_or(lo)
            };
            let [first, last] = match region {
                Some(region) => {
                    let pick = |point: &crate::data::geometry::Point<f64>| {
                        if axis == 0 { point.x } else { point.z }.unwrap_or(0.0)
                    };
                    let (a, b) = (pick(&region.min), pick(&region.max));
                    [nearest(a.min(b)), nearest(a.max(b))]
                }
                None => [lo, hi],
            };
            if last <= first {
                return Err(format!("the far field's contour has no cells along {name}"));
            }
            bounds[slot] = [first, last];
            let mut walls = 0;
            for (end, node) in [(0, first), (1, last)] {
                let electric = match line.ends[end] {
                    End::Electric => true,
                    End::Magnetic => false,
                    End::Open | End::Periodic => continue,
                };
                if node == if end == 0 { line.first } else { line.last } {
                    walls += 1;
                    mirrors.push(Mirror {
                        axis,
                        at: line.nodes[node],
                        electric,
                        min: end == 0,
                    });
                }
            }
            if walls > 1 {
                return Err(format!(
                    "the far field's contour lies between two walls along {name}, whose images \
                     never end; make one of them open"
                ));
            }
        }
        let mut contour = Contour::default();
        let mut huygens = Huygens {
            mirrors,
            medium,
            ..Huygens::default()
        };
        for face in [Face::XMin, Face::XMax, Face::ZMin, Face::ZMax] {
            let normal_z = matches!(face, Face::ZMin | Face::ZMax);
            let min = matches!(face, Face::XMin | Face::ZMin);
            let (n_slot, t_slot) = if normal_z { (1, 0) } else { (0, 1) };
            let axis = [0, 2][n_slot];
            if huygens
                .mirrors
                .iter()
                .any(|mirror| mirror.axis == axis && mirror.min == min)
            {
                continue;
            }
            let row = bounds[n_slot][usize::from(!min)];
            let tangent = if normal_z { &space.x } else { &space.z };
            let [lo, hi] = bounds[t_slot];
            let mut outward = [0.0; 3];
            outward[axis] = if min { -1.0 } else { 1.0 };
            let at = |tp: usize, np: usize| if normal_z { (tp, np) } else { (np, tp) };
            let in_port = |node: bool, i: usize| {
                self.ports
                    .lines
                    .iter()
                    .any(|line| line.face == face && line.holds(node, i))
            };
            // E_y on nodes with H along the tangent; E along the tangent on
            // cells with H_y. J = n̂ × H, M = −n̂ × E.
            let (e_node, h_node) = if normal_z { (Ey, Hx) } else { (Ey, Hz) };
            let (e_cell, h_cell) = if normal_z { (Ex, Hy) } else { (Ez, Hy) };
            let mut add = |(e, h): (Component, Component), tp: usize, length: f64| {
                let (ex, ez) = at(tp, row + 1);
                let below = at(tp, row);
                let e_tap = GridMesh::tap(self, e, ex, ez);
                let place = [e_tap.x, 0.0, e_tap.z];
                huygens.electric.push(HuygensTerm {
                    at: place,
                    current: cross(outward, unit(e)).map(|value| -value * length),
                });
                huygens.magnetic.push(HuygensTerm {
                    at: place,
                    current: cross(outward, unit(h)).map(|value| value * length),
                });
                contour.electric.push((space.layout.at(ex, ez), e_tap));
                contour.magnetic.push((
                    [space.layout.at(below.0, below.1), space.layout.at(ex, ez)],
                    [
                        GridMesh::tap(self, h, below.0, below.1),
                        GridMesh::tap(self, h, ex, ez),
                    ],
                ));
            };
            for i in lo..=hi {
                if in_port(true, i) {
                    continue;
                }
                let left = if i > lo { tangent.h[i - 1] } else { 0.0 };
                let right = if i < hi { tangent.h[i] } else { 0.0 };
                add((e_node, h_node), i + 1, (left + right) / 2.0);
            }
            for c in lo..hi {
                if in_port(false, c) {
                    continue;
                }
                add((e_cell, h_cell), c + 1, tangent.h[c]);
            }
        }
        self.contours.push(contour);
        Ok(huygens)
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
    pub walls: &'a WallState,
    /// The part of the complex field these fields hold.
    pub part: Part,
    pub edges: Option<&'a EdgeRun<'a>>,
    /// Per drive, the sheet it drives, if one, and its source now in the
    /// sheet's units.
    pub sheets: &'a [Option<(usize, f64)>],
}

/// A point whose loss the balance takes: a lossy material's, or a lossy
/// metal's wall by its place among the surfaces.
#[derive(Debug, Clone, Copy)]
enum LossPoint {
    Material(Component, usize),
    Wall(usize),
    /// An element's sheet.
    Element(usize),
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
                    self.incident
                        .iter()
                        .map(|wave| wave.at(tap, self.part))
                        .sum::<f64>()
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
        let points = &self.mesh.taps[tap];
        let wants = frame.wants;
        let space = self.mesh.space;
        let tasks = if points.len() < PARALLEL_POINTS {
            1
        } else {
            space.pool.threads() * 4
        };
        // Each task's stretch of points, and of each of the frame's rows.
        let count = points.len();
        let bounds: Vec<usize> = (0..=tasks).map(|k| k * count / tasks).collect();
        let mut chunks: Vec<std::sync::Mutex<Option<Chunk>>> = Vec::with_capacity(tasks);
        let Frame {
            e,
            h,
            d,
            b,
            p,
            m,
            sigma,
            sigma_m,
            ..
        } = frame;
        let (mut e, mut h, mut d, mut b, mut p, mut m) = (
            &mut e[..],
            &mut h[..],
            &mut d[..],
            &mut b[..],
            &mut p[..],
            &mut m[..],
        );
        let (mut sigma, mut sigma_m) = (&mut sigma[..], &mut sigma_m[..]);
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
                p: cut!(p),
                m: cut!(m),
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
                let mix = |side: usize, v: [f64; 3]| match &point.mix {
                    Some(mix) => {
                        std::array::from_fn(|i| (0..3).map(|k| mix[side][i][k] * v[k]).sum())
                    }
                    None => v,
                };
                if wants.electric {
                    let e = [Ex, Ey, Ez].map(|c| self.value(point, c));
                    chunk.e[j] = mix(0, e.map(|(field, _, _)| field));
                    chunk.d[j] = mix(0, e.map(|(_, flux, _)| flux));
                    chunk.p[j] = e.map(|(_, _, polarization)| polarization);
                }
                if wants.magnetic {
                    let h = [Hx, Hy, Hz].map(|c| self.value(point, c));
                    chunk.h[j] = mix(1, h.map(|(field, _, _)| field));
                    chunk.b[j] = mix(1, h.map(|(_, flux, _)| flux));
                    chunk.m[j] = h.map(|(_, _, polarization)| polarization);
                }
                if wants.conductivity {
                    chunk.sigma[j] = self.conductivity(point, Ey);
                    chunk.sigma_m[j] = self.conductivity(point, Hy);
                }
            }
        };
        space.pool.run(tasks, &task);
    }

    fn waves(&self, outgoing: &mut [f64]) {
        for (wave, mode) in outgoing.iter_mut().zip(&self.mesh.ports.modes) {
            *wave = mode.outgoing(self.fields);
        }
        // A discrete port's V − V_s/2 over √R, V_s while it drives.
        let Some(edges) = self.edges else {
            return;
        };
        let sheets = edges.sheets(self.fields);
        let rest = &mut outgoing[self.mesh.ports.modes.len()..];
        for (wave, &(_, sheet, resistance)) in rest.iter_mut().zip(&self.mesh.discrete) {
            let own: f64 = self
                .sheets
                .iter()
                .flatten()
                .filter(|(driven, _)| *driven == sheet)
                .map(|(_, source)| source / 2.0)
                .sum();
            *wave = (sheets[sheet] - own) / resistance.sqrt();
        }
    }

    fn source(&self, drive: usize) -> Option<(f64, f64)> {
        let (sheet, _) = (*self.sheets.get(drive)?)?;
        Some(self.edges?.delivered(sheet, self.fields))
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

    fn losses(&self, losses: &mut [Loss<f64>]) {
        let surfaces: Vec<_> = self.mesh.space.walls.surfaces().collect();
        for (loss, point) in losses.iter_mut().zip(&self.mesh.lossy) {
            let (component, index) = match *point {
                LossPoint::Material(component, index) => (component, index),
                LossPoint::Wall(k) => {
                    let wall = surfaces[k];
                    let density = wall.surface.as_ref().map_or(0.0, |surface| surface.density);
                    // H at the wall's E's time.
                    *loss = Loss {
                        field: self.walls.middle[k],
                        current: density * self.walls.field[k],
                        polarization: 0.0,
                    };
                    continue;
                }
                LossPoint::Element(k) => {
                    let (field, current) = self.edges.map_or((0.0, 0.0), |edges| edges.loss(k));
                    *loss = Loss {
                        field,
                        current,
                        polarization: 0.0,
                    };
                    continue;
                }
            };
            let values = self.fields.component(component);
            let field = values.get(index).copied().unwrap_or(0.0);
            *loss = match self.general.at(component, index) {
                Some(point) => Loss {
                    field,
                    current: point.conductivity() * field,
                    polarization: point.polarization(),
                },
                None => Loss {
                    field,
                    current: self.mesh.space.seen(component).sigma[index] * field,
                    polarization: 0.0,
                },
            };
        }
    }

    fn huygens(&self, surface: usize, e: &mut [f64], h: &mut [f64]) {
        let contour = &self.mesh.contours[surface];
        // The scattered field: inside the total-field box, less the
        // incident one.
        let scattered = |index: usize, tap: Tap| {
            let value = self
                .fields
                .component(tap.component)
                .get(index)
                .copied()
                .unwrap_or(0.0);
            if self.incident.is_empty() || !self.mesh.frame.total(tap.component, tap.px, tap.pz) {
                return value;
            }
            value
                - self
                    .incident
                    .iter()
                    .map(|wave| wave.at(tap, self.part))
                    .sum::<f64>()
        };
        for (value, &(index, tap)) in e.iter_mut().zip(&contour.electric) {
            *value = scattered(index, tap);
        }
        for (value, &(indices, taps)) in h.iter_mut().zip(&contour.magnetic) {
            *value = (scattered(indices[0], taps[0]) + scattered(indices[1], taps[1])) / 2.0;
        }
    }

    fn fluxes(&self, e: &mut [f64], h: &mut [f64], incident_e: &mut [f64], incident_h: &mut [f64]) {
        let incident = |tap: Tap| {
            self.incident
                .iter()
                .map(|wave| wave.at(tap, self.part))
                .sum::<f64>()
        };
        for (k, term) in self.mesh.fluxes.iter().enumerate() {
            let values = self.fields.component(term.e);
            e[k] = values.get(term.e_index).copied().unwrap_or(0.0);
            let values = self.fields.component(term.h);
            h[k] = term
                .h_index
                .iter()
                .map(|&index| values.get(index).copied().unwrap_or(0.0))
                .sum::<f64>()
                / 2.0;
            if self.incident.is_empty() {
                continue;
            }
            incident_e[k] = if self.mesh.frame.total(term.e, term.e_tap.px, term.e_tap.pz) {
                0.0
            } else {
                incident(term.e_tap)
            };
            incident_h[k] = term
                .h_taps
                .iter()
                .map(|&tap| {
                    if self.mesh.frame.total(term.h, tap.px, tap.pz) {
                        0.0
                    } else {
                        incident(tap)
                    }
                })
                .sum::<f64>()
                / 2.0;
        }
    }
}
