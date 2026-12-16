//! Materials as the 2D FDTD sees them, and which one fills each point.
//!
//! Phase 1 takes constant, isotropic, non-dispersive materials and perfect
//! conductors; the others are refused by the solver's capabilities, and
//! again here for a project that slips past them.

use crate::data::{
    domain::Dimension,
    geometry::Point,
    material::{MaterialId, MaterialKind},
    model::Model,
    shapes::Outline,
};

/// The vacuum permeability, H/m.
pub(super) const MU_0: f64 = 1.256_637_062_12e-6;
/// The speed of light in vacuum, m/s.
pub(super) const C_0: f64 = 299_792_458.0;
/// The vacuum permittivity, F/m.
pub(super) const EPS_0: f64 = 1.0 / (MU_0 * C_0 * C_0);

/// One material's constant properties, SI.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Medium {
    pub name: String,
    /// F/m.
    pub eps: f64,
    /// H/m.
    pub mu: f64,
    /// S/m.
    pub sigma: f64,
    /// Ω/m.
    pub sigma_m: f64,
    /// A perfect electric conductor: E = 0 inside.
    pub pec: bool,
}

impl Medium {
    /// The refractive index, which sizes cells; a conductor sizes none.
    pub fn index(&self) -> f64 {
        if self.pec {
            0.0
        } else {
            (self.eps * self.mu / (EPS_0 * MU_0)).sqrt()
        }
    }

    pub fn speed(&self) -> f64 {
        1.0 / (self.eps * self.mu).sqrt()
    }
}

/// The materials of a model and the objects that place them.
pub(super) struct Materials {
    /// In the model's order.
    pub list: Vec<Medium>,
    pub background: usize,
    /// Objects in the tree's order, the last in front: outline, its box
    /// (x0, z0, x1, z1) and its material.
    pub objects: Vec<(Outline, [f64; 4], usize)>,
}

impl Materials {
    pub fn new(model: &Model) -> Result<Self, String> {
        let constant =
            |value: &crate::expressions::engine::ExpressionValue, name: &str, what: &str| {
                value.constant().ok_or_else(|| {
                    format!(
                        "material '{name}' has a {what} that varies, which the 2D FDTD does not \
                     support yet"
                    )
                })
            };
        let mut list = Vec::with_capacity(model.materials.len());
        for material in &model.materials {
            let name = material.name.clone();
            let medium = match &material.kind {
                MaterialKind::Pec => Medium {
                    name,
                    eps: EPS_0,
                    mu: MU_0,
                    sigma: 0.0,
                    sigma_m: 0.0,
                    pec: true,
                },
                MaterialKind::LossyMetal(_) => {
                    return Err(format!(
                        "material '{name}' is a lossy metal, which the 2D FDTD does not support \
                         yet"
                    ));
                }
                MaterialKind::Normal(normal) => {
                    let unsupported = [
                        (!normal.electric_dispersion.is_empty(), "dispersion terms"),
                        (!normal.magnetic_dispersion.is_empty(), "dispersion terms"),
                        (normal.loss_tangent.is_some(), "a loss tangent"),
                        (normal.magnetic_loss_tangent.is_some(), "a loss tangent"),
                        (normal.dispersion_table.is_some(), "a dispersion table"),
                        (
                            normal.magnetic_dispersion_table.is_some(),
                            "a dispersion table",
                        ),
                        (normal.anisotropy.is_some(), "anisotropy"),
                        (normal.nonlinear.is_some(), "a nonlinear response"),
                    ];
                    if let Some((_, what)) = unsupported.iter().find(|(has, _)| *has) {
                        return Err(format!(
                            "material '{name}' has {what}, which the 2D FDTD does not support yet"
                        ));
                    }
                    let eps_r = constant(&normal.epsilon_r, &name, "permittivity")?;
                    let mu_r = constant(&normal.mu_r, &name, "permeability")?;
                    let sigma = constant(&normal.sigma, &name, "conductivity")?;
                    let sigma_m = constant(&normal.sigma_m, &name, "magnetic conductivity")?;
                    if !(eps_r > 0.0 && mu_r > 0.0 && sigma >= 0.0 && sigma_m >= 0.0) {
                        return Err(format!(
                            "material '{name}' needs a positive permittivity and permeability \
                             and conductivities of at least 0"
                        ));
                    }
                    Medium {
                        name,
                        eps: eps_r * EPS_0,
                        mu: mu_r * MU_0,
                        sigma,
                        sigma_m,
                        pec: false,
                    }
                }
            };
            list.push(medium);
        }
        let index = |id: MaterialId| {
            model
                .materials
                .iter()
                .position(|material| material.id == id)
                .ok_or_else(|| format!("material {} is not in the model", id.0))
        };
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
        Ok(Self {
            list,
            background,
            objects,
        })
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
