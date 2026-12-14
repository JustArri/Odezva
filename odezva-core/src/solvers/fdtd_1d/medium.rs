//! Constant material properties in SI units.

use crate::{
    data::{
        material::{MaterialId, MaterialKind},
        model::Model,
    },
    expressions::engine::ExpressionValue,
};
use std::collections::HashMap;

/// The vacuum permeability, H/m.
pub(super) const MU_0: f64 = 1.256_637_062_12e-6;
/// The speed of light in vacuum, m/s.
pub(super) const C_0: f64 = 299_792_458.0;
/// The vacuum permittivity, F/m.
pub(super) const EPS_0: f64 = 1.0 / (MU_0 * C_0 * C_0);

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Medium {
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
    pub const VACUUM: Medium = Medium {
        eps: EPS_0,
        mu: MU_0,
        sigma: 0.0,
        sigma_m: 0.0,
        pec: false,
    };

    /// The speed of light in it, m/s; that of vacuum for a conductor, whose
    /// cells are sized as in vacuum.
    pub fn speed(&self) -> f64 {
        if self.pec {
            C_0
        } else {
            1.0 / (self.eps * self.mu).sqrt()
        }
    }

    /// The wave impedance, Ω.
    pub fn eta(&self) -> f64 {
        (self.mu / self.eps).sqrt()
    }
}

/// The medium of every material in the model. Varying properties and
/// dispersion come with the next solver step; until then they are an error.
pub(super) fn media(model: &Model) -> Result<HashMap<MaterialId, Medium>, String> {
    let mut media = HashMap::new();
    for material in &model.materials {
        let medium = match &material.kind {
            MaterialKind::Pec => Medium {
                pec: true,
                ..Medium::VACUUM
            },
            MaterialKind::Normal(normal) => {
                if !normal.electric_dispersion.is_empty() || !normal.magnetic_dispersion.is_empty()
                {
                    return Err(format!(
                        "dispersive materials are not supported yet ('{}')",
                        material.name
                    ));
                }
                let constant = |name: &str, value: &ExpressionValue| {
                    value.constant().ok_or_else(|| {
                        format!(
                            "varying materials are not supported yet ('{}' {name})",
                            material.name
                        )
                    })
                };
                Medium {
                    eps: EPS_0 * constant("epsilon_r", &normal.epsilon_r)?,
                    mu: MU_0 * constant("mu_r", &normal.mu_r)?,
                    sigma: constant("sigma", &normal.sigma)?,
                    sigma_m: constant("sigma_m", &normal.sigma_m)?,
                    pec: false,
                }
            }
        };
        media.insert(material.id, medium);
    }
    Ok(media)
}
