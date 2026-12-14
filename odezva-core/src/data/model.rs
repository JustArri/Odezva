//! The model computed from a project definition on request.
//!
//! Edits to a project only mark its model dirty; [`Model::build`] runs when the
//! user (or a script) asks for an update. Materials, colouring and the mesh will
//! join the layers here.

use crate::{
    Real,
    data::geometry::one_d::CompiledGeometry1D,
    expressions::engine::{Engine, ExpressionErrorKind, ExpressionValue},
};
use serde::{Deserialize, Serialize};

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    /// Increases with every build of a project's model.
    pub revision: u64,
    /// Layers in id order.
    pub layers: Vec<ModelLayer>,
    /// Problems that make the model unusable for a solver run.
    pub issues: Vec<ModelIssue>,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelLayer {
    pub id: usize,
    pub start: ExpressionValue,
    pub end: ExpressionValue,
}

/// A problem that makes the model unusable for a solver run.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelIssue {
    /// The entity the issue concerns.
    pub target: IssueTarget,
    /// The entity's field the issue concerns, if one: `start`, `end`, …
    pub field: Option<String>,
    pub code: IssueCode,
    pub message: String,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IssueTarget {
    Layer { id: usize },
}

/// Machine-readable kind of a [`ModelIssue`].
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueCode {
    /// A field depends on an application variable it may not use.
    VariableNotAllowed,
    /// A field has no value: a syntax error, unknown parameter, cycle,
    /// numerical error or similar.
    Unevaluable,
    /// An interval's start is not below its end.
    InvalidInterval,
    /// Two objects occupy the same space.
    Overlap,
}

impl Model {
    pub fn is_valid(&self) -> bool {
        self.issues.is_empty()
    }

    pub(crate) fn build(revision: u64, geometry: &CompiledGeometry1D, engine: &Engine) -> Self {
        let mut layers: Vec<_> = geometry
            .layers()
            .into_iter()
            .map(|(&id, layer)| {
                let values = layer.values(engine);
                ModelLayer {
                    id,
                    start: values.start,
                    end: values.end,
                }
            })
            .collect();
        layers.sort_unstable_by_key(|layer| layer.id);

        let mut issues = Vec::new();
        let mut bounded: Vec<(usize, Real, Real)> = Vec::new();

        for layer in &layers {
            let target = IssueTarget::Layer { id: layer.id };
            let mut bound = |field: &str, value: &ExpressionValue| {
                let (code, message) = match value {
                    ExpressionValue::Value { value } => return Some(*value),
                    ExpressionValue::Error {
                        error: ExpressionErrorKind::VariableNotAllowed,
                        message,
                    } => (IssueCode::VariableNotAllowed, message.clone()),
                    ExpressionValue::Error { message, .. } => {
                        (IssueCode::Unevaluable, format!("{field}: {message}"))
                    }
                    ExpressionValue::Unevaluated => (
                        IssueCode::Unevaluable,
                        format!("{field} could not be evaluated"),
                    ),
                    // Fields apply their variable rules, so a layer bound
                    // never reports a varying value.
                    ExpressionValue::Varying { .. } => (
                        IssueCode::VariableNotAllowed,
                        format!("{field} must be constant"),
                    ),
                };
                issues.push(ModelIssue {
                    target,
                    field: Some(field.to_owned()),
                    code,
                    message,
                });
                None
            };

            let (Some(start), Some(end)) = (bound("start", &layer.start), bound("end", &layer.end))
            else {
                continue;
            };

            if start >= end {
                issues.push(ModelIssue {
                    target,
                    field: None,
                    code: IssueCode::InvalidInterval,
                    message: format!("layer start {start} is not below its end {end}"),
                });
                continue;
            }

            bounded.push((layer.id, start, end));
        }

        bounded.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        for pair in bounded.windows(2) {
            let ((left, _, left_end), (right, right_start, _)) = (pair[0], pair[1]);
            if right_start < left_end {
                issues.push(ModelIssue {
                    target: IssueTarget::Layer { id: right },
                    field: None,
                    code: IssueCode::Overlap,
                    message: format!("layer {right} overlaps layer {left}"),
                });
            }
        }

        Self {
            revision,
            layers,
            issues,
        }
    }
}
