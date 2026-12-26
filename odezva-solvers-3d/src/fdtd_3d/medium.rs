//! Materials as the 3D FDTD sees them, and which one fills each point.
//!
//! They are the shared FDTD's, read once per axis: a component along x
//! takes ε_xx (or μ_xx), one along y ε_yy, one along z ε_zz, which differ
//! only for anisotropic materials. Points in materials that vary in time,
//! are dispersive or are nonlinear take the general update
//! ([`super::general`]); those that vary in space only take values at
//! their place in the fixed update.

use crate::{
    data::{
        domain::Dimension,
        geometry::{Axis, Point},
        model::Model,
        shapes::Outline,
    },
    jobs::solver::SolverInput,
};
pub(super) use odezva_fdtd::medium::{C_0, EPS_0, MU_0, Medium};
use odezva_fdtd::medium::{Material, Materials as AxisMaterials, Property};

/// A material's values along one axis: ε and μ (absolute) and the
/// conductivities, where they are constant; a varying one holds its value
/// in vacuum, unused, since its points take theirs from the runtime.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Values {
    pub eps: f64,
    pub mu: f64,
    pub sigma: f64,
    pub sigma_m: f64,
    pub pec: bool,
}

/// The materials of a model and the objects that place them.
pub(super) struct Materials {
    /// The shared materials as each axis sees them.
    pub axes: [AxisMaterials; 3],
    /// Per material, its values along x, y and z.
    pub values: Vec<[Values; 3]>,
    pub names: Vec<String>,
    /// Each material summarized for the mesh and the time step.
    pub media: Vec<Medium>,
    pub background: usize,
    /// Objects in the tree's order, the last in front: outline, its box
    /// (x0, y0, z0, x1, y1, z1) and its material. Opaque sheets come last,
    /// in front of all on their planes.
    pub objects: Vec<(Outline, [f64; 6], usize)>,
    /// Per object, the geometry nodes it is made of: its own and its
    /// operands'.
    pub object_nodes: Vec<Vec<crate::data::node::NodeId>>,
    /// Sheets thinner than their skin depth, which let fields through.
    pub resistive: Vec<Resistive>,
    /// Thin wires.
    pub wires: Vec<Wire>,
    /// Which objects' boxes reach each bin of space, built on the first
    /// lookup, for the list `objects` held then.
    bins: std::sync::OnceLock<Bins>,
}

/// A uniform grid of bins over the objects' boxes, each with the objects
/// whose box reaches it, in the tree's order: a point is tested against
/// its bin's objects only.
struct Bins {
    /// What `objects` was when the bins were made: its start and length.
    of: (usize, usize),
    min: [f64; 3],
    /// Bins per unit length along each axis, and their count.
    scale: [f64; 3],
    count: [usize; 3],
    lists: Vec<Vec<u32>>,
}

/// Fewer objects than this are searched in turn.
const BINNED_FROM: usize = 16;

impl Bins {
    fn new(objects: &[(Outline, [f64; 6], usize)]) -> Self {
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for (_, b, _) in objects {
            for axis in 0..3 {
                min[axis] = min[axis].min(b[axis]);
                max[axis] = max[axis].max(b[axis + 3]);
            }
        }
        // About eight bins an object, shared out by the box's proportions.
        let target = (8 * objects.len()).clamp(64, 1 << 18) as f64;
        let size = std::array::from_fn::<f64, 3, _>(|axis| (max[axis] - min[axis]).max(0.0));
        let thick: Vec<f64> = size.iter().copied().filter(|&l| l > 0.0).collect();
        let volume: f64 = thick.iter().product();
        let per = if thick.is_empty() {
            0.0
        } else {
            (target / volume).powf(1.0 / thick.len() as f64)
        };
        let count =
            std::array::from_fn(|axis| ((size[axis] * per).round() as usize).clamp(1, 1 << 12));
        let scale = std::array::from_fn(|axis| {
            if size[axis] > 0.0 {
                count[axis] as f64 / size[axis]
            } else {
                0.0
            }
        });
        let mut bins = Self {
            of: (objects.as_ptr() as usize, objects.len()),
            min,
            scale,
            count,
            lists: vec![Vec::new(); count.iter().product()],
        };
        for (k, (_, b, _)) in objects.iter().enumerate() {
            let low = bins.cell([b[0], b[1], b[2]]);
            let high = bins.cell([b[3], b[4], b[5]]);
            for i in low[0]..=high[0] {
                for j in low[1]..=high[1] {
                    for l in low[2]..=high[2] {
                        let at = bins.index([i, j, l]);
                        bins.lists[at].push(k as u32);
                    }
                }
            }
        }
        bins
    }

    /// The bin a point falls in, a point outside in the nearest: the same
    /// sum for a box's corner and a point on it, so a box's bins hold
    /// every point of it.
    fn cell(&self, p: [f64; 3]) -> [usize; 3] {
        std::array::from_fn(|axis| {
            let at = ((p[axis] - self.min[axis]) * self.scale[axis]).floor();
            if at.is_nan() || at < 0.0 {
                0
            } else {
                (at as usize).min(self.count[axis] - 1)
            }
        })
    }

    fn index(&self, [i, j, l]: [usize; 3]) -> usize {
        (l * self.count[1] + j) * self.count[0] + i
    }
}

/// A metal cylinder run as a thin wire: what it was and where.
pub(super) struct Thinned {
    /// Its place in the tree's order of objects.
    at: usize,
    object: (Outline, [f64; 6], usize),
    nodes: Vec<crate::data::node::NodeId>,
    /// The wire it runs as, as pushed onto the wires.
    pub wire: Wire,
}

/// A thin wire on the grid.
#[derive(Clone)]
pub(super) struct Wire {
    pub id: crate::data::node::NodeId,
    pub name: String,
    /// m.
    pub radius: f64,
    /// Its straight runs: axis, start and end; none for a straight wire.
    pub runs: Vec<(usize, [f64; 3], [f64; 3])>,
    /// Its path's points, m.
    pub points: Vec<[f64; 3]>,
    /// It runs straight from each point to the next ([`super::oblique`]).
    pub straight: bool,
    /// Its material's index.
    pub material: usize,
}

/// A sheet that lets fields through: its edges in its plane take its
/// conductance.
pub(super) struct Resistive {
    pub id: crate::data::node::NodeId,
    pub outline: Outline,
    /// (x0, y0, z0, x1, y1, z1).
    pub bounds: [f64; 6],
    /// The axis across it, and where it lies along it, m.
    pub axis: usize,
    pub at: f64,
    /// Per square, S.
    pub conductance: f64,
}

impl Materials {
    /// The materials of `model` inside `extent` (x0, y0, z0, x1, y1, z1,
    /// m), over `duration` (s) and up to `max_frequency` (Hz).
    pub fn new(
        input: &SolverInput,
        model: &Model,
        extent: [f64; 6],
        duration: f64,
        max_frequency: f64,
    ) -> Result<Self, String> {
        let axes = [
            AxisMaterials::new(input, model, Axis::X)?,
            AxisMaterials::new(input, model, Axis::Y)?,
            AxisMaterials::new(input, model, Axis::Z)?,
        ];
        let count = axes[0].list.len();
        let mut values = Vec::with_capacity(count);
        let mut names = Vec::with_capacity(count);
        for index in 0..count {
            let material = &axes[0].list[index];
            names.push(material.name.clone());
            let along = |axis: &AxisMaterials| -> Result<Values, String> {
                let material = &axis.list[index];
                let constant = |property: &Property, unused: f64| match *property {
                    Property::Constant(value) => value,
                    Property::Varying { .. } => unused,
                };
                Ok(Values {
                    eps: constant(&material.eps_r, 1.0) * EPS_0,
                    mu: constant(&material.mu_r, 1.0) * MU_0,
                    sigma: constant(&material.sigma, 0.0),
                    sigma_m: constant(&material.sigma_m, 0.0),
                    pec: material.pec,
                })
            };
            values.push([along(&axes[0])?, along(&axes[1])?, along(&axes[2])?]);
        }
        let index = |id| axes[0].index(id);
        let background = index(model.domain.background)?;
        let mut objects = Vec::with_capacity(model.geometry.len());
        let mut object_nodes = Vec::with_capacity(model.geometry.len());
        for object in &model.geometry {
            let mut nodes = vec![object.id];
            nodes.extend(object.body.leaves().into_iter().map(|(id, _, _)| id));
            nodes.extend(object.body.meshes());
            object_nodes.push(nodes);
            let outline = object
                .outline(Dimension::Three)
                .ok_or_else(|| format!("object '{}' has no constant shape", object.name))?;
            let bounds = outline.bounds();
            let get = |point: &Point<f64>| {
                [
                    point.x.unwrap_or(0.0),
                    point.y.unwrap_or(0.0),
                    point.z.unwrap_or(0.0),
                ]
            };
            let ([x0, y0, z0], [x1, y1, z1]) = (get(&bounds.min), get(&bounds.max));
            objects.push((outline, [x0, y0, z0, x1, y1, z1], index(object.material)?));
        }
        let mut resistive = Vec::new();
        for sheet in &model.sheets {
            let outline = sheet
                .outline(Dimension::Three)
                .ok_or_else(|| format!("sheet '{}' has no constant shape", sheet.name))?;
            let (axis, at) = sheet
                .plane()
                .ok_or_else(|| format!("sheet '{}' is turned off the axes", sheet.name))?;
            let bounds = outline.bounds();
            let get = |point: &Point<f64>| {
                [
                    point.x.unwrap_or(0.0),
                    point.y.unwrap_or(0.0),
                    point.z.unwrap_or(0.0),
                ]
            };
            let ([x0, y0, z0], [x1, y1, z1]) = (get(&bounds.min), get(&bounds.max));
            let bounds = [x0, y0, z0, x1, y1, z1];
            let material = index(sheet.material)?;
            match sheet.conductance(axes[0].list[material].metal, max_frequency) {
                Some(conductance) => resistive.push(Resistive {
                    id: sheet.id,
                    outline,
                    bounds,
                    axis: axis.index(),
                    at,
                    conductance,
                }),
                None => {
                    objects.push((outline, bounds, material));
                    object_nodes.push(vec![sheet.id]);
                }
            }
        }
        let wires = model
            .wires
            .iter()
            .map(|wire| -> Result<Wire, String> {
                let runs = wire
                    .runs()
                    .into_iter()
                    .map(|(axis, from, to)| (axis.index(), from, to))
                    .collect();
                Ok(Wire {
                    id: wire.id,
                    name: wire.name.clone(),
                    radius: wire.radius,
                    runs,
                    points: wire.points.clone(),
                    straight: wire.straight,
                    material: index(wire.material)?,
                })
            })
            .collect::<Result<_, _>>()?;
        let mut materials = Self {
            axes,
            values,
            names,
            media: Vec::new(),
            background,
            objects,
            object_nodes,
            resistive,
            wires,
            bins: std::sync::OnceLock::new(),
        };
        let samples = materials.samples(extent);
        let mut media: Option<Vec<Medium>> = None;
        for axis in &materials.axes {
            let sampled = axis.media(input, &samples, duration, max_frequency)?;
            media = Some(match media {
                None => sampled,
                Some(slowest) => slowest.into_iter().zip(sampled).map(slower).collect(),
            });
        }
        materials.media = media.unwrap_or_default();
        Ok(materials)
    }

    /// Where each material is sampled for its ranges: a varying one on a
    /// grid over each region it fills, a constant one once.
    fn samples(&self, extent: [f64; 6]) -> Vec<Vec<[f64; 3]>> {
        let count = self.values.len();
        let mut samples = vec![Vec::new(); count];
        let mut fallback = vec![Vec::new(); count];
        let middle = |b: [f64; 6]| {
            [
                (b[0] + b[3]) / 2.0,
                (b[1] + b[4]) / 2.0,
                (b[2] + b[5]) / 2.0,
            ]
        };
        let mut regions = vec![(extent, self.background)];
        regions.extend(
            self.objects
                .iter()
                .map(|&(_, bounds, material)| (bounds, material)),
        );
        let last = (SPACE_SAMPLES - 1) as f64;
        for (bounds, material) in regions {
            fallback[material].push(middle(bounds));
            if !self.axes.iter().any(|axis| varies(&axis.list[material])) {
                continue;
            }
            let b: [f64; 6] = std::array::from_fn(|k| {
                if k < 3 {
                    bounds[k].max(extent[k])
                } else {
                    bounds[k].min(extent[k])
                }
            });
            for k in 0..SPACE_SAMPLES.pow(3) {
                let f = [
                    k % SPACE_SAMPLES,
                    k / SPACE_SAMPLES % SPACE_SAMPLES,
                    k / SPACE_SAMPLES.pow(2),
                ]
                .map(|i| i as f64 / last);
                let at = std::array::from_fn(|a| b[a] + (b[a + 3] - b[a]) * f[a]);
                if self.at(at) == material {
                    samples[material].push(at);
                }
            }
        }
        for (samples, fallback) in samples.iter_mut().zip(fallback) {
            if samples.is_empty() {
                *samples = fallback;
            }
        }
        samples
    }

    /// Whether points of `electric` (else magnetic) components along
    /// `axis` in material `index` take the general update: that side of it
    /// varies in time, is dispersive or (for E) is nonlinear.
    pub fn general(&self, electric: bool, axis: usize, index: usize) -> bool {
        let material = &self.axes[axis].list[index];
        if material.pec {
            return false;
        }
        let in_time = |properties: [&Property; 2]| {
            material.time_varying && properties.iter().any(|p| p.is_varying())
        };
        if electric {
            !material.electric.is_empty()
                || material.is_nonlinear()
                || in_time([&material.eps_r, &material.sigma])
        } else {
            !material.magnetic.is_empty() || in_time([&material.mu_r, &material.sigma_m])
        }
    }

    /// Whether the electric side of material `index` takes the general
    /// update for its dispersion alone: not in time, not nonlinear.
    pub fn dispersive_only(&self, axis: usize, index: usize) -> bool {
        let material = &self.axes[axis].list[index];
        let in_time =
            material.time_varying && (material.eps_r.is_varying() || material.sigma.is_varying());
        !material.pec && !material.electric.is_empty() && !material.is_nonlinear() && !in_time
    }

    /// Whether that side of material `index` varies in space (only: one
    /// that also varies in time is general), so takes values per point.
    pub fn space_varying(&self, electric: bool, axis: usize, index: usize) -> bool {
        let material = &self.axes[axis].list[index];
        let (value, sigma) = if electric {
            (&material.eps_r, &material.sigma)
        } else {
            (&material.mu_r, &material.sigma_m)
        };
        !material.pec && (value.is_varying() || sigma.is_varying())
    }

    /// Whether `index` is the same along every axis, constant, linear and
    /// not dispersive: what a plane wave's 1D grid can step.
    pub fn plain(&self, index: usize) -> bool {
        let first = &self.values[index][0];
        self.axes
            .iter()
            .all(|axis| !varies(&axis.list[index]) && plain_material(&axis.list[index]))
            && self.values[index].iter().all(|values| values == first)
    }

    /// The material at (x, y, z): the last object there, else the
    /// background.
    pub fn at(&self, [x, y, z]: [f64; 3]) -> usize {
        let point = Point {
            anchor: None,
            x: Some(x),
            y: Some(y),
            z: Some(z),
        };
        let holds = |(outline, b, _): &&(Outline, [f64; 6], usize)| {
            x >= b[0]
                && x <= b[3]
                && y >= b[1]
                && y <= b[4]
                && z >= b[2]
                && z <= b[5]
                && outline.contains(&point)
        };
        let objects = &self.objects;
        let of = (objects.as_ptr() as usize, objects.len());
        let found = if objects.len() < BINNED_FROM {
            objects.iter().rev().find(holds)
        } else {
            let bins = self.bins.get_or_init(|| Bins::new(objects));
            if bins.of == of {
                bins.lists[bins.index(bins.cell([x, y, z]))]
                    .iter()
                    .rev()
                    .map(|&k| &objects[k as usize])
                    .find(holds)
            } else {
                // The list changed since: search it in turn.
                objects.iter().rev().find(holds)
            }
        };
        found.map_or(self.background, |&(_, _, material)| material)
    }

    /// Runs each straight metal cylinder along an axis whose radius is
    /// below `share` of the cell its surroundings ask for, `cell` of
    /// their largest refractive index, as a thin wire: its lines and its
    /// radius's fine cells are left out, and the wire model gives it the
    /// inductance its radius sets. Returns those it ran so, in the
    /// tree's order.
    pub fn thin_cylinders(
        &mut self,
        model: &Model,
        share: f64,
        cell: impl Fn(f64) -> f64,
    ) -> Vec<Thinned> {
        use crate::data::shapes::Solid;
        let mut thin: Vec<usize> = Vec::new();
        if share <= 0.0 {
            return Vec::new();
        }
        for k in 0..self.objects.len().min(model.geometry.len()) {
            let (Outline::Solid { solid, map, .. }, _, material) = &self.objects[k] else {
                continue;
            };
            let &Solid::Cylinder { start, end, radius } = solid else {
                continue;
            };
            if !self.media[*material].pec {
                continue;
            }
            let (from, to) = (map.apply(start), map.apply(end));
            let length: Vec<f64> = (0..3).map(|a| (to[a] - from[a]).abs()).collect();
            let Some(axis) = (0..3).find(|&a| length[a] > 0.0) else {
                continue;
            };
            if (0..3).any(|a| a != axis && length[a] > 1e-9 * length[axis]) {
                continue;
            }
            // Its radius as placed, the same across both other axes.
            let m = &map.matrix;
            let stretch = |v: [f64; 3]| {
                (0..3)
                    .map(|i| (0..3).map(|j| m[i][j] * v[j]).sum::<f64>().powi(2))
                    .sum::<f64>()
                    .sqrt()
            };
            let along = std::array::from_fn::<f64, 3, _>(|i| end[i] - start[i]);
            let across = if along[0].abs() < 0.9 * along.iter().map(|c| c.abs()).sum::<f64>() {
                [1.0, 0.0, 0.0]
            } else {
                [0.0, 1.0, 0.0]
            };
            let n = |v: [f64; 3]| {
                let l = v.iter().map(|c| c * c).sum::<f64>().sqrt();
                v.map(|c| c / l)
            };
            let cross = |a: [f64; 3], b: [f64; 3]| {
                [
                    a[1] * b[2] - a[2] * b[1],
                    a[2] * b[0] - a[0] * b[2],
                    a[0] * b[1] - a[1] * b[0],
                ]
            };
            let u = n(cross(along, across));
            let v = n(cross(along, u));
            let (su, sv) = (stretch(u), stretch(v));
            if (su - sv).abs() > 1e-9 * su {
                continue;
            }
            let radius = radius * su;
            // What surrounds its middle, just past its surface.
            let middle: [f64; 3] = std::array::from_fn(|a| (from[a] + to[a]) / 2.0);
            let mut index = 0.0f64;
            for (b, sign) in (0..3)
                .filter(|&b| b != axis)
                .flat_map(|b| [(b, -1.0), (b, 1.0)])
            {
                let mut at = middle;
                at[b] += sign * 1.5 * radius;
                let medium = &self.media[self.at(at)];
                if !medium.pec {
                    index = index.max(medium.max_index);
                }
            }
            if index <= 0.0 || radius >= share * cell(index) {
                continue;
            }
            let (low, high) = if from[axis] <= to[axis] {
                (from, to)
            } else {
                (to, from)
            };
            self.wires.push(Wire {
                id: model.geometry[k].id,
                name: model.geometry[k].name.clone(),
                radius,
                runs: vec![(axis, low, high)],
                points: vec![low, high],
                straight: false,
                material: *material,
            });
            thin.push(k);
        }
        let mut thinned: Vec<Thinned> = Vec::new();
        let first_wire = self.wires.len() - thin.len();
        for (n, &k) in thin.iter().enumerate().rev() {
            let object = self.objects.remove(k);
            let nodes = self.object_nodes.remove(k);
            let wire = self.wires[first_wire + n].clone();
            thinned.push(Thinned {
                at: k,
                object,
                nodes,
                wire,
            });
        }
        thinned.reverse();
        self.bins = std::sync::OnceLock::new();
        thinned
    }

    /// Meshes the cylinders `back` of `thinned` again, as solids, in their
    /// places in the tree's order.
    pub fn thicken(&mut self, thinned: &mut Vec<Thinned>, back: &[usize]) {
        let mut taken: Vec<Thinned> = Vec::new();
        for &k in back.iter().rev() {
            taken.push(thinned.remove(k));
        }
        taken.reverse();
        for item in taken {
            // Its place among the objects: its own, less those still thin
            // before it.
            let place = item.at - thinned.iter().filter(|t| t.at < item.at).count();
            self.objects.insert(place, item.object);
            self.object_nodes.insert(place, item.nodes);
            // Copies of one node share its id (a board's holes do): the
            // wire is this cylinder's by its points too.
            if let Some(k) = self
                .wires
                .iter()
                .position(|wire| wire.id == item.wire.id && wire.points == item.wire.points)
            {
                self.wires.remove(k);
            }
        }
        self.bins = std::sync::OnceLock::new();
    }

    /// Whether any object's box reaches into the box `b`.
    pub fn touched(&self, b: [f64; 6]) -> bool {
        self.objects.iter().any(|(_, o, _)| {
            o[0] <= b[3]
                && o[3] >= b[0]
                && o[1] <= b[4]
                && o[4] >= b[1]
                && o[2] <= b[5]
                && o[5] >= b[2]
        })
    }
}

/// Of two axes' samples of one material, what bounds both: the smaller ε
/// and μ, the larger index and natural frequency.
fn slower(pair: (Medium, Medium)) -> Medium {
    let (a, b) = pair;
    Medium {
        eps: a.eps.min(b.eps),
        mu: a.mu.min(b.mu),
        max_index: a.max_index.max(b.max_index),
        natural: a.natural.max(b.natural),
        ..a
    }
}

/// A varying material is sampled on this many points along each axis of
/// each region it fills: 2D's 33 per axis would make 36 000 points a
/// region, each sampled over the whole run.
const SPACE_SAMPLES: usize = 12;

/// Whether a property of `material` varies in space or time.
fn varies(material: &Material) -> bool {
    [
        &material.eps_r,
        &material.mu_r,
        &material.sigma,
        &material.sigma_m,
    ]
    .iter()
    .any(|property| property.is_varying())
        || material
            .electric
            .iter()
            .chain(&material.magnetic)
            .any(|term| term.is_varying())
}

/// Linear and not dispersive.
fn plain_material(material: &Material) -> bool {
    material.electric.is_empty() && material.magnetic.is_empty() && !material.is_nonlinear()
}
