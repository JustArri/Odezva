//! Expression fields: the numeric inputs of a project.
//!
//! Every numeric input of a project section is an [`ExprField`]. The section
//! owns the field's Engine expression: creating, updating and deleting the
//! section's entity does the same to its expressions, so none leak. Each field
//! has a [`FieldSpec`] saying what quantity it holds and which application
//! variables it may use. Fields are constant unless their spec allows a
//! variable (see `book/src/design/project-model.md`, "Constant fields").

use crate::{
    Real,
    expressions::{
        CopyIndex, ExpressionId,
        engine::{ChangeSet, Engine, ExpressionErrorKind, ExpressionValue, VariableDependencies},
    },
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
    /// Electric field strength, V/m.
    ElectricField,
    /// Impedance, Ω.
    Impedance,
    /// Inductance, in the project's inductance unit; H in the model.
    Inductance,
    /// Capacitance, in the project's capacitance unit; F in the model.
    Capacitance,
    /// Angle, written in degrees; radians in the model.
    Angle,
    /// Voltage, V.
    Voltage,
    /// Current, A.
    Current,
    /// Current density, A/m², always SI.
    CurrentDensity,
    /// Conductance, in the project's conductance unit; S in the model.
    Conductance,
    /// Temperature, K.
    Temperature,
}

/// The values a field may take, checked by the model on constant values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueRange {
    Any,
    NonNegative,
    Positive,
    Negative,
    /// A whole number of at least 1.
    Count,
    /// At least 0 and below 1.
    Fraction,
    /// From −1 to 1.
    Unit,
    /// Anything but zero.
    NonZero,
}

impl ValueRange {
    pub fn contains(self, value: Real) -> bool {
        match self {
            ValueRange::Any => true,
            ValueRange::NonNegative => value >= 0.0,
            ValueRange::Positive => value > 0.0,
            ValueRange::Negative => value < 0.0,
            ValueRange::Count => value >= 1.0 && value.fract() == 0.0,
            ValueRange::Fraction => (0.0..1.0).contains(&value),
            ValueRange::Unit => (-1.0..=1.0).contains(&value),
            ValueRange::NonZero => value != 0.0,
        }
    }

    /// What the range requires, for messages: "must be positive".
    pub fn requirement(self) -> &'static str {
        match self {
            ValueRange::Any => "may be anything",
            ValueRange::NonNegative => "must not be negative",
            ValueRange::Positive => "must be positive",
            ValueRange::Negative => "must be negative",
            ValueRange::Count => "must be a whole number of at least 1",
            ValueRange::Fraction => "must be at least 0 and below 1",
            ValueRange::Unit => "must be from -1 to 1",
            ValueRange::NonZero => "must not be zero",
        }
    }
}

/// What a field holds and which application variables it may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldSpec {
    pub name: &'static str,
    pub quantity: Quantity,
    pub variables: VariableDependencies,
    pub range: ValueRange,
}

impl FieldSpec {
    /// A field that must be constant.
    pub const fn constant(name: &'static str, quantity: Quantity) -> Self {
        Self {
            name,
            quantity,
            variables: VariableDependencies::NONE,
            range: ValueRange::Any,
        }
    }

    /// The same field, restricted to values above zero.
    pub const fn positive(self) -> Self {
        Self {
            range: ValueRange::Positive,
            ..self
        }
    }

    /// The same field, restricted to values below zero.
    pub const fn negative(self) -> Self {
        Self {
            range: ValueRange::Negative,
            ..self
        }
    }

    /// The same field, restricted to values from −1 to 1.
    pub const fn unit(self) -> Self {
        Self {
            range: ValueRange::Unit,
            ..self
        }
    }

    /// The same field, restricted to whole numbers of at least 1.
    pub const fn count(self) -> Self {
        Self {
            range: ValueRange::Count,
            ..self
        }
    }

    /// The same field, restricted to values from 0 up to, not including, 1.
    pub const fn fraction(self) -> Self {
        Self {
            range: ValueRange::Fraction,
            ..self
        }
    }

    /// The same field, restricted to values other than zero.
    pub const fn non_zero(self) -> Self {
        Self {
            range: ValueRange::NonZero,
            ..self
        }
    }

    /// The same field, restricted to values of zero or more.
    pub const fn non_negative(self) -> Self {
        Self {
            range: ValueRange::NonNegative,
            ..self
        }
    }

    /// The field may also use the copy indices `$i`, `$j`, `$k` and `$n`,
    /// one value per copy: geometry and elements.
    /// The same field, which may also use a stretch's `$u`.
    pub const fn with_u(self) -> Self {
        Self {
            variables: VariableDependencies {
                u: true,
                ..self.variables
            },
            ..self
        }
    }

    pub const fn per_copy(self) -> Self {
        Self {
            variables: self.variables.with_copies(),
            ..self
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
            range: ValueRange::Any,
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
                field: self.name.to_owned(),
                variables: forbidden.names(),
            })
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{field} may not use {}", .variables.join(", "))]
pub struct FieldError {
    /// The field's path, such as `end` or `electric_dispersion[0].delta`.
    pub field: String,
    pub variables: Vec<&'static str>,
}

impl FieldError {
    pub(crate) fn at(self, path: String) -> Self {
        Self {
            field: path,
            ..self
        }
    }
}

/// A field as clients see it: its source and its current value.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExprInfo {
    pub expression: String,
    pub value: ExpressionValue,
}

/// A numeric input owned by a project section. Saved as its expression id.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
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
        self.checked(spec, engine, engine.expression_value(self.0))
    }

    /// Its value for one copy: the copy indices set, none left in it.
    pub fn value_at(self, spec: &FieldSpec, engine: &Engine, copy: CopyIndex) -> ExpressionValue {
        self.checked(spec, engine, engine.value_at(self.0, copy))
    }

    /// The copy indices it uses, through parameters too.
    /// The parameters its value comes from, through other parameters too.
    pub fn parameters(self, engine: &Engine) -> Vec<crate::expressions::ParameterId> {
        engine
            .dependencies(self.0)
            .map(|found| found.parameters)
            .unwrap_or_default()
    }

    pub fn copy_variables(self, engine: &Engine) -> VariableDependencies {
        engine
            .expression(self.0)
            .and_then(|expression| expression.variables())
            .map_or(VariableDependencies::NONE, |used| {
                used.excluding(VariableDependencies::ALL)
            })
    }

    fn checked(
        self,
        spec: &FieldSpec,
        engine: &Engine,
        value: Option<ExpressionValue>,
    ) -> ExpressionValue {
        let value = value.expect("field expression disappeared");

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

/// A group of fields, such as a material's properties or a shape, written
/// once and used with different field types: `String` sources in requests,
/// [`ExprField`]s in saved projects, [`ExprInfo`] for clients and
/// [`ExpressionValue`]s in the model.
pub trait FieldSet<F>: Sized {
    type With<G>: FieldSet<G>;

    /// Every field with its spec and path, such as `epsilon_r` or
    /// `electric_dispersion[0].delta`, in a fixed order.
    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)>;

    /// The same group with each field converted.
    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> Self::With<G>;
}

/// Checks every source of a group, so an edit can be rejected before
/// anything changes.
pub fn check_fields<T: FieldSet<String>>(input: &T) -> Result<(), FieldError> {
    for (path, spec, source) in input.fields() {
        spec.check(source).map_err(|error| error.at(path))?;
    }
    Ok(())
}

/// Creates an expression for every field of a group.
pub fn create_fields<T: FieldSet<String>>(
    input: T,
    engine: &mut Engine,
) -> Result<(T::With<ExprField>, ChangeSet), FieldError> {
    check_fields(&input)?;
    let mut changes = ChangeSet::default();
    let created = input.map(&mut |spec, source| {
        let (field, created) = ExprField::create(spec, source, engine).expect("checked");
        changes.merge(created);
        field
    });
    Ok((created, changes))
}

/// Replaces a group's sources. When the old and new group have the same
/// fields, each expression is updated in place and keeps its id; otherwise
/// the old expressions are deleted and new ones created.
pub fn replace_fields<S, I>(
    stored: &mut S,
    input: I,
    engine: &mut Engine,
) -> Result<ChangeSet, FieldError>
where
    S: FieldSet<ExprField>,
    I: FieldSet<String, With<ExprField> = S>,
{
    check_fields(&input)?;

    let old: Vec<_> = stored
        .fields()
        .into_iter()
        .map(|(path, _, field)| (path, *field))
        .collect();
    let same_fields = {
        let new = input.fields();
        old.len() == new.len() && old.iter().zip(&new).all(|(old, new)| old.0 == new.0)
    };

    if !same_fields {
        let mut changes = delete_fields(stored, engine);
        let (created, created_changes) = create_fields(input, engine)?;
        changes.merge(created_changes);
        *stored = created;
        return Ok(changes);
    }

    let mut changes = ChangeSet::default();
    let mut old = old.into_iter().map(|(_, field)| field);
    *stored = input.map(&mut |spec, source| {
        let field = old.next().expect("same fields");
        changes.merge(field.set(spec, source, engine).expect("checked"));
        field
    });
    Ok(changes)
}

pub fn delete_fields<T: FieldSet<ExprField>>(stored: &T, engine: &mut Engine) -> ChangeSet {
    let mut changes = ChangeSet::default();
    for (_, _, field) in stored.fields() {
        changes.merge(field.delete(engine));
    }
    changes
}

/// Every field of `stored` with its spec.
pub fn field_specs<T: FieldSet<ExprField>>(stored: &T) -> Vec<(ExprField, &'static FieldSpec)> {
    stored
        .fields()
        .into_iter()
        .map(|(_, spec, field)| (*field, spec))
        .collect()
}

pub fn field_ids<T: FieldSet<ExprField>>(stored: &T) -> Vec<ExpressionId> {
    stored
        .fields()
        .into_iter()
        .map(|(_, _, field)| field.expression_id())
        .collect()
}

/// The group as clients see it, in project units.
/// The group's fields as clients see them, values for one copy.
pub fn field_infos_at<T: FieldSet<ExprField> + Clone>(
    stored: &T,
    engine: &Engine,
    copy: CopyIndex,
) -> T::With<ExprInfo> {
    stored.clone().map(&mut |spec, field| ExprInfo {
        expression: field.source(engine).to_owned(),
        value: field.value_at(spec, engine, copy),
    })
}

pub fn field_infos<T: FieldSet<ExprField> + Clone>(
    stored: &T,
    engine: &Engine,
) -> T::With<ExprInfo> {
    stored
        .clone()
        .map(&mut |spec, field| field.info(spec, engine))
}

/// The group's values with the field rules applied, converted to SI by
/// `si_factor`; copy indices are those of copy 0.
pub fn field_values<T: FieldSet<ExprField> + Clone>(
    stored: &T,
    engine: &Engine,
    si_factor: impl Fn(Quantity) -> Real,
) -> T::With<ExpressionValue> {
    field_values_at(stored, engine, si_factor, CopyIndex::ZERO)
}

/// The group's values for one copy, as [`field_values`] gives them.
pub fn field_values_at<T: FieldSet<ExprField> + Clone>(
    stored: &T,
    engine: &Engine,
    si_factor: impl Fn(Quantity) -> Real,
    copy: CopyIndex,
) -> T::With<ExpressionValue> {
    stored.clone().map(&mut |spec, field| {
        field
            .value_at(spec, engine, copy)
            .scaled(si_factor(spec.quantity))
    })
}

/// The copy indices a group's fields use.
pub fn copy_variables<T: FieldSet<ExprField>>(stored: &T, engine: &Engine) -> VariableDependencies {
    let mut used = VariableDependencies::NONE;
    for (_, _, field) in stored.fields() {
        let mine = field.copy_variables(engine);
        used = VariableDependencies {
            i: used.i || mine.i,
            j: used.j || mine.j,
            k: used.k || mine.k,
            n: used.n || mine.n,
            m: used.m || mine.m,
            ..used
        };
    }
    used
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
