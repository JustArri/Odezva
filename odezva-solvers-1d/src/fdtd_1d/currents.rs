//! Impressed current densities: J(z) s(t) along a direction over a region.
//!
//! Each node carries the current of its dual cell inside the region,
//! K = ∫ J dz (A/m), which enters Ampère's law beside the curl of H. The
//! region's ends are mesh breakpoints, so the end nodes take half cells.

use super::grid::Grid;
use crate::{
    data::{
        excitation::{ExcitationCopy, ExcitationKind},
        field::Quantity,
        model::Model,
    },
    expressions::{
        engine::ExpressionValue,
        runtime::{Coordinate, RuntimeValues},
    },
    jobs::solver::SolverInput,
};

/// One current density's drive.
pub(super) struct Density {
    pub id: ExcitationCopy,
    pub name: String,
    /// Radians from +x towards +y.
    pub angle: f64,
    /// Its region along z, m.
    pub start: f64,
    pub end: f64,
    /// Per node it reaches, K at the signal's peak, A/m.
    pub nodes: Vec<(usize, f64)>,
    /// Σ |K|, A/m: what the run's current is measured in.
    pub total: f64,
}

#[derive(Default)]
pub(super) struct Densities {
    pub list: Vec<Density>,
}

impl Densities {
    pub fn new(model: &Model) -> Result<Self, String> {
        let mut list = Vec::new();
        for excitation in &model.excitations {
            let ExcitationKind::CurrentDensity {
                region,
                polarization,
                ..
            } = &excitation.kind
            else {
                continue;
            };
            let constant = |value: Option<&ExpressionValue>, what: &str| {
                value.and_then(ExpressionValue::constant).ok_or_else(|| {
                    format!(
                        "current density '{}' has no constant {what}",
                        excitation.name
                    )
                })
            };
            list.push(Density {
                id: excitation.source(),
                name: excitation.name.clone(),
                angle: constant(Some(&polarization.angle), "polarization")?,
                start: constant(region.min.z.as_ref(), "start")?,
                end: constant(region.max.z.as_ref(), "end")?,
                nodes: Vec::new(),
                total: 0.0,
            });
        }
        Ok(Self { list })
    }

    /// The regions' ends, m, for the mesh.
    pub fn positions(&self) -> Vec<f64> {
        self.list
            .iter()
            .flat_map(|density| [density.start, density.end])
            .collect()
    }

    pub fn index(&self, id: ExcitationCopy) -> Option<usize> {
        self.list.iter().position(|density| density.id == id)
    }

    /// Finds each node's share of each region and samples the density in
    /// the middle of it.
    pub fn attach(
        &mut self,
        input: &SolverInput,
        model: &Model,
        grid: &Grid,
    ) -> Result<(), String> {
        let units = input.project.units();
        let length_scale = 1.0 / units.si_factor(Quantity::Length);
        let definitions = input.project.definition().excitations();
        for density in &mut self.list {
            let excitation = model
                .excitations
                .iter()
                .find(|excitation| excitation.source() == density.id)
                .ok_or("a current density left the model")?;
            let ExcitationKind::CurrentDensity { density: value, .. } = &excitation.kind else {
                return Err(format!("excitation '{}' changed its kind", density.name));
            };
            let mut spans = Vec::new();
            for i in grid.first..=grid.last {
                let low = if i > 0 {
                    grid.x[i] - grid.h[i - 1] / 2.0
                } else {
                    grid.x[i]
                };
                let high = if i < grid.h.len() {
                    grid.x[i] + grid.h[i] / 2.0
                } else {
                    grid.x[i]
                };
                let (low, high) = (low.max(density.start), high.min(density.end));
                if high > low {
                    spans.push((i, (low + high) / 2.0, high - low));
                }
            }
            if spans.is_empty() {
                return Err(format!(
                    "current density '{}' reaches no node of the mesh",
                    density.name
                ));
            }
            let values: Vec<f64> = match value {
                ExpressionValue::Varying { .. } => {
                    let defined = definitions
                        .get(density.id.excitation)
                        .ok_or("a current density is not in the project")?;
                    let ExcitationKind::CurrentDensity { density: field, .. } = defined.kind()
                    else {
                        return Err(format!("excitation '{}' changed its kind", density.name));
                    };
                    let mut runtime = input
                        .runtime(
                            [field.expression_id()],
                            spans
                                .iter()
                                .map(|&(_, z, _)| Coordinate::new(0.0, 0.0, z * length_scale)),
                        )
                        .map_err(|error| format!("current density '{}': {error}", density.name))?;
                    runtime.evaluate_space().map_err(|error| {
                        format!("evaluating current density '{}': {error}", density.name)
                    })?;
                    match runtime.output(0).and_then(|output| output.values) {
                        Some(RuntimeValues::Uniform(value)) => vec![value; spans.len()],
                        Some(RuntimeValues::PerCoordinate(values)) => values.to_vec(),
                        None => {
                            return Err(format!("current density '{}' has no value", density.name));
                        }
                    }
                }
                value => vec![
                    value.constant().ok_or_else(|| {
                        format!("current density '{}' has no value", density.name)
                    })?;
                    spans.len()
                ],
            };
            if let Some(bad) = values.iter().find(|value| !value.is_finite()) {
                return Err(format!(
                    "current density '{}' evaluates to {bad} A/m²",
                    density.name
                ));
            }
            density.nodes = spans
                .iter()
                .zip(&values)
                .map(|(&(i, _, length), &value)| (i, value * length))
                .collect();
            density.total = density.nodes.iter().map(|(_, k)| k.abs()).sum();
        }
        Ok(())
    }
}
