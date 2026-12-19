//! Materials as the 2D FDTD sees them, and which one fills each point.
//!
//! They are the shared FDTD's, read once per axis: a component along x
//! takes ε_xx (or μ_xx), one along y ε_yy, one along z ε_zz, which differ
//! only for anisotropic materials.

use super::space::Component;
use crate::{
    data::{
        domain::Dimension,
        geometry::{Axis, Point},
        model::Model,
        shapes::Outline,
    },
    jobs::solver::SolverInput,
};
pub(super) use odezva_fdtd::medium::{C_0, EPS_0, MU_0, Material, Medium, Property};
use odezva_fdtd::medium::{Materials as AxisMaterials, SPACE_SAMPLES};

/// The materials of a model and the objects that place them.
pub(super) struct Materials {
    /// The materials as a field along x, y and z sees them, each in the
    /// model's order.
    pub axes: [AxisMaterials; 3],
    /// Each material sampled over the space it fills and the run, its
    /// slowest axis: they size the mesh and the time step.
    pub media: Vec<Medium>,
    pub background: usize,
    /// Objects in the tree's order, the last in front: outline, its box
    /// (x0, z0, x1, z1) and its material. Opaque sheets come last, in front
    /// of all on their lines.
    pub objects: Vec<(Outline, [f64; 4], usize)>,
    /// Sheets thinner than their skin depth, which let fields through.
    pub resistive: Vec<Resistive>,
}

/// A sheet that lets fields through: its E points along its line take its
/// conductance.
pub(super) struct Resistive {
    pub outline: Outline,
    /// (x0, z0, x1, z1).
    pub bounds: [f64; 4],
    /// Across x (0) or z (1), and where it lies along that axis, m.
    pub axis: usize,
    pub at: f64,
    /// Per square, S.
    pub conductance: f64,
}

impl Materials {
    /// The materials of `model` inside `extent` (x0, z0, x1, z1, m),
    /// sampled over `0..=duration` (s) and up to `max_frequency` (Hz).
    pub fn new(
        input: &SolverInput,
        model: &Model,
        extent: [f64; 4],
        duration: f64,
        max_frequency: f64,
    ) -> Result<Self, String> {
        let axes = [
            AxisMaterials::new(input, model, Axis::X)?,
            AxisMaterials::new(input, model, Axis::Y)?,
            AxisMaterials::new(input, model, Axis::Z)?,
        ];
        let index = |id| axes[0].index(id);
        let background = index(model.domain.background)?;
        let mut objects = Vec::with_capacity(model.geometry.len());
        for object in &model.geometry {
            let outline = object
                .outline(Dimension::Two)
                .ok_or_else(|| format!("object '{}' has no constant shape", object.name))?;
            let bounds = outline.bounds();
            let get = |point: &Point<f64>| [point.x.unwrap_or(0.0), point.z.unwrap_or(0.0)];
            let ([x0, z0], [x1, z1]) = (get(&bounds.min), get(&bounds.max));
            objects.push((outline, [x0, z0, x1, z1], index(object.material)?));
        }
        let mut resistive = Vec::new();
        for sheet in &model.sheets {
            let outline = sheet
                .outline(Dimension::Two)
                .ok_or_else(|| format!("sheet '{}' has no constant shape", sheet.name))?;
            let (axis, at) = sheet
                .plane()
                .filter(|(axis, _)| *axis != Axis::Y)
                .ok_or_else(|| format!("sheet '{}' is turned off the x and z axes", sheet.name))?;
            let bounds = outline.bounds();
            let get = |point: &Point<f64>| [point.x.unwrap_or(0.0), point.z.unwrap_or(0.0)];
            let ([x0, z0], [x1, z1]) = (get(&bounds.min), get(&bounds.max));
            let bounds = [x0, z0, x1, z1];
            let material = index(sheet.material)?;
            match sheet.conductance(axes[0].list[material].metal, max_frequency) {
                Some(conductance) => resistive.push(Resistive {
                    outline,
                    bounds,
                    axis: if axis == Axis::X { 0 } else { 1 },
                    at,
                    conductance,
                }),
                None => objects.push((outline, bounds, material)),
            }
        }
        let mut materials = Self {
            axes,
            media: Vec::new(),
            background,
            objects,
            resistive,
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

    /// Material `index` as the x axis sees it, for its name and kind.
    pub fn material(&self, index: usize) -> &Material {
        &self.axes[0].list[index]
    }

    /// The materials as `component` sees them.
    pub fn along(&self, component: Component) -> &AxisMaterials {
        use Component::*;
        match component {
            Ex | Hx => &self.axes[0],
            Ey | Hy => &self.axes[1],
            Ez | Hz => &self.axes[2],
        }
    }

    /// Whether `component`'s points in material `index` take the general
    /// update: its side of the material varies in time, is dispersive or
    /// (for E) is nonlinear. One that varies in space only is fixed.
    pub fn general(&self, component: Component, index: usize) -> bool {
        let material = &self.along(component).list[index];
        if material.pec {
            return false;
        }
        let in_time = |properties: [&Property; 2]| {
            material.time_varying && properties.iter().any(|p| p.is_varying())
        };
        if component.electric() {
            !material.electric.is_empty()
                || material.is_nonlinear()
                || in_time([&material.eps_r, &material.sigma])
        } else {
            !material.magnetic.is_empty() || in_time([&material.mu_r, &material.sigma_m])
        }
    }

    /// Whether `index` is the same along every axis, constant, linear and
    /// not dispersive: what a plane wave's 1D grid can step.
    pub fn plain(&self, index: usize) -> bool {
        let values = |material: &Material| {
            let constant = |property: &Property| match *property {
                Property::Constant(value) => Some(value),
                Property::Varying { .. } => None,
            };
            Some([
                constant(&material.eps_r)?,
                constant(&material.mu_r)?,
                constant(&material.sigma)?,
                constant(&material.sigma_m)?,
            ])
        };
        let first = &self.axes[0].list[index];
        first.electric.is_empty()
            && first.magnetic.is_empty()
            && !first.is_nonlinear()
            && values(first).is_some()
            && self
                .axes
                .iter()
                .all(|axis| values(&axis.list[index]) == values(first))
    }

    /// Positions inside each material for sampling it: a grid over each of
    /// its objects' boxes, and over `extent` for the background, kept where
    /// the material is what the point sees. A material whose objects are
    /// all hidden or thinner than the grid takes their boxes' centers.
    fn samples(&self, [x0, z0, x1, z1]: [f64; 4]) -> Vec<Vec<[f64; 3]>> {
        let count = self.axes[0].list.len();
        let mut samples = vec![Vec::new(); count];
        let mut fallback = vec![Vec::new(); count];
        let grid = |[a0, b0, a1, b1]: [f64; 4]| {
            let last = (SPACE_SAMPLES - 1) as f64;
            (0..SPACE_SAMPLES).flat_map(move |j| {
                (0..SPACE_SAMPLES).map(move |i| {
                    [
                        a0 + (a1 - a0) * i as f64 / last,
                        b0 + (b1 - b0) * j as f64 / last,
                    ]
                })
            })
        };
        let mut regions = vec![([x0, z0, x1, z1], self.background)];
        regions.extend(
            self.objects
                .iter()
                .map(|&(_, bounds, material)| (bounds, material)),
        );
        for ([a0, b0, a1, b1], material) in regions {
            let bounds = [a0.max(x0), b0.max(z0), a1.min(x1), b1.min(z1)];
            for [x, z] in grid(bounds) {
                if self.at(x, z) == material {
                    samples[material].push([x, 0.0, z]);
                }
            }
            fallback[material].push([(a0 + a1) / 2.0, 0.0, (b0 + b1) / 2.0]);
        }
        for (samples, fallback) in samples.iter_mut().zip(fallback) {
            if samples.is_empty() {
                *samples = fallback;
            }
        }
        samples
    }

    /// The material at (x, z): the last object there, else the background.
    pub fn at(&self, x: f64, z: f64) -> usize {
        let point = Point::xz(x, z);
        self.objects
            .iter()
            .rev()
            .find(|(outline, [x0, z0, x1, z1], _)| {
                x >= *x0 && x <= *x1 && z >= *z0 && z <= *z1 && outline.contains(&point)
            })
            .map_or(self.background, |&(_, _, material)| material)
    }

    /// Whether any object's box reaches into the rectangle.
    pub fn touched(&self, [x0, z0, x1, z1]: [f64; 4]) -> bool {
        self.objects
            .iter()
            .any(|(_, [a0, b0, a1, b1], _)| *a0 <= x1 && *a1 >= x0 && *b0 <= z1 && *b1 >= z0)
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
