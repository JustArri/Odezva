use super::{Engine, ExpressionStatus, NumericalError, VariableDependencies};
use crate::expressions::{ExpressionId, Real};
use serde::{Deserialize, Serialize};

/// The state of an expression in a serializable form for clients: its value,
/// or why it has none.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ExpressionValue {
    /// A value that does not depend on any application variable.
    Value { value: Real },
    /// A value that depends on application variables. `preview` is the value
    /// at the Engine's current variable values, not what a solver will see.
    Varying {
        preview: Real,
        variables: VariableDependencies,
    },
    /// Not evaluated, for example because evaluation exceeded a depth limit
    /// that depends on how the expression is reached.
    Unevaluated,
    Error {
        error: ExpressionErrorKind,
        message: String,
    },
}

/// Machine-readable reason an expression has no value.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExpressionErrorKind {
    Syntax,
    UnresolvedParameters,
    CircularDependency,
    Numerical,
    Invalid,
    /// The value depends on an application variable the field may not use.
    VariableNotAllowed,
    /// `interp` or `spline` looked up a value outside its key column's range.
    OutsideTable,
    /// A table it reads is missing, or has a cell without a constant value,
    /// or a key column that is not strictly rising or falling.
    Table,
}

impl ExpressionValue {
    /// The value, if it does not depend on any application variable.
    pub fn constant(&self) -> Option<Real> {
        match self {
            ExpressionValue::Value { value } => Some(*value),
            _ => None,
        }
    }

    /// The value multiplied by `factor`, for unit conversion. States without
    /// a value are kept as they are.
    pub fn scaled(self, factor: Real) -> Self {
        match self {
            ExpressionValue::Value { value } => ExpressionValue::Value {
                value: value * factor,
            },
            ExpressionValue::Varying { preview, variables } => ExpressionValue::Varying {
                preview: preview * factor,
                variables,
            },
            other => other,
        }
    }
}

impl Engine {
    /// The client-facing state of an expression, with parameter names in
    /// messages. Returns `None` for an unknown id.
    pub fn expression_value(&self, id: ExpressionId) -> Option<ExpressionValue> {
        let error = |error, message: String| ExpressionValue::Error { error, message };

        Some(match self.expressions.get(&id)?.status() {
            ExpressionStatus::Value(value) => ExpressionValue::Value { value },
            ExpressionStatus::Varying { preview, variables } => {
                ExpressionValue::Varying { preview, variables }
            }
            ExpressionStatus::Unevaluated => ExpressionValue::Unevaluated,
            ExpressionStatus::SyntaxError(syntax_error) => {
                error(ExpressionErrorKind::Syntax, syntax_error.to_string())
            }
            ExpressionStatus::UnresolvedParameters(names) => error(
                ExpressionErrorKind::UnresolvedParameters,
                format!("unknown parameters: {}", names.join(", ")),
            ),
            ExpressionStatus::CircularDependency(cycle) => {
                let names: Vec<_> = cycle
                    .iter()
                    .map(|id| {
                        self.parameters
                            .get(id)
                            .map_or_else(|| format!("#{id}"), |p| p.name.clone())
                    })
                    .collect();
                error(
                    ExpressionErrorKind::CircularDependency,
                    format!("circular dependency: {}", names.join(" -> ")),
                )
            }
            ExpressionStatus::NumericalError(NumericalError::OutsideTable) => error(
                ExpressionErrorKind::OutsideTable,
                NumericalError::OutsideTable.to_string(),
            ),
            ExpressionStatus::NumericalError(NumericalError::KeyNotMonotone) => error(
                ExpressionErrorKind::Table,
                NumericalError::KeyNotMonotone.to_string(),
            ),
            ExpressionStatus::NumericalError(numerical) => {
                error(ExpressionErrorKind::Numerical, numerical.to_string())
            }
            ExpressionStatus::TableError(message) => {
                error(ExpressionErrorKind::Table, message.to_owned())
            }
            ExpressionStatus::InvalidEvaluation => {
                error(ExpressionErrorKind::Invalid, "invalid expression".into())
            }
        })
    }
}
