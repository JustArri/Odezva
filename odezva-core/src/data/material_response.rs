//! A material's response: its relative permittivity and permeability over
//! frequency, as solvers run them, beside what the user asked for. Loss
//! tangents show their Debye fit against the Djordjevic–Sarkar model and
//! the requested ε_r and tan δ. See `book/src/design/dispersion-plots.md`.

use crate::{
    Real,
    api_error::ErrorCode,
    data::{
        field::field_values,
        material::{
            DispersionTable, DispersionTerm, MaterialId, MaterialKind, NormalMaterial,
            loss_tangent::{self, LossTangent},
        },
        project::Project,
    },
    expressions::engine::ExpressionValue,
    jobs::results::Complex,
};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

/// Points unless asked for others.
pub const POINTS: usize = 201;
/// The most points a response may have.
pub const MAX_POINTS: usize = 2000;

const EPSILON_0: Real = 8.854_187_818_8e-12;
const MU_0: Real = 1.256_637_061_27e-6;

/// What a client asks of a response, as a query.
#[cfg_attr(feature = "openapi", derive(utoipa::IntoParams))]
#[cfg_attr(feature = "openapi", into_params(parameter_in = Query))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ResponseQuery {
    /// Lowest frequency, in the project's frequency unit; by default the
    /// frequencies of interest's start, or f₀/100 of a loss tangent.
    pub start: Option<Real>,
    /// Highest frequency, likewise; by default the frequencies of
    /// interest's end, or 100 f₀ of a loss tangent.
    pub end: Option<Real>,
    /// Points, 2 to 2000; 201 by default. Each loss tangent's frequency
    /// and each dispersion table's within the range are added.
    pub points: Option<usize>,
    /// `log` or `linear`; `log` by default when the range spans a decade or
    /// more.
    #[cfg_attr(feature = "openapi", param(inline))]
    pub spacing: Option<Spacing>,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Spacing {
    Linear,
    Log,
}

/// ε_r or μ_r.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Property {
    EpsilonR,
    MuR,
}

/// A value the user gave at one frequency, which the response should meet.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Target {
    pub property: Property,
    /// Hz.
    pub frequency: Real,
    /// The real part asked for.
    pub real: Real,
    pub tan_delta: Real,
}

/// A dispersion table as given, beside its fit.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableResponse {
    pub property: Property,
    /// Hz, the table's.
    pub frequencies: Vec<Real>,
    /// The table's values with σ (or σ_m) added, as the response has it.
    pub values: Vec<Complex>,
    /// The fit's order and weighted RMS error; absent when it failed.
    pub order: Option<usize>,
    pub error: Option<Real>,
    pub error_limit: Real,
}

/// A material's relative permittivity and permeability over frequency, in
/// the e^{jωt} convention (ε = ε′ − jε″), conductivities included.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialResponse {
    pub material: MaterialId,
    /// Hz, increasing.
    pub frequencies: Vec<Real>,
    /// What solvers run: ε∞ with the dispersion terms or the loss tangent's
    /// Debye fit, and σ. Absent when a property varies or is invalid; the
    /// warnings say why.
    pub epsilon_r: Option<Vec<Complex>>,
    /// The same for μ_r and σ_m.
    pub mu_r: Option<Vec<Complex>>,
    /// The Djordjevic–Sarkar model a loss tangent's fit stands for, σ
    /// included; absent without a loss tangent.
    pub epsilon_r_model: Option<Vec<Complex>>,
    /// The same for a magnetic loss tangent.
    pub mu_r_model: Option<Vec<Complex>>,
    /// The loss tangents' values as given.
    pub targets: Vec<Target>,
    /// The dispersion tables as given; the response runs their fits.
    #[serde(default)]
    pub tables: Vec<TableResponse>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ResponseError {
    #[error("no material {0}")]
    NotFound(MaterialId),
    #[error("a perfect conductor or lossy metal has no bulk permittivity or permeability")]
    Pec,
    #[error("the range must be finite and increasing, from above 0")]
    Range,
    #[error("a response has 2 to {MAX_POINTS} points")]
    Points,
}

impl ResponseError {
    pub fn code(&self) -> ErrorCode {
        match self {
            ResponseError::NotFound(_) => ErrorCode::NotFound,
            ResponseError::Pec => ErrorCode::Unsupported,
            ResponseError::Range | ResponseError::Points => ErrorCode::InvalidRequest,
        }
    }
}

/// The response of material `id` as the project now defines it, edits not
/// yet in the model included.
pub fn material_response(
    project: &Project,
    id: MaterialId,
    query: &ResponseQuery,
) -> Result<MaterialResponse, ResponseError> {
    let definition = project.definition();
    let material = definition
        .materials
        .get(id)
        .ok_or(ResponseError::NotFound(id))?;
    let units = project.units();
    let kind = field_values(material.kind(), &definition.expressions, |quantity| {
        units.si_factor(quantity)
    });
    let MaterialKind::Normal(normal) = kind else {
        return Err(ResponseError::Pec);
    };
    let sides = [Side::electric(&normal), Side::magnetic(&normal)];
    let targets: Vec<Target> = sides.iter().filter_map(Side::target).collect();

    let scale = units.si_factor(crate::data::field::Quantity::Frequency);
    let interest = project.frequencies_of_interest();
    let fallback = || {
        targets
            .first()
            .map(|target| (target.frequency / 100.0, target.frequency * 100.0))
            .or_else(|| {
                let points = sides.iter().find_map(|side| side.table)?.points.as_slice();
                Some((points.first()?.frequency, points.last()?.frequency))
                    .filter(|(start, end)| start < end)
            })
    };
    let interest = match (
        interest.start.value.constant(),
        interest.end.value.constant(),
    ) {
        (Some(start), Some(end)) if start < end => Some((start * scale, end * scale)),
        _ => None,
    }
    .or_else(fallback);
    let start = query
        .start
        .map(|start| start * scale)
        .or(interest.map(|range| range.0));
    let end = query
        .end
        .map(|end| end * scale)
        .or(interest.map(|range| range.1));
    let (Some(start), Some(end)) = (start, end) else {
        return Err(ResponseError::Range);
    };
    let tables: Vec<TableResponse> = sides.iter().filter_map(Side::table_response).collect();
    let given: Vec<Real> = targets
        .iter()
        .map(|target| target.frequency)
        .chain(
            tables
                .iter()
                .flat_map(|table| table.frequencies.iter().copied()),
        )
        .collect();
    let frequencies = grid(start, end, query, &given)?;

    let mut warnings = Vec::new();
    let mut curves = sides
        .iter()
        .map(|side| side.curves(&frequencies, &mut warnings));
    let (epsilon_r, epsilon_r_model) = curves.next().unwrap_or_default();
    let (mu_r, mu_r_model) = curves.next().unwrap_or_default();
    Ok(MaterialResponse {
        material: id,
        frequencies,
        epsilon_r,
        mu_r,
        epsilon_r_model,
        mu_r_model,
        targets,
        tables,
        warnings,
    })
}

/// `points` frequencies from `start` to `end` (Hz), with the given values'
/// frequencies within them.
fn grid(
    start: Real,
    end: Real,
    query: &ResponseQuery,
    given: &[Real],
) -> Result<Vec<Real>, ResponseError> {
    let points = query.points.unwrap_or(POINTS);
    if !(2..=MAX_POINTS).contains(&points) {
        return Err(ResponseError::Points);
    }
    let spacing = query
        .spacing
        .unwrap_or(if start > 0.0 && end >= 10.0 * start {
            Spacing::Log
        } else {
            Spacing::Linear
        });
    let valid = start.is_finite() && end.is_finite() && start > 0.0 && end > start;
    if !valid {
        return Err(ResponseError::Range);
    }
    let last = (points - 1) as Real;
    let mut frequencies: Vec<Real> = (0..points)
        .map(|n| {
            let x = n as Real / last;
            match spacing {
                Spacing::Linear => start + (end - start) * x,
                Spacing::Log => start * (end / start).powf(x),
            }
        })
        .collect();
    frequencies.extend(given.iter().filter(|f| (start..=end).contains(*f)));
    frequencies.sort_by(Real::total_cmp);
    frequencies.dedup_by(|a, b| (*a - *b).abs() <= 1e-12 * b.abs());
    Ok(frequencies)
}

/// ε with σ, the electric terms and loss tangent, or μ with the magnetic.
struct Side<'a> {
    property: Property,
    name: &'static str,
    relative: &'a ExpressionValue,
    conductivity: &'a ExpressionValue,
    /// ε₀ or μ₀.
    vacuum: Real,
    terms: &'a [DispersionTerm<ExpressionValue>],
    loss: Option<&'a LossTangent<ExpressionValue>>,
    table: Option<&'a DispersionTable>,
}

impl<'a> Side<'a> {
    fn electric(normal: &'a NormalMaterial<ExpressionValue>) -> Self {
        Side {
            property: Property::EpsilonR,
            name: "epsilon_r",
            relative: &normal.epsilon_r,
            conductivity: &normal.sigma,
            vacuum: EPSILON_0,
            terms: &normal.electric_dispersion,
            loss: normal.loss_tangent.as_ref(),
            table: normal.dispersion_table.as_ref(),
        }
    }

    fn magnetic(normal: &'a NormalMaterial<ExpressionValue>) -> Self {
        Side {
            property: Property::MuR,
            name: "mu_r",
            relative: &normal.mu_r,
            conductivity: &normal.sigma_m,
            vacuum: MU_0,
            terms: &normal.magnetic_dispersion,
            loss: normal.magnetic_loss_tangent.as_ref(),
            table: normal.magnetic_dispersion_table.as_ref(),
        }
    }

    /// −jσ/(ωε₀) at `frequency`, or nothing when σ varies.
    fn conduction(&self, frequency: Real) -> Option<Complex> {
        let conductivity = self.conductivity.constant()?;
        Some(Complex::new(
            0.0,
            -conductivity / (2.0 * PI * frequency * self.vacuum),
        ))
    }

    fn table_response(&self) -> Option<TableResponse> {
        let table = self.table?;
        let fit = table.fit().ok();
        Some(TableResponse {
            property: self.property,
            frequencies: table.points.iter().map(|point| point.frequency).collect(),
            values: table
                .points
                .iter()
                .map(|point| point.value() + self.conduction(point.frequency).unwrap_or_default())
                .collect(),
            order: fit.as_ref().map(|fit| fit.order),
            error: fit.as_ref().map(|fit| fit.error),
            error_limit: table.error_limit,
        })
    }

    /// The loss tangent's relative value, tan δ and frequency (Hz).
    fn loss_values(&self) -> Option<(Real, Real, Real)> {
        let loss = self.loss?;
        Some((
            self.relative.constant()?,
            loss.tan_delta.constant()?,
            loss.frequency.constant()?,
        ))
    }

    fn target(&self) -> Option<Target> {
        let (real, tan_delta, frequency) = self.loss_values()?;
        Some(Target {
            property: self.property,
            frequency,
            real,
            tan_delta,
        })
    }

    /// The response solvers run and, with a loss tangent, the model it
    /// stands for.
    #[allow(clippy::type_complexity)]
    fn curves(
        &self,
        frequencies: &[Real],
        warnings: &mut Vec<String>,
    ) -> (Option<Vec<Complex>>, Option<Vec<Complex>>) {
        let name = self.name;
        if let Some(table) = self.table {
            let Some(conductivity) = self.conductivity.constant() else {
                warnings.push(format!(
                    "the conductivity beside {name} varies or has no value, so {name} has no \
                     single response"
                ));
                return (None, None);
            };
            let conduction = |frequency: Real| {
                Complex::new(0.0, -conductivity / (2.0 * PI * frequency * self.vacuum))
            };
            return match table.fit() {
                Ok(fit) => {
                    if fit.error > table.error_limit {
                        warnings.push(format!(
                            "{name}'s dispersion table is fitted to {:.3e}, above its limit \
                             {:.3e}, with the maximum order {}",
                            fit.error, table.error_limit, table.max_order
                        ));
                    }
                    let run = frequencies
                        .iter()
                        .map(|&f| fit.at(f) + conduction(f))
                        .collect();
                    (Some(run), None)
                }
                Err(error) => {
                    warnings.push(format!("{name}'s dispersion table: {error}"));
                    (None, None)
                }
            };
        }
        let Some(relative) = self.relative.constant() else {
            warnings.push(format!(
                "{name} varies or has no value, so it has no single response"
            ));
            return (None, None);
        };
        let Some(conductivity) = self.conductivity.constant() else {
            warnings.push(format!(
                "the conductivity beside {name} varies or has no value, so {name} has no \
                 single response"
            ));
            return (None, None);
        };
        // −jσ/(ωε₀).
        let conduction = |frequency: Real| {
            Complex::new(0.0, -conductivity / (2.0 * PI * frequency * self.vacuum))
        };

        if self.loss.is_some() {
            let Some((real, tan_delta, frequency)) = self.loss_values() else {
                warnings.push(format!(
                    "{name}'s loss tangent has a field that varies or has no value"
                ));
                return (None, None);
            };
            let Some(fit) = loss_tangent::fit(real, tan_delta, frequency) else {
                warnings.push(format!(
                    "{name}'s loss tangent is too large for its model (tan δ near 0.22 or above)"
                ));
                return (None, None);
            };
            let run = frequencies
                .iter()
                .map(|&f| fit.at(f) + conduction(f))
                .collect();
            let model = frequencies
                .iter()
                .map(|&f| {
                    loss_tangent::exact(real, tan_delta, frequency, f).unwrap_or_default()
                        + conduction(f)
                })
                .collect();
            return (Some(run), Some(model));
        }

        let mut susceptibilities = Vec::with_capacity(self.terms.len());
        for term in self.terms {
            match Susceptibility::new(term) {
                Some(term) => susceptibilities.push(term),
                None => {
                    warnings.push(format!(
                        "one of {name}'s dispersion terms varies or has no value, so {name} \
                         has no single response"
                    ));
                    return (None, None);
                }
            }
        }
        let run = frequencies
            .iter()
            .map(|&f| {
                susceptibilities
                    .iter()
                    .fold(Complex::new(relative, 0.0) + conduction(f), |sum, term| {
                        sum + term.at(f)
                    })
            })
            .collect();
        (Some(run), None)
    }
}

/// A dispersion term with its values, SI.
enum Susceptibility {
    Debye { delta: Real, tau: Real },
    Lorentz { delta: Real, f0: Real, gamma: Real },
    Drude { fp: Real, nu: Real },
}

impl Susceptibility {
    fn new(term: &DispersionTerm<ExpressionValue>) -> Option<Self> {
        Some(match term {
            DispersionTerm::Debye {
                delta,
                relaxation_time,
            } => Susceptibility::Debye {
                delta: delta.constant()?,
                tau: relaxation_time.constant()?,
            },
            DispersionTerm::Lorentz {
                delta,
                resonance_frequency,
                damping,
            } => Susceptibility::Lorentz {
                delta: delta.constant()?,
                f0: resonance_frequency.constant()?,
                gamma: damping.constant()?,
            },
            DispersionTerm::Drude {
                plasma_frequency,
                collision_frequency,
            } => Susceptibility::Drude {
                fp: plasma_frequency.constant()?,
                nu: collision_frequency.constant()?,
            },
        })
    }

    /// χ(f) as `book/src/project/materials.md` gives it.
    fn at(&self, f: Real) -> Complex {
        match *self {
            Susceptibility::Debye { delta, tau } => {
                Complex::new(delta, 0.0) / Complex::new(1.0, 2.0 * PI * f * tau)
            }
            Susceptibility::Lorentz { delta, f0, gamma } => {
                Complex::new(delta * f0 * f0, 0.0) / Complex::new(f0 * f0 - f * f, f * gamma)
            }
            Susceptibility::Drude { fp, nu } => {
                Complex::new(-fp * fp, 0.0) / Complex::new(f * f, -f * nu)
            }
        }
    }
}

#[cfg(test)]
mod tests;
