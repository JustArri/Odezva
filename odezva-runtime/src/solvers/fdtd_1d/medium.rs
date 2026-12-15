//! Materials as the solver sees them.
//!
//! Each material's properties are constant or varying (an expression of
//! `$t` and `$x/$y/$z`). Before the run, varying ones are sampled over the
//! space the material fills and over the expected run time; the extremes
//! size the mesh and the time step ([`Medium`] holds them per material).

use crate::{
    data::{
        field::Quantity,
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
pub(super) const MU_0: f64 = 1.256_637_062_12e-6;
/// The speed of light in vacuum, m/s.
pub(super) const C_0: f64 = 299_792_458.0;
/// The vacuum permittivity, F/m.
pub(super) const EPS_0: f64 = 1.0 / (MU_0 * C_0 * C_0);

/// Points sampled across each region a material fills.
const SPACE_SAMPLES: usize = 33;
/// Times sampled over the expected run, for time-varying materials.
const TIME_SAMPLES: usize = 201;
/// Frequencies sampled up to the highest one, for the dispersive index.
const FREQUENCY_SAMPLES: usize = 64;

/// The constant summary of a material that sizes the grid: the smallest
/// permittivity and permeability (for stability), reference conductivities,
/// and the largest refractive index (for the mesh).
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
    /// The largest |n| over space, time and the band.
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
pub(super) enum Property {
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

/// A dispersion term with angular frequencies, rad/s.
#[derive(Debug, Clone, Copy)]
pub(super) enum Term {
    /// Δ / (1 + jωτ).
    Debye { delta: f64, tau: f64 },
    /// Δ ω₀² / (ω₀² − ω² + jωγ).
    Lorentz { delta: f64, omega: f64, gamma: f64 },
    /// −ωₚ² / (ω² − jωγ).
    Drude { omega: f64, gamma: f64 },
}

impl Term {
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
        }
    }

    /// The highest natural frequency the term adds, rad/s, in a medium of
    /// relative permittivity `relative`: it limits the time step.
    pub fn natural_frequency(&self, relative: f64) -> f64 {
        match *self {
            Term::Debye { .. } => 0.0,
            Term::Lorentz { delta, omega, .. } => omega * ((relative + delta) / relative).sqrt(),
            Term::Drude { omega, .. } => omega / relative.sqrt(),
        }
    }
}

pub(super) struct Material {
    pub name: String,
    pub pec: bool,
    pub eps_r: Property,
    pub mu_r: Property,
    pub sigma: Property,
    pub sigma_m: Property,
    pub electric: Vec<Term>,
    pub magnetic: Vec<Term>,
    /// Whether a property depends on `$t`.
    pub time_varying: bool,
}

impl Material {
    /// Needs the general update on the electric (node) side.
    pub fn general_electric(&self) -> bool {
        !self.pec
            && (self.eps_r.is_varying() || self.sigma.is_varying() || !self.electric.is_empty())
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
pub(super) struct Materials {
    pub list: Vec<Material>,
    pub ids: HashMap<MaterialId, usize>,
    /// The varying property expressions, in runtime output order.
    pub expressions: Vec<ExpressionId>,
    /// Project length units per meter, for `$z`.
    pub length_scale: f64,
    /// Project time units per second, for `$t`.
    pub time_scale: f64,
}

impl Materials {
    pub fn new(input: &SolverInput, model: &Model) -> Result<Self, String> {
        let units = input.project.units();
        let definitions = &input.project.definition().materials();
        let mut expressions: Vec<ExpressionId> = Vec::new();
        let mut list = Vec::new();
        let mut ids = HashMap::new();
        for material in &model.materials {
            ids.insert(material.id, list.len());
            let MaterialKind::Normal(normal) = &material.kind else {
                list.push(Material {
                    name: material.name.clone(),
                    pec: true,
                    eps_r: Property::Constant(1.0),
                    mu_r: Property::Constant(1.0),
                    sigma: Property::Constant(0.0),
                    sigma_m: Property::Constant(0.0),
                    electric: Vec::new(),
                    magnetic: Vec::new(),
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
                epsilon_r,
                mu_r,
                sigma,
                sigma_m,
                electric_dispersion,
                magnetic_dispersion,
                loss_tangent,
                magnetic_loss_tangent,
            } = normal;
            let mut eps_r = property(epsilon_r, &defined.epsilon_r, Quantity::Dimensionless)?;
            let mut mu_r = property(mu_r, &defined.mu_r, Quantity::Dimensionless)?;
            let sigma = property(sigma, &defined.sigma, Quantity::Conductivity)?;
            let sigma_m = property(sigma_m, &defined.sigma_m, Quantity::MagneticConductivity)?;
            let terms = |terms: &[DispersionTerm<ExpressionValue>]| {
                terms
                    .iter()
                    .map(|term| term_of(term, &material.name))
                    .collect::<Result<Vec<_>, String>>()
            };
            let mut electric = terms(electric_dispersion)?;
            let mut magnetic = terms(magnetic_dispersion)?;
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
                    delta: term.delta,
                    tau: term.relaxation_time,
                }));
            }
            list.push(Material {
                name: material.name.clone(),
                pec: false,
                eps_r,
                mu_r,
                sigma,
                sigma_m,
                electric,
                magnetic,
                time_varying,
            });
        }
        Ok(Self {
            list,
            ids,
            expressions,
            length_scale: 1.0 / units.si_factor(Quantity::Length),
            time_scale: 1.0 / units.si_factor(Quantity::Time),
        })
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
        positions: impl IntoIterator<Item = f64>,
    ) -> Result<Option<ExpressionRuntime>, String> {
        if self.expressions.is_empty() {
            return Ok(None);
        }
        let coordinates: Vec<Coordinate> = positions
            .into_iter()
            .map(|z| Coordinate::new(0.0, 0.0, z * self.length_scale))
            .collect();
        input
            .runtime(self.expressions.iter().copied(), coordinates)
            .map(Some)
            .map_err(|error| format!("material expressions: {error}"))
    }

    /// Evaluates a runtime at `time`, s.
    pub fn evaluate(&self, runtime: &mut ExpressionRuntime, time: f64) -> Result<(), String> {
        runtime
            .evaluate_all(time * self.time_scale)
            .map_err(|error| format!("evaluating a material failed: {error}"))
    }

    /// Whether any material changes in time.
    pub fn time_varying(&self) -> bool {
        self.list.iter().any(|material| material.time_varying)
    }

    /// Samples each material over `regions` (m, per material index) and
    /// `0..=duration` (s), checks the value ranges and summarizes it as a
    /// [`Medium`].
    pub fn media(
        &self,
        input: &SolverInput,
        regions: &[Vec<(f64, f64)>],
        duration: f64,
        max_frequency: f64,
    ) -> Result<Vec<Medium>, String> {
        // One runtime over every material's sample points.
        let mut points = Vec::new();
        let mut ranges = Vec::new();
        for intervals in regions {
            let start = points.len();
            for &(a, b) in intervals {
                points.extend(
                    (0..SPACE_SAMPLES).map(|n| a + (b - a) * n as f64 / (SPACE_SAMPLES - 1) as f64),
                );
            }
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
                    let at = || format!("at z = {:.6e} m, t = {time:.6e} s", points[point]);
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
                    max_index: max_index(material, &extremes, max_frequency),
                    natural: natural(&material.electric, extremes.eps_min)
                        + natural(&material.magnetic, extremes.mu_min),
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
}

impl Default for Extremes {
    fn default() -> Self {
        Self {
            eps_min: f64::INFINITY,
            eps_max: 0.0,
            mu_min: f64::INFINITY,
            mu_max: 0.0,
            sigma: None,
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

/// The largest |n| = |√(ε μ)| over the band, with dispersion, for the
/// largest sampled ε_r and μ_r.
fn max_index(material: &Material, extremes: &Extremes, max_frequency: f64) -> f64 {
    let static_index = (extremes.eps_max * extremes.mu_max).sqrt();
    if material.electric.is_empty() && material.magnetic.is_empty() {
        return static_index;
    }
    (1..=FREQUENCY_SAMPLES)
        .map(|n| {
            let w = 2.0 * PI * max_frequency * n as f64 / FREQUENCY_SAMPLES as f64;
            let sum = |relative: f64, terms: &[Term]| {
                terms
                    .iter()
                    .fold(Complex::new(relative, 0.0), |sum, term| sum + term.chi(w))
            };
            let product = sum(extremes.eps_max, &material.electric)
                * sum(extremes.mu_max, &material.magnetic);
            product.abs().sqrt()
        })
        .fold(static_index, f64::max)
}

fn term_of(term: &DispersionTerm<ExpressionValue>, material: &str) -> Result<Term, String> {
    let value = |value: &ExpressionValue| {
        value
            .constant()
            .ok_or_else(|| format!("material '{material}' has a dispersion term without a value"))
    };
    let angular = |value: f64| 2.0 * PI * value;
    Ok(match term {
        DispersionTerm::Debye {
            delta,
            relaxation_time,
        } => Term::Debye {
            delta: value(delta)?,
            tau: value(relaxation_time)?,
        },
        DispersionTerm::Lorentz {
            delta,
            resonance_frequency,
            damping,
        } => Term::Lorentz {
            delta: value(delta)?,
            omega: angular(value(resonance_frequency)?),
            gamma: angular(value(damping)?),
        },
        DispersionTerm::Drude {
            plasma_frequency,
            collision_frequency,
        } => Term::Drude {
            omega: angular(value(plasma_frequency)?),
            gamma: angular(value(collision_frequency)?),
        },
    })
}
