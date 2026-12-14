//! Expression fields: the numeric inputs of a project.
//!
//! Every numeric input of a project section is an [`ExprField`]. The section
//! owns the field's Engine expression: creating, updating and deleting the
//! section's entity does the same to its expressions, so none leak. Each field
//! has a [`FieldSpec`] saying what quantity it holds and which application
//! variables it may use. Fields are constant unless their spec allows a
//! variable (see `docs/project-model.md`, "Constant fields").

use crate::expressions::{
    ExpressionId,
    engine::{ChangeSet, Engine, ExpressionErrorKind, ExpressionValue, VariableDependencies},
};
use serde::{Deserialize, Serialize};

/// The physical quantity a field holds. Values are written in the project's
/// display unit for the quantity and converted to SI by the model.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quantity {
    Dimensionless,
    Length,
    Frequency,
    Time,
    /// Electric conductivity, S/m.
    Conductivity,
    /// Magnetic conductivity, Ω/m.
    MagneticConductivity,
}

/// What a field holds and which application variables it may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldSpec {
    pub name: &'static str,
    pub quantity: Quantity,
    pub variables: VariableDependencies,
}

impl FieldSpec {
    /// A field that must be constant.
    pub const fn constant(name: &'static str, quantity: Quantity) -> Self {
        Self {
            name,
            quantity,
            variables: VariableDependencies::NONE,
        }
    }

    /// A field that may use the given variables.
    pub const fn varying(
        name: &'static str,
        quantity: Quantity,
        variables: VariableDependencies,
    ) -> Self {
        Self {
            name,
            quantity,
            variables,
        }
    }

    /// Checks that `source` uses no variable this field may not use directly.
    /// A source that does not parse passes: its syntax error is reported by
    /// the field's value instead.
    pub fn check(&self, source: &str) -> Result<(), FieldError> {
        let Some(used) = VariableDependencies::of_source(source) else {
            return Ok(());
        };

        let forbidden = used.excluding(self.variables);
        if forbidden.is_constant() {
            Ok(())
        } else {
            Err(FieldError {
                field: self.name,
                variables: forbidden.names(),
            })
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{field} may not use {}", .variables.join(", "))]
pub struct FieldError {
    pub field: &'static str,
    pub variables: Vec<&'static str>,
}

/// A field as clients see it: its source and its current value.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExprInfo {
    pub expression: String,
    pub value: ExpressionValue,
}

/// A numeric input owned by a project section. Saved as its expression id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ExprField(ExpressionId);

impl ExprField {
    /// Creates the field's expression. Rejects a source that uses a variable
    /// the field may not use directly; anything else, even invalid syntax, is
    /// accepted and reported by the field's value.
    pub fn create(
        spec: &FieldSpec,
        source: String,
        engine: &mut Engine,
    ) -> Result<(Self, ChangeSet), FieldError> {
        spec.check(&source)?;
        let (id, changes) = engine.create_expression(source);
        Ok((Self(id), changes))
    }

    /// Replaces the field's source, with the same check as [`Self::create`].
    pub fn set(
        self,
        spec: &FieldSpec,
        source: String,
        engine: &mut Engine,
    ) -> Result<ChangeSet, FieldError> {
        spec.check(&source)?;
        Ok(engine
            .set_expression(self.0, source)
            .expect("field expression disappeared"))
    }

    pub fn delete(self, engine: &mut Engine) -> ChangeSet {
        engine
            .delete_expression(self.0)
            .expect("field expression disappeared")
    }

    pub fn expression_id(self) -> ExpressionId {
        self.0
    }

    pub fn source(self, engine: &Engine) -> &str {
        engine
            .expression(self.0)
            .expect("field expression disappeared")
            .source()
    }

    /// The field's value with its spec applied: a dependency on a variable the
    /// field may not use, direct or through parameters, is an error.
    pub fn value(self, spec: &FieldSpec, engine: &Engine) -> ExpressionValue {
        let value = engine
            .expression_value(self.0)
            .expect("field expression disappeared");

        let forbidden = engine
            .expression(self.0)
            .and_then(|expression| expression.variables())
            .map(|variables| variables.excluding(spec.variables))
            .unwrap_or(VariableDependencies::NONE);

        if forbidden.is_constant() {
            return value;
        }

        ExpressionValue::Error {
            error: ExpressionErrorKind::VariableNotAllowed,
            message: format!(
                "{} depends on {}, which it may not use",
                spec.name,
                forbidden.names().join(", ")
            ),
        }
    }

    pub fn info(self, spec: &FieldSpec, engine: &Engine) -> ExprInfo {
        ExprInfo {
            expression: self.source(engine).to_owned(),
            value: self.value(spec, engine),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONSTANT: FieldSpec = FieldSpec::constant("width", Quantity::Length);
    const TIMED: FieldSpec = FieldSpec::varying(
        "waveform",
        Quantity::Dimensionless,
        VariableDependencies::TIME,
    );

    #[test]
    fn direct_use_of_a_forbidden_variable_is_rejected() {
        let mut engine = Engine::default();

        let error = ExprField::create(&CONSTANT, "2 + $t".into(), &mut engine).unwrap_err();
        assert_eq!(error.variables, ["$t"]);
        assert_eq!(engine.expressions().count(), 0);

        let error = ExprField::create(&TIMED, "sin($t) * $x".into(), &mut engine).unwrap_err();
        assert_eq!(error.to_string(), "waveform may not use $x");

        let (field, _) = ExprField::create(&TIMED, "sin($t)".into(), &mut engine).unwrap();
        assert!(field.set(&TIMED, "$y".into(), &mut engine).is_err());
        assert_eq!(field.source(&engine), "sin($t)");

        // Syntax errors are accepted, so half-finished edits can be saved.
        assert!(ExprField::create(&CONSTANT, "2 +".into(), &mut engine).is_ok());
    }

    #[test]
    fn indirect_use_of_a_forbidden_variable_is_reported_in_the_value() {
        let mut engine = Engine::default();
        let (w, _) = engine.create_parameter("w", "", "2").unwrap();
        let (field, _) = ExprField::create(&CONSTANT, "w * 2".into(), &mut engine).unwrap();
        engine.evaluate_pending();
        assert_eq!(field.value(&CONSTANT, &engine).constant(), Some(4.0));

        engine.set_parameter_expression(w, "2 + $x + $t").unwrap();
        engine.evaluate_pending();
        assert!(matches!(
            field.value(&CONSTANT, &engine),
            ExpressionValue::Error {
                error: ExpressionErrorKind::VariableNotAllowed,
                message,
            } if message == "width depends on $t, $x, which it may not use"
        ));

        let (timed, _) = ExprField::create(&TIMED, "w".into(), &mut engine).unwrap();
        engine.evaluate_pending();
        assert!(matches!(
            timed.value(&TIMED, &engine),
            ExpressionValue::Error {
                error: ExpressionErrorKind::VariableNotAllowed,
                ..
            }
        ));

        engine.set_parameter_expression(w, "$t").unwrap();
        engine.evaluate_pending();
        assert!(matches!(
            timed.value(&TIMED, &engine),
            ExpressionValue::Varying { .. }
        ));
    }
}
