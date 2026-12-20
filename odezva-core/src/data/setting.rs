//! Solver settings: what a solver declares it takes, and the values a setup
//! gives, checked and converted to SI.
//!
//! A setup keeps its settings as written: expressions in project units and
//! chosen options. [`resolve`] reads them against the solver's
//! [`SettingSpec`]s, fills in defaults and reports what does not fit as
//! issues, so a job never runs with settings its solver does not have.

use crate::{
    Real,
    data::{
        capability::DiagnosticSpec,
        field::Quantity,
        model::{IssueCode, IssueTarget, ModelIssue, ModelSetup},
        setup::SettingValue,
        units::Units,
    },
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One setting a solver takes.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingSpec {
    /// The key setups store it under, such as `cells_per_wavelength`.
    pub key: String,
    pub label: String,
    pub description: String,

    /// A heading to show it under, such as "Mesh".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,

    /// Only when another setting has one of these options; otherwise the
    /// setting is ignored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<SettingCondition>,

    pub kind: SettingKind,
}

/// What values a setting takes.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SettingKind {
    /// A constant expression, written in the project's unit for `quantity`.
    /// `default`, `min` and `max` are in SI units.
    Number {
        quantity: Quantity,
        /// A unit to show beside a dimensionless value, such as "dB".
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
        default: Real,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min: Option<Limit>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<Limit>,
    },
    /// A constant expression with a whole-number value.
    Integer {
        default: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<i64>,
    },
    /// One of a list of options.
    Choice {
        options: Vec<SettingOption>,
        default: String,
    },
}

/// A bound of a number setting.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Limit {
    pub value: Real,
    /// Whether the bound itself is allowed.
    pub inclusive: bool,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingOption {
    pub value: String,
    pub label: String,
}

/// A setting that applies only while the choice setting `key` has one of
/// `values`.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingCondition {
    pub key: String,
    pub values: Vec<String>,
}

impl SettingSpec {
    pub fn number(key: &str, label: &str, quantity: Quantity, default: Real) -> Self {
        Self::new(
            key,
            label,
            SettingKind::Number {
                quantity,
                unit: None,
                default,
                min: None,
                max: None,
            },
        )
    }

    pub fn integer(key: &str, label: &str, default: i64) -> Self {
        Self::new(
            key,
            label,
            SettingKind::Integer {
                default,
                min: None,
                max: None,
            },
        )
    }

    /// `options` are `(value, label)`; the first is the default.
    pub fn choice(key: &str, label: &str, options: &[(&str, &str)]) -> Self {
        Self::new(
            key,
            label,
            SettingKind::Choice {
                default: options[0].0.to_owned(),
                options: options
                    .iter()
                    .map(|(value, label)| SettingOption {
                        value: (*value).to_owned(),
                        label: (*label).to_owned(),
                    })
                    .collect(),
            },
        )
    }

    fn new(key: &str, label: &str, kind: SettingKind) -> Self {
        Self {
            key: key.to_owned(),
            label: label.to_owned(),
            description: String::new(),
            group: None,
            when: None,
            kind,
        }
    }

    pub fn described(mut self, description: &str) -> Self {
        self.description = description.to_owned();
        self
    }

    pub fn grouped(mut self, group: &str) -> Self {
        self.group = Some(group.to_owned());
        self
    }

    pub fn when(mut self, key: &str, values: &[&str]) -> Self {
        self.when = Some(SettingCondition {
            key: key.to_owned(),
            values: values.iter().map(|value| (*value).to_owned()).collect(),
        });
        self
    }

    /// A number with this unit shown beside it.
    pub fn unit(mut self, shown: &str) -> Self {
        if let SettingKind::Number { unit, .. } = &mut self.kind {
            *unit = Some(shown.to_owned());
        }
        self
    }

    /// A number above (or with `inclusive`, at least) `value`; an integer
    /// of at least `value`.
    pub fn min(mut self, value: Real, inclusive: bool) -> Self {
        match &mut self.kind {
            SettingKind::Number { min, .. } => *min = Some(Limit { value, inclusive }),
            SettingKind::Integer { min, .. } => *min = Some(value as i64),
            SettingKind::Choice { .. } => {}
        }
        self
    }

    pub fn max(mut self, value: Real, inclusive: bool) -> Self {
        match &mut self.kind {
            SettingKind::Number { max, .. } => *max = Some(Limit { value, inclusive }),
            SettingKind::Integer { max, .. } => *max = Some(value as i64),
            SettingKind::Choice { .. } => {}
        }
        self
    }
}

/// A resolved setting, in SI units.
#[derive(Debug, Clone, PartialEq)]
pub enum Setting {
    Number(Real),
    Integer(i64),
    Choice(String),
}

/// A setup's settings checked against its solver, every one the solver
/// takes present: given or defaulted.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Settings {
    values: BTreeMap<String, Setting>,
}

impl Settings {
    pub fn get(&self, key: &str) -> Option<&Setting> {
        self.values.get(key)
    }

    /// # Panics
    ///
    /// When the solver declared no such number: a bug in the solver.
    pub fn number(&self, key: &str) -> Real {
        match self.values.get(key) {
            Some(Setting::Number(value)) => *value,
            other => panic!("setting '{key}' is not a number: {other:?}"),
        }
    }

    /// # Panics
    ///
    /// When the solver declared no such integer.
    pub fn integer(&self, key: &str) -> i64 {
        match self.values.get(key) {
            Some(Setting::Integer(value)) => *value,
            other => panic!("setting '{key}' is not an integer: {other:?}"),
        }
    }

    /// Whether the solver declared `key`: solvers sharing code may not.
    pub fn has(&self, key: &str) -> bool {
        self.values.contains_key(key)
    }

    /// # Panics
    ///
    /// When the solver declared no such choice.
    pub fn choice(&self, key: &str) -> &str {
        match self.values.get(key) {
            Some(Setting::Choice(value)) => value,
            other => panic!("setting '{key}' is not a choice: {other:?}"),
        }
    }
}

/// The issues of diagnostics `setup` asks for that `solver` (named in
/// messages) does not offer.
pub fn check_diagnostics(
    solver: &str,
    offered: &[DiagnosticSpec],
    setup: &ModelSetup,
) -> Vec<ModelIssue> {
    setup
        .setup
        .diagnostics
        .iter()
        .filter(|id| !offered.iter().any(|spec| &spec.id == *id))
        .map(|id| ModelIssue {
            target: IssueTarget::Setup { id: setup.id },
            field: Some("diagnostics".into()),
            code: IssueCode::InvalidSetting,
            message: format!("{solver} has no diagnostic '{id}'"),
        })
        .collect()
}

/// Checks `setup`'s settings against what `solver` (named in messages)
/// declares and converts them to SI with `units`. Settings that do not
/// apply (their condition fails) are ignored, missing ones take their
/// default.
pub fn resolve(
    solver: &str,
    specs: &[SettingSpec],
    setup: &ModelSetup,
    units: &Units,
) -> Result<Settings, Vec<ModelIssue>> {
    let target = IssueTarget::Setup { id: setup.id };
    let given = &setup.setup.settings;
    let mut issues = Vec::new();
    let mut issue = |key: &str, code: IssueCode, message: String| {
        issues.push(ModelIssue {
            target,
            field: Some(format!("settings.{key}")),
            code,
            message,
        });
    };

    for key in given.keys() {
        if !specs.iter().any(|spec| &spec.key == key) {
            issue(
                key,
                IssueCode::InvalidSetting,
                format!("{solver} has no setting '{key}'"),
            );
        }
    }

    let mut values = BTreeMap::new();
    // Choices first: conditions depend on them.
    let (choices, others): (Vec<_>, Vec<_>) = specs
        .iter()
        .partition(|spec| matches!(spec.kind, SettingKind::Choice { .. }));
    for spec in choices.into_iter().chain(others) {
        let applies = spec.when.as_ref().is_none_or(|condition| {
            matches!(values.get(&condition.key), Some(Setting::Choice(chosen)) if condition.values.contains(chosen))
        });
        if !applies {
            continue;
        }
        let label = &spec.label;
        let value = match (&spec.kind, given.get(&spec.key)) {
            (SettingKind::Choice { default, .. }, None) => Setting::Choice(default.clone()),
            (SettingKind::Choice { options, .. }, Some(SettingValue::Choice { choice })) => {
                if options.iter().any(|option| &option.value == choice) {
                    Setting::Choice(choice.clone())
                } else {
                    let known: Vec<_> =
                        options.iter().map(|option| option.value.as_str()).collect();
                    issue(
                        &spec.key,
                        IssueCode::InvalidSetting,
                        format!("{label} cannot be '{choice}': choose {}", known.join(", ")),
                    );
                    continue;
                }
            }
            (SettingKind::Choice { .. }, Some(SettingValue::Expression(_))) => {
                issue(
                    &spec.key,
                    IssueCode::InvalidSetting,
                    format!("{label} takes one of its options, not a number"),
                );
                continue;
            }
            (SettingKind::Number { default, .. }, None) => Setting::Number(*default),
            (SettingKind::Integer { default, .. }, None) => Setting::Integer(*default),
            (_, Some(SettingValue::Choice { .. })) => {
                issue(
                    &spec.key,
                    IssueCode::InvalidSetting,
                    format!("{label} takes a number, not an option"),
                );
                continue;
            }
            (kind, Some(SettingValue::Expression(value))) => {
                let Some(written) = value.constant() else {
                    issue(
                        &spec.key,
                        IssueCode::Unevaluable,
                        format!("{label} has no constant value"),
                    );
                    continue;
                };
                match check_number(kind, written, units) {
                    Ok(setting) => setting,
                    Err(requirement) => {
                        issue(
                            &spec.key,
                            IssueCode::OutOfRange,
                            format!("{label} {requirement}"),
                        );
                        continue;
                    }
                }
            }
        };
        values.insert(spec.key.clone(), value);
    }

    if issues.is_empty() {
        Ok(Settings { values })
    } else {
        Err(issues)
    }
}

/// A number or integer setting from its value as written, in project
/// units; or what it must be.
fn check_number(kind: &SettingKind, written: Real, units: &Units) -> Result<Setting, String> {
    match kind {
        SettingKind::Number {
            quantity, min, max, ..
        } => {
            let factor = units.si_factor(*quantity);
            let value = written * factor;
            let shown = |limit: &Limit| limit.value / factor;
            if !value.is_finite() {
                return Err("must be a finite number".into());
            }
            if let Some(limit) = min
                && !(value > limit.value || limit.inclusive && value == limit.value)
            {
                let word = if limit.inclusive { "at least" } else { "above" };
                return Err(format!("must be {word} {}", shown(limit)));
            }
            if let Some(limit) = max
                && !(value < limit.value || limit.inclusive && value == limit.value)
            {
                let word = if limit.inclusive { "at most" } else { "below" };
                return Err(format!("must be {word} {}", shown(limit)));
            }
            Ok(Setting::Number(value))
        }
        SettingKind::Integer { min, max, .. } => {
            if written.fract() != 0.0 || !written.is_finite() {
                return Err("must be a whole number".into());
            }
            let value = written as i64;
            if let Some(min) = min
                && value < *min
            {
                return Err(format!("must be at least {min}"));
            }
            if let Some(max) = max
                && value > *max
            {
                return Err(format!("must be at most {max}"));
            }
            Ok(Setting::Integer(value))
        }
        SettingKind::Choice { .. } => unreachable!("choices are not numbers"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        data::{
            setup::{SetupId, SolverSetup},
            units::LengthUnit,
        },
        expressions::engine::ExpressionValue,
    };

    fn specs() -> Vec<SettingSpec> {
        vec![
            SettingSpec::number(
                "cells",
                "Cells per wavelength",
                Quantity::Dimensionless,
                20.0,
            )
            .min(0.0, false),
            SettingSpec::number("min_cell", "Minimum cell size", Quantity::Length, 1e-5)
                .min(0.0, false),
            SettingSpec::choice(
                "stop",
                "Stop",
                &[("decay", "Energy decay"), ("time", "Duration")],
            ),
            SettingSpec::number("level", "Level", Quantity::Dimensionless, -40.0)
                .max(0.0, false)
                .when("stop", &["decay"]),
            SettingSpec::number("duration", "Duration", Quantity::Time, 1e-8)
                .when("stop", &["time"]),
            SettingSpec::integer("points", "Frequency points", 1001).min(1.0, true),
        ]
    }

    fn setup(settings: &[(&str, SettingValue<ExpressionValue>)]) -> ModelSetup {
        ModelSetup {
            id: SetupId(3),
            name: "run".into(),
            setup: SolverSetup {
                solver: "fdtd".into(),
                settings: settings
                    .iter()
                    .map(|(key, value)| ((*key).to_owned(), value.clone()))
                    .collect(),
                excitations: Some(vec![]),
                simultaneous: None,
                diagnostics: Vec::new(),
                disabled: Default::default(),
                mesh_rules: Vec::new(),
            },
        }
    }

    fn number(value: Real) -> SettingValue<ExpressionValue> {
        SettingValue::Expression(ExpressionValue::Value { value })
    }

    fn choice(value: &str) -> SettingValue<ExpressionValue> {
        SettingValue::Choice {
            choice: value.into(),
        }
    }

    #[test]
    fn missing_settings_take_their_defaults_and_numbers_become_si() {
        let units = Units {
            length: LengthUnit::Millimeter,
            ..Units::default()
        };
        let settings = resolve(
            "fdtd",
            &specs(),
            &setup(&[("min_cell", number(0.5))]),
            &units,
        )
        .unwrap();
        assert_eq!(settings.number("cells"), 20.0);
        assert_eq!(settings.number("min_cell"), 0.5e-3);
        assert_eq!(settings.choice("stop"), "decay");
        assert_eq!(settings.number("level"), -40.0);
        assert_eq!(settings.integer("points"), 1001);
        assert_eq!(settings.get("duration"), None, "it applies only to 'time'");
    }

    #[test]
    fn settings_that_do_not_fit_are_issues() {
        let issues = resolve(
            "fdtd",
            &specs(),
            &setup(&[
                ("cells", number(0.0)),
                ("stop", choice("never")),
                ("points", number(2.5)),
                ("color", choice("red")),
                ("level", choice("high")),
            ]),
            &Units::default(),
        )
        .unwrap_err();
        let messages: Vec<_> = issues
            .iter()
            .map(|issue| {
                (
                    issue.field.as_deref().unwrap(),
                    issue.code,
                    issue.message.as_str(),
                )
            })
            .collect();
        assert_eq!(
            messages,
            [
                (
                    "settings.color",
                    IssueCode::InvalidSetting,
                    "fdtd has no setting 'color'"
                ),
                (
                    "settings.stop",
                    IssueCode::InvalidSetting,
                    "Stop cannot be 'never': choose decay, time"
                ),
                (
                    "settings.cells",
                    IssueCode::OutOfRange,
                    "Cells per wavelength must be above 0"
                ),
                (
                    "settings.points",
                    IssueCode::OutOfRange,
                    "Frequency points must be a whole number"
                ),
            ],
            "'level' depends on a stop that is not valid, so it is not checked"
        );
    }

    #[test]
    fn a_condition_picks_the_settings_that_apply() {
        let settings = resolve(
            "fdtd",
            &specs(),
            &setup(&[
                ("stop", choice("time")),
                ("duration", number(2.0)),
                ("level", number(5.0)),
            ]),
            &Units::default(),
        )
        .unwrap();
        assert_eq!(settings.number("duration"), 2e-9, "ns by default");
        assert_eq!(
            settings.get("level"),
            None,
            "an out-of-range level is ignored"
        );
    }
}
