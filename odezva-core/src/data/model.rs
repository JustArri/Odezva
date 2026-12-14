//! The model computed from a project definition on request.
//!
//! Edits to a project only mark its model dirty; [`Model::build`] runs when the
//! user (or a script) asks for an update. Materials, colouring and the mesh will
//! join the layers here.

use crate::{
    Real,
    data::geometry::one_d::CompiledGeometry1D,
    expressions::engine::{Engine, ExpressionValue},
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

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelIssue {
    /// The layer the issue concerns, if any.
    pub layer: Option<usize>,
    pub message: String,
}

impl Model {
    pub fn is_valid(&self) -> bool {
        self.issues.is_empty()
    }

    pub(crate) fn build(revision: u64, geometry: &CompiledGeometry1D, engine: &Engine) -> Self {
        let value = |id| {
            engine
                .expression_value(id)
                .expect("layer expression disappeared")
        };

        let mut layers: Vec<_> = geometry
            .layers()
            .into_iter()
            .map(|(&id, layer)| ModelLayer {
                id,
                start: value(layer.interval().start),
                end: value(layer.interval().end),
            })
            .collect();
        layers.sort_unstable_by_key(|layer| layer.id);

        let mut issues = Vec::new();
        let mut bounded: Vec<(usize, Real, Real)> = Vec::new();

        for layer in &layers {
            let mut bound = |name: &str, value: &ExpressionValue| match value {
                ExpressionValue::Value { value } => Some(*value),
                ExpressionValue::Varying { .. } => {
                    issues.push(ModelIssue {
                        layer: Some(layer.id),
                        message: format!(
                            "layer {name} depends on time or position; geometry must be constant"
                        ),
                    });
                    None
                }
                ExpressionValue::Unevaluated => {
                    issues.push(ModelIssue {
                        layer: Some(layer.id),
                        message: format!("layer {name} could not be evaluated"),
                    });
                    None
                }
                ExpressionValue::Error { message, .. } => {
                    issues.push(ModelIssue {
                        layer: Some(layer.id),
                        message: format!("layer {name}: {message}"),
                    });
                    None
                }
            };

            let (Some(start), Some(end)) = (bound("start", &layer.start), bound("end", &layer.end))
            else {
                continue;
            };

            if start >= end {
                issues.push(ModelIssue {
                    layer: Some(layer.id),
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
                    layer: Some(right),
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
