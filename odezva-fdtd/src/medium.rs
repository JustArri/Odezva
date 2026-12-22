//! Materials as the solver sees them.
//!
//! Each material's properties are constant or varying (an expression of
//! `$t` and `$x/$y/$z`). Before the run, varying ones are sampled over the
//! space the material fills and over the expected run time; the extremes
//! size the mesh and the time step ([`Medium`] holds them per material).
//!
//! Positions are (x, y, z) in meters, whatever the grid: a 1D solver puts
//! its points on z.

use crate::{
    data::{
        domain::Dimension,
        field::Quantity,
        geometry::Axis,
        material::{DispersionTerm, MaterialId, MaterialKind, NormalMaterial},
        model::Model,
    },
    expressions::{
        ExpressionId,
        engine::ExpressionValue,
        runtime::{Coordinate, ExpressionRuntime, RuntimeValues},
    },
    jobs::{results::Complex, solver::SolverInput},
};
use std::{collections::HashMap, f64::consts::PI};

/// The vacuum permeability, H/m.
pub const MU_0: f64 = 1.256_637_062_12e-6;
/// The speed of light in vacuum, m/s.
pub const C_0: f64 = 299_792_458.0;
/// The vacuum permittivity, F/m.
pub const EPS_0: f64 = 1.0 / (MU_0 * C_0 * C_0);

/// Points a solver samples across each interval a material fills, per axis.
pub const SPACE_SAMPLES: usize = 33;
/// Times sampled over the expected run, for time-varying materials.
const TIME_SAMPLES: usize = 201;
/// Frequencies sampled up to the highest one, for the dispersive index.
const FREQUENCY_SAMPLES: usize = 64;

/// The constant summary of a material that sizes the grid: the smallest
/// permittivity and permeability (for stability), reference conductivities,
/// and the largest refractive index (for the mesh).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Medium {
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
    /// Lossy metal, a conductor too, whose faces carry its surface
    /// impedance.
    pub metal: bool,
    /// The largest (f / f_max)·|n(f)| over space, time and the band: the
    /// band's top frequency divided by it is the shortest wavelength.
    pub max_index: f64,
    /// The square of the highest natural frequency dispersion adds, rad²/s²:
    /// it limits the time step.
    pub natural: f64,
    /// The material's index in [`Materials::list`].
    pub material: usize,
}

impl Medium {
    /// The phase speed for the reference values, m/s.
    pub fn speed(&self) -> f64 {
        if self.pec {
            C_0
        } else {
            1.0 / (self.eps * self.mu).sqrt()
        }
    }

    /// The speed that sizes cells: that of the largest index.
    pub fn mesh_speed(&self) -> f64 {
        C_0 / self.max_index
    }

    /// The wave impedance for the reference values, Ω.
    pub fn eta(&self) -> f64 {
        (self.mu / self.eps).sqrt()
    }
}

/// A property: a constant in SI, or a runtime output times its SI factor.
#[derive(Debug, Clone, Copy)]
pub enum Property {
    Constant(f64),
    Varying { output: usize, scale: f64 },
}

impl Property {
    pub fn value(&self, runtime: Option<&ExpressionRuntime>, point: usize) -> f64 {
        match *self {
            Property::Constant(value) => value,
            Property::Varying { output, scale } => {
                let runtime = runtime.expect("varying properties have a runtime");
                match runtime.output(output).and_then(|output| output.values) {
                    Some(RuntimeValues::Uniform(value)) => value * scale,
                    Some(RuntimeValues::PerCoordinate(values)) => values[point] * scale,
                    None => f64::NAN,
                }
            }
        }
    }

    pub fn is_varying(&self) -> bool {
        matches!(self, Property::Varying { .. })
    }

    /// Whether a conductivity can be other than zero.
    pub fn is_lossy(&self) -> bool {
        match *self {
            Property::Constant(value) => value != 0.0,
            Property::Varying { .. } => true,
        }
    }
}

/// A dispersion term with angular frequencies, rad/s: its values, or with
/// [`Property`] values that may vary.
#[derive(Debug, Clone, Copy)]
pub enum Term<P = f64> {
    /// Δ / (1 + jωτ).
    Debye { delta: P, tau: P },
    /// Δ ω₀² / (ω₀² − ω² + jωγ).
    Lorentz { delta: P, omega: P, gamma: P },
    /// −ωₚ² / (ω² − jωγ).
    Drude { omega: P, gamma: P },
    /// A fitted pole pair, rad/s: r/(jω − p) + r*/(jω − p*), Im p > 0.
    Pole { pole: (P, P), residue: (P, P) },
}

impl Term<Property> {
    /// The values at runtime coordinate `point`.
    pub fn at(&self, runtime: Option<&ExpressionRuntime>, point: usize) -> Term {
        let value = |property: &Property| property.value(runtime, point);
        match self {
            Term::Debye { delta, tau } => Term::Debye {
                delta: value(delta),
                tau: value(tau),
            },
            Term::Lorentz {
                delta,
                omega,
                gamma,
            } => Term::Lorentz {
                delta: value(delta),
                omega: value(omega),
                gamma: value(gamma),
            },
            Term::Drude { omega, gamma } => Term::Drude {
                omega: value(omega),
                gamma: value(gamma),
            },
            Term::Pole { pole, residue } => Term::Pole {
                pole: (value(&pole.0), value(&pole.1)),
                residue: (value(&residue.0), value(&residue.1)),
            },
        }
    }

    pub fn is_varying(&self) -> bool {
        match self {
            Term::Debye { delta, tau } => delta.is_varying() || tau.is_varying(),
            Term::Lorentz {
                delta,
                omega,
                gamma,
            } => delta.is_varying() || omega.is_varying() || gamma.is_varying(),
            Term::Drude { omega, gamma } => omega.is_varying() || gamma.is_varying(),
            Term::Pole { pole, residue } => [pole.0, pole.1, residue.0, residue.1]
                .iter()
                .any(Property::is_varying),
        }
    }
}

impl Term {
    /// Why these values cannot run, if they cannot.
    pub fn invalid(&self) -> Option<String> {
        let positive = |name: &str, value: f64| {
            (value.is_nan() || value <= 0.0 || value.is_infinite())
                .then(|| format!("{name} of {value}, not positive"))
        };
        let non_negative = |name: &str, value: f64| {
            (value.is_nan() || value < 0.0 || value.is_infinite())
                .then(|| format!("{name} of {value}, negative"))
        };
        let finite = |value: f64| (!value.is_finite()).then(|| format!("a Δ of {value}"));
        match *self {
            Term::Debye { delta, tau } => {
                finite(delta).or_else(|| positive("a relaxation time", tau))
            }
            Term::Lorentz {
                delta,
                omega,
                gamma,
            } => finite(delta)
                .or_else(|| positive("a resonance frequency", omega))
                .or_else(|| non_negative("a damping", gamma)),
            Term::Drude { omega, gamma } => non_negative("a plasma frequency", omega)
                .or_else(|| non_negative("a collision frequency", gamma)),
            Term::Pole { pole, residue } => positive("a pole's damping", -pole.0)
                .or_else(|| positive("a pole's frequency", pole.1))
                .or_else(|| finite(residue.0))
                .or_else(|| finite(residue.1)),
        }
    }

    /// The relative susceptibility at angular frequency `w`.
    pub fn chi(&self, w: f64) -> Complex {
        let one = Complex::new(1.0, 0.0);
        match *self {
            Term::Debye { delta, tau } => Complex::new(delta, 0.0) / Complex::new(1.0, w * tau),
            Term::Lorentz {
                delta,
                omega,
                gamma,
            } => {
                Complex::new(delta * omega * omega, 0.0)
                    / Complex::new(omega * omega - w * w, w * gamma)
            }
            Term::Drude { omega, gamma } => {
                one * 0.0 - Complex::new(omega * omega, 0.0) / Complex::new(w * w, -w * gamma)
            }
            Term::Pole { pole, residue } => {
                let (s, p, r) = (
                    Complex::new(0.0, w),
                    Complex::new(pole.0, pole.1),
                    Complex::new(residue.0, residue.1),
                );
                r / (s - p) + r.conj() / (s - p.conj())
            }
        }
    }

    /// The highest natural frequency the term adds, rad/s, in a medium of
    /// relative permittivity `relative`: it limits the time step.
    pub fn natural_frequency(&self, relative: f64) -> f64 {
        match *self {
            // Stepped implicitly, as a Debye term is: no limit.
            Term::Debye { .. } | Term::Pole { .. } => 0.0,
            Term::Lorentz { delta, omega, .. } => {
                omega * ((relative + delta) / relative).max(0.0).sqrt()
            }
            Term::Drude { omega, .. } => omega / relative.sqrt(),
        }
    }
}

pub struct Material {
    pub name: String,
    pub pec: bool,
    /// Lossy metal's σ (S/m) and μ_r; it is `pec` inside.
    pub metal: Option<(f64, f64)>,
    /// χ⁽²⁾ (m/V) and χ⁽³⁾ (m²/V²), zero when linear.
    pub nonlinear: (f64, f64),
    pub eps_r: Property,
    pub mu_r: Property,
    pub sigma: Property,
    pub sigma_m: Property,
    pub electric: Vec<Term<Property>>,
    pub magnetic: Vec<Term<Property>>,
    /// A magnetized ferrite's gyrotropy, on top of `mu_r`.
    pub ferrite: Option<Gyrotropy>,
    /// Whether a property depends on `$t`.
    pub time_varying: bool,
}

/// A saturated ferrite's magnetization m, A/m, across its bias b:
/// dm/dt = b × (ω₀ m − ω_m h + α dm/dt), the Polder tensor's motion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gyrotropy {
    /// b, of length 1.
    pub bias: [f64; 3],
    /// ω₀, rad/s.
    pub larmor: f64,
    /// ω_m, rad/s.
    pub magnetization: f64,
    /// α.
    pub damping: f64,
}

impl Gyrotropy {
    /// The relative permeabilities of the two circular polarizations
    /// about the bias, μ_r + ω_m / (ω₀ + jωα ∓ ω), at `w` (rad/s), with
    /// at least `damping`.
    pub fn circular(&self, mu_r: f64, w: f64, damping: f64) -> [Complex; 2] {
        let omega = Complex::new(self.larmor, w * self.damping.max(damping));
        [-w, w].map(|sign| {
            Complex::new(mu_r, 0.0)
                + Complex::new(self.magnetization, 0.0) / (omega + Complex::new(sign, 0.0))
        })
    }
}

impl Material {
    /// Needs the general update on the electric (node) side.
    pub fn general_electric(&self) -> bool {
        !self.pec
            && (self.eps_r.is_varying()
                || self.sigma.is_varying()
                || !self.electric.is_empty()
                || self.is_nonlinear())
    }

    pub fn is_nonlinear(&self) -> bool {
        self.nonlinear != (0.0, 0.0)
    }

    /// Whether it carries a conduction current, and whether it is
    /// dispersive, on the electric side.
    pub fn electric_losses(&self) -> (bool, bool) {
        (
            !self.pec && self.sigma.is_lossy(),
            !self.pec && !self.electric.is_empty(),
        )
    }

    /// The same on the magnetic side.
    pub fn magnetic_losses(&self) -> (bool, bool) {
        (
            !self.pec && self.sigma_m.is_lossy(),
            !self.pec && !self.magnetic.is_empty(),
        )
    }

    /// Needs the general update on the magnetic (cell) side.
    pub fn general_magnetic(&self) -> bool {
        !self.pec
            && (self.mu_r.is_varying() || self.sigma_m.is_varying() || !self.magnetic.is_empty())
    }
}

/// Every material the model uses, and the expressions of their varying
/// properties.
pub struct Materials {
    pub list: Vec<Material>,
    pub ids: HashMap<MaterialId, usize>,
    /// The varying property expressions, in runtime output order.
    pub expressions: Vec<ExpressionId>,
    /// Project length units per meter, for `$z`.
    pub length_scale: f64,
    /// Project time units per second, for `$t`.
    pub time_scale: f64,
    /// The model lies in the x–z plane: positions name x as well as z.
    pub planar: bool,
}

impl Materials {
    /// The materials as a field with E along `e` sees them: x or y, which
    /// differ only for anisotropic materials.
    pub fn new(input: &SolverInput, model: &Model, e: Axis) -> Result<Self, String> {
        let units = input.project.units();
        let definitions = &input.project.definition().materials();
        let mut expressions: Vec<ExpressionId> = Vec::new();
        let mut list = Vec::new();
        let mut ids = HashMap::new();
        for material in &model.materials {
            ids.insert(material.id, list.len());
            let MaterialKind::Normal(normal) = &material.kind else {
                let metal = match &material.kind {
                    MaterialKind::LossyMetal(metal) => Some((
                        metal
                            .sigma
                            .constant()
                            .ok_or("a lossy metal's σ must be constant")?,
                        metal
                            .mu_r
                            .constant()
                            .ok_or("a lossy metal's μ_r must be constant")?,
                    )),
                    _ => None,
                };
                list.push(Material {
                    name: material.name.clone(),
                    pec: true,
                    metal,
                    nonlinear: (0.0, 0.0),
                    eps_r: Property::Constant(1.0),
                    mu_r: Property::Constant(1.0),
                    sigma: Property::Constant(0.0),
                    sigma_m: Property::Constant(0.0),
                    electric: Vec::new(),
                    magnetic: Vec::new(),
                    ferrite: None,
                    time_varying: false,
                });
                continue;
            };
            let Some(MaterialKind::Normal(defined)) =
                definitions.get(material.id).map(|m| m.kind())
            else {
                return Err(format!("material '{}' changed kind", material.name));
            };
            let mut time_varying = false;
            let mut property = |value: &ExpressionValue,
                                field: &crate::data::field::ExprField,
                                quantity: Quantity| {
                match value {
                    ExpressionValue::Varying { variables, .. } => {
                        time_varying |= variables.time;
                        let id = field.expression_id();
                        let output = match expressions.iter().position(|&known| known == id) {
                            Some(output) => output,
                            None => {
                                expressions.push(id);
                                expressions.len() - 1
                            }
                        };
                        Ok(Property::Varying {
                            output,
                            scale: units.si_factor(quantity),
                        })
                    }
                    value => value.constant().map(Property::Constant).ok_or_else(|| {
                        format!(
                            "material '{}' has a property without a value",
                            material.name
                        )
                    }),
                }
            };
            let NormalMaterial {
                electric_dispersion,
                magnetic_dispersion,
                loss_tangent,
                magnetic_loss_tangent,
                dispersion_table,
                magnetic_dispersion_table,
                ..
            } = normal;
            let (value, field) = (normal.along(e), defined.along(e));
            let mut eps_r = property(value.epsilon_r, field.epsilon_r, Quantity::Dimensionless)?;
            let mut mu_r = property(value.mu_r, field.mu_r, Quantity::Dimensionless)?;
            let sigma = property(value.sigma, field.sigma, Quantity::Conductivity)?;
            let sigma_m = property(value.sigma_m, field.sigma_m, Quantity::MagneticConductivity)?;
            let mut electric = Vec::new();
            let mut magnetic = Vec::new();
            for (terms, defined, list) in [
                (
                    electric_dispersion,
                    &defined.electric_dispersion,
                    &mut electric,
                ),
                (
                    magnetic_dispersion,
                    &defined.magnetic_dispersion,
                    &mut magnetic,
                ),
            ] {
                if terms.len() != defined.len() {
                    return Err(format!("material '{}' changed its terms", material.name));
                }
                for (term, fields) in terms.iter().zip(defined) {
                    // Frequencies run angular.
                    let angular = |property| match property {
                        Property::Constant(value) => Property::Constant(2.0 * PI * value),
                        Property::Varying { output, scale } => Property::Varying {
                            output,
                            scale: 2.0 * PI * scale,
                        },
                    };
                    let term = match (term, fields) {
                        (
                            DispersionTerm::Debye {
                                delta,
                                relaxation_time,
                            },
                            DispersionTerm::Debye {
                                delta: delta_field,
                                relaxation_time: tau_field,
                            },
                        ) => Term::Debye {
                            delta: property(delta, delta_field, Quantity::Dimensionless)?,
                            tau: property(relaxation_time, tau_field, Quantity::Time)?,
                        },
                        (
                            DispersionTerm::Lorentz {
                                delta,
                                resonance_frequency,
                                damping,
                            },
                            DispersionTerm::Lorentz {
                                delta: delta_field,
                                resonance_frequency: omega_field,
                                damping: gamma_field,
                            },
                        ) => Term::Lorentz {
                            delta: property(delta, delta_field, Quantity::Dimensionless)?,
                            omega: property(resonance_frequency, omega_field, Quantity::Frequency)
                                .map(angular)?,
                            gamma: property(damping, gamma_field, Quantity::Frequency)
                                .map(angular)?,
                        },
                        (
                            DispersionTerm::Drude {
                                plasma_frequency,
                                collision_frequency,
                            },
                            DispersionTerm::Drude {
                                plasma_frequency: omega_field,
                                collision_frequency: gamma_field,
                            },
                        ) => Term::Drude {
                            omega: property(plasma_frequency, omega_field, Quantity::Frequency)
                                .map(angular)?,
                            gamma: property(collision_frequency, gamma_field, Quantity::Frequency)
                                .map(angular)?,
                        },
                        _ => {
                            return Err(format!("material '{}' changed its terms", material.name));
                        }
                    };
                    list.push(term);
                }
            }
            // A loss tangent runs as the value at infinite frequency and the
            // model's Debye terms.
            for (loss, fit, relative, list) in [
                (
                    loss_tangent,
                    &material.loss_tangent_fit,
                    &mut eps_r,
                    &mut electric,
                ),
                (
                    magnetic_loss_tangent,
                    &material.magnetic_loss_tangent_fit,
                    &mut mu_r,
                    &mut magnetic,
                ),
            ] {
                if loss.is_none() {
                    continue;
                }
                let fit = fit.as_ref().ok_or_else(|| {
                    format!(
                        "material '{}' has a loss tangent without Debye terms",
                        material.name
                    )
                })?;
                *relative = Property::Constant(fit.infinite);
                list.extend(fit.terms.iter().map(|term| Term::Debye {
                    delta: Property::Constant(term.delta),
                    tau: Property::Constant(term.relaxation_time),
                }));
            }
            // A dispersion table runs as its fit: ε∞, a Debye term per real
            // pole, r/(jω − p) = (−r/p)/(1 + jω(−1/p)), and the pairs.
            for (table, fit, relative, list) in [
                (
                    dispersion_table,
                    &material.dispersion_table_fit,
                    &mut eps_r,
                    &mut electric,
                ),
                (
                    magnetic_dispersion_table,
                    &material.magnetic_dispersion_table_fit,
                    &mut mu_r,
                    &mut magnetic,
                ),
            ] {
                if table.is_none() {
                    continue;
                }
                let fit = fit.as_ref().ok_or_else(|| {
                    format!(
                        "material '{}' has a dispersion table without a fit",
                        material.name
                    )
                })?;
                *relative = Property::Constant(fit.infinite);
                list.extend(fit.poles.iter().map(|pole| {
                    let (p, r) = (pole.pole, pole.residue);
                    if p.im == 0.0 {
                        Term::Debye {
                            delta: Property::Constant(-r.re / p.re),
                            tau: Property::Constant(-1.0 / p.re),
                        }
                    } else {
                        Term::Pole {
                            pole: (Property::Constant(p.re), Property::Constant(p.im)),
                            residue: (Property::Constant(r.re), Property::Constant(r.im)),
                        }
                    }
                }));
            }
            let constant = |value: &Option<ExpressionValue>| match value {
                None => Ok(0.0),
                Some(value) => value.constant().ok_or_else(|| {
                    format!(
                        "material '{}' has a nonlinear susceptibility without a constant value",
                        material.name
                    )
                }),
            };
            let nonlinear = match &normal.nonlinear {
                Some(terms) => (constant(&terms.chi2)?, constant(&terms.chi3)?),
                None => (0.0, 0.0),
            };
            let ferrite = match &normal.ferrite {
                None => None,
                Some(ferrite) => {
                    let value = |value: &ExpressionValue| {
                        value.constant().ok_or_else(|| {
                            format!(
                                "ferrite '{}' has a value that is not constant",
                                material.name
                            )
                        })
                    };
                    let bias = [
                        value(&ferrite.bias.x)?,
                        value(&ferrite.bias.y)?,
                        value(&ferrite.bias.z)?,
                    ];
                    let length = bias.iter().map(|b| b * b).sum::<f64>().sqrt();
                    if length.is_nan() || length <= 0.0 {
                        return Err(format!("ferrite '{}' has no bias direction", material.name));
                    }
                    Some(Gyrotropy {
                        bias: bias.map(|b| b / length),
                        larmor: 2.0 * PI * value(&ferrite.larmor_frequency)?,
                        magnetization: 2.0 * PI * value(&ferrite.magnetization_frequency)?,
                        damping: match &ferrite.damping {
                            Some(damping) => value(damping)?,
                            None => 0.0,
                        },
                    })
                }
            };
            list.push(Material {
                name: material.name.clone(),
                pec: false,
                metal: None,
                nonlinear,
                eps_r,
                mu_r,
                sigma,
                sigma_m,
                electric,
                magnetic,
                ferrite,
                time_varying,
            });
        }
        Ok(Self {
            list,
            ids,
            expressions,
            length_scale: 1.0 / units.si_factor(Quantity::Length),
            time_scale: 1.0 / units.si_factor(Quantity::Time),
            planar: model.domain.dimension == Dimension::Two,
        })
    }

    /// Where a position (m) is, for messages: z alone in 1D.
    pub fn place(&self, [x, _, z]: [f64; 3]) -> String {
        if self.planar {
            format!("at x = {x:.6e} m, z = {z:.6e} m")
        } else {
            format!("at z = {z:.6e} m")
        }
    }

    pub fn index(&self, id: MaterialId) -> Result<usize, String> {
        self.ids
            .get(&id)
            .copied()
            .ok_or_else(|| format!("material {id} is not in the model"))
    }

    /// A runtime of the varying properties at `positions` (m), if any.
    pub fn runtime(
        &self,
        input: &SolverInput,
        positions: impl IntoIterator<Item = [f64; 3]>,
    ) -> Result<Option<ExpressionRuntime>, String> {
        if self.expressions.is_empty() {
            return Ok(None);
        }
        let scale = self.length_scale;
        let coordinates: Vec<Coordinate> = positions
            .into_iter()
            .map(|[x, y, z]| Coordinate::new(x * scale, y * scale, z * scale))
            .collect();
        input
            .runtime(self.expressions.iter().copied(), coordinates)
            .map(Some)
            .map_err(|error| format!("material expressions: {error}"))
    }

    /// Evaluates a runtime at `time`, s. What depends on space alone is
    /// evaluated on the first call only.
    pub fn evaluate(&self, runtime: &mut ExpressionRuntime, time: f64) -> Result<(), String> {
        runtime
            .evaluate_time_space(time * self.time_scale)
            .map_err(|error| format!("evaluating a material failed: {error}"))
    }

    /// Whether any material changes in time.
    pub fn time_varying(&self) -> bool {
        self.list.iter().any(|material| material.time_varying)
    }

    /// Samples each material at `samples` (positions in m, per material
    /// index) and over `0..=duration` (s), checks the value ranges and
    /// summarizes it as a [`Medium`].
    pub fn media(
        &self,
        input: &SolverInput,
        samples: &[Vec<[f64; 3]>],
        duration: f64,
        max_frequency: f64,
    ) -> Result<Vec<Medium>, String> {
        // One runtime over every material's sample points.
        let mut points = Vec::new();
        let mut ranges = Vec::new();
        for positions in samples {
            let start = points.len();
            points.extend_from_slice(positions);
            ranges.push(start..points.len());
        }
        let mut runtime = self.runtime(input, points.iter().copied())?;
        let times: Vec<f64> = if self.time_varying() {
            (0..TIME_SAMPLES)
                .map(|n| duration * n as f64 / (TIME_SAMPLES - 1) as f64)
                .collect()
        } else {
            vec![0.0]
        };

        let mut extremes = vec![Extremes::default(); self.list.len()];
        for (index, &time) in times.iter().enumerate() {
            if let Some(runtime) = &mut runtime {
                self.evaluate(runtime, time)?;
            }
            for ((material, range), extremes) in self.list.iter().zip(&ranges).zip(&mut extremes) {
                if material.pec {
                    continue;
                }
                for point in range.clone() {
                    let value = |property: &Property| property.value(runtime.as_ref(), point);
                    let (eps_r, mu_r) = (value(&material.eps_r), value(&material.mu_r));
                    let (sigma, sigma_m) = (value(&material.sigma), value(&material.sigma_m));
                    let at = || format!("{}, t = {time:.6e} s", self.place(points[point]));
                    if !(eps_r > 0.0 && mu_r > 0.0) {
                        return Err(format!(
                            "material '{}' has ε_r = {eps_r} and μ_r = {mu_r} {}; both must be positive",
                            material.name,
                            at()
                        ));
                    }
                    if !(sigma >= 0.0 && sigma_m >= 0.0) {
                        return Err(format!(
                            "material '{}' has σ = {sigma} and σ_m = {sigma_m} {}; neither may be negative",
                            material.name,
                            at()
                        ));
                    }
                    extremes.add(eps_r, mu_r);
                    let terms = |terms: &[Term<Property>]| {
                        terms
                            .iter()
                            .map(|term| {
                                let term = term.at(runtime.as_ref(), point);
                                match term.invalid() {
                                    Some(why) => Err(format!(
                                        "material '{}' has a dispersion term with {why} {}",
                                        material.name,
                                        at()
                                    )),
                                    None => Ok(term),
                                }
                            })
                            .collect::<Result<Vec<_>, String>>()
                    };
                    let (electric, magnetic) =
                        (terms(&material.electric)?, terms(&material.magnetic)?);
                    extremes.natural = extremes
                        .natural
                        .max(natural(&electric, eps_r) + natural(&magnetic, mu_r));
                    extremes.index = extremes.index.max(max_index(
                        &electric,
                        &magnetic,
                        eps_r,
                        mu_r,
                        max_frequency,
                    ));
                    if let Some(ferrite) = &material.ferrite {
                        extremes.index =
                            extremes
                                .index
                                .max(ferrite_index(ferrite, eps_r, mu_r, max_frequency));
                    }
                    if index == 0 && extremes.sigma.is_none() {
                        extremes.sigma = Some((sigma, sigma_m));
                    }
                }
            }
        }

        Ok(self
            .list
            .iter()
            .zip(extremes)
            .enumerate()
            .map(|(index, (material, extremes))| {
                if material.pec {
                    return Medium {
                        eps: EPS_0,
                        mu: MU_0,
                        sigma: 0.0,
                        sigma_m: 0.0,
                        pec: true,
                        metal: material.metal.is_some(),
                        max_index: 1.0,
                        natural: 0.0,
                        material: index,
                    };
                }
                let (sigma, sigma_m) = extremes.sigma.unwrap_or_default();
                Medium {
                    eps: EPS_0 * extremes.eps_min,
                    mu: MU_0 * extremes.mu_min,
                    sigma,
                    sigma_m,
                    pec: false,
                    metal: false,
                    max_index: extremes.index,
                    natural: extremes.natural,
                    material: index,
                }
            })
            .collect())
    }
}

#[derive(Debug, Clone, Copy)]
struct Extremes {
    eps_min: f64,
    eps_max: f64,
    mu_min: f64,
    mu_max: f64,
    sigma: Option<(f64, f64)>,
    /// The largest sum of squared natural frequencies, (rad/s)².
    natural: f64,
    /// The largest (f / f_max)·|n(f)| over the band.
    index: f64,
}

impl Default for Extremes {
    fn default() -> Self {
        Self {
            eps_min: f64::INFINITY,
            eps_max: 0.0,
            mu_min: f64::INFINITY,
            mu_max: 0.0,
            sigma: None,
            natural: 0.0,
            index: 0.0,
        }
    }
}

impl Extremes {
    fn add(&mut self, eps_r: f64, mu_r: f64) {
        self.eps_min = self.eps_min.min(eps_r);
        self.eps_max = self.eps_max.max(eps_r);
        self.mu_min = self.mu_min.min(mu_r);
        self.mu_max = self.mu_max.max(mu_r);
    }
}

fn natural(terms: &[Term], relative: f64) -> f64 {
    terms
        .iter()
        .map(|term| term.natural_frequency(relative).powi(2))
        .sum()
}

/// The index a ferrite's cells take, as [`max_index`] for its circular
/// polarizations' permeabilities, damped by at least [`MESH_DAMPING`] so
/// that a band across its resonance does not ask for cells without end.
fn ferrite_index(ferrite: &Gyrotropy, eps_r: f64, mu_r: f64, max_frequency: f64) -> f64 {
    (1..=FREQUENCY_SAMPLES)
        .map(|n| {
            let fraction = n as f64 / FREQUENCY_SAMPLES as f64;
            let w = 2.0 * PI * max_frequency * fraction;
            ferrite
                .circular(mu_r, w, MESH_DAMPING)
                .iter()
                .map(|mu| fraction * (mu.abs() * eps_r).sqrt())
                .fold(0.0, f64::max)
        })
        .fold((eps_r * mu_r).sqrt(), f64::max)
}

/// The least damping a ferrite's permeability takes for its cells.
const MESH_DAMPING: f64 = 0.05;

/// The index that sizes cells at one sample: the largest (f / f_max)·|n(f)|
/// over the band, with dispersion, so that the shortest wavelength (or
/// decay length) c / (f |n|) anywhere in the band gets its cells. A plasma
/// has a large |n| far below its plasma frequency, but its fields there
/// vary no faster than at the band's top.
fn max_index(
    electric: &[Term],
    magnetic: &[Term],
    eps_r: f64,
    mu_r: f64,
    max_frequency: f64,
) -> f64 {
    let static_index = (eps_r * mu_r).sqrt();
    if electric.is_empty() && magnetic.is_empty() {
        return static_index;
    }
    (1..=FREQUENCY_SAMPLES)
        .map(|n| {
            let fraction = n as f64 / FREQUENCY_SAMPLES as f64;
            let w = 2.0 * PI * max_frequency * fraction;
            let sum = |relative: f64, terms: &[Term]| {
                terms
                    .iter()
                    .fold(Complex::new(relative, 0.0), |sum, term| sum + term.chi(w))
            };
            fraction * (sum(eps_r, electric) * sum(mu_r, magnetic)).abs().sqrt()
        })
        .fold(static_index, f64::max)
}
