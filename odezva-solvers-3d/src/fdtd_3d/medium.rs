//! Materials as the 3D FDTD sees them, and which one fills each point.
//!
//! They are the shared FDTD's, read once per axis: a component along x
//! takes ε_xx (or μ_xx), one along y ε_yy, one along z ε_zz, which differ
//! only for anisotropic materials. Phase 1 steps constant, linear,
//! non-dispersive materials and perfect conductors.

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
use odezva_fdtd::medium::{Materials as AxisMaterials, Property};

/// A material's constant values along one axis: ε and μ (absolute) and
/// the conductivities.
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
    /// Per material, its values along x, y and z.
    pub values: Vec<[Values; 3]>,
    pub names: Vec<String>,
    /// Each material summarized for the mesh and the time step.
    pub media: Vec<Medium>,
    pub background: usize,
    /// Objects in the tree's order, the last in front: outline, its box
    /// (x0, y0, z0, x1, y1, z1) and its material.
    pub objects: Vec<(Outline, [f64; 6], usize)>,
}

impl Materials {
    /// The materials of `model` inside `extent` (x0, y0, z0, x1, y1, z1,
    /// m), up to `max_frequency` (Hz).
    pub fn new(
        input: &SolverInput,
        model: &Model,
        extent: [f64; 6],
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
                let unsupported = |what: &str| {
                    Err(format!(
                        "material '{}' {what}, which the 3D FDTD does not step yet",
                        material.name
                    ))
                };
                if material.metal.is_some() {
                    return unsupported("is a lossy metal");
                }
                if !material.electric.is_empty() || !material.magnetic.is_empty() {
                    return unsupported("is dispersive");
                }
                if material.is_nonlinear() {
                    return unsupported("is nonlinear");
                }
                let constant = |property: &Property| match *property {
                    Property::Constant(value) => Ok(value),
                    Property::Varying { .. } => Err(format!(
                        "material '{}' varies in space or time, which the 3D FDTD does not step yet",
                        material.name
                    )),
                };
                Ok(Values {
                    eps: constant(&material.eps_r)? * EPS_0,
                    mu: constant(&material.mu_r)? * MU_0,
                    sigma: constant(&material.sigma)?,
                    sigma_m: constant(&material.sigma_m)?,
                    pec: material.pec,
                })
            };
            values.push([along(&axes[0])?, along(&axes[1])?, along(&axes[2])?]);
        }
        let index = |id| axes[0].index(id);
        let background = index(model.domain.background)?;
        let mut objects = Vec::with_capacity(model.geometry.len());
        for object in &model.geometry {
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
        // Constant materials need one sample each: inside one of their
        // objects, or the extent's middle for the background.
        let mut samples = vec![Vec::new(); count];
        let middle = |b: [f64; 6]| {
            [
                (b[0] + b[3]) / 2.0,
                (b[1] + b[4]) / 2.0,
                (b[2] + b[5]) / 2.0,
            ]
        };
        samples[background].push(middle(extent));
        for (_, bounds, material) in &objects {
            samples[*material].push(middle(*bounds));
        }
        for samples in &mut samples {
            if samples.is_empty() {
                samples.push(middle(extent));
            }
        }
        let mut media: Option<Vec<Medium>> = None;
        for axis in &axes {
            let sampled = axis.media(input, &samples, 0.0, max_frequency)?;
            media = Some(match media {
                None => sampled,
                Some(slowest) => slowest.into_iter().zip(sampled).map(slower).collect(),
            });
        }
        Ok(Self {
            values,
            names,
            media: media.unwrap_or_default(),
            background,
            objects,
        })
    }

    /// The material at (x, y, z): the last object there, else the
    /// background.
    pub fn at(&self, [x, y, z]: [f64; 3]) -> usize {
        let point = Point {
            x: Some(x),
            y: Some(y),
            z: Some(z),
        };
        self.objects
            .iter()
            .rev()
            .find(|(outline, b, _)| {
                x >= b[0]
                    && x <= b[3]
                    && y >= b[1]
                    && y <= b[4]
                    && z >= b[2]
                    && z <= b[5]
                    && outline.contains(&point)
            })
            .map_or(self.background, |&(_, _, material)| material)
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
