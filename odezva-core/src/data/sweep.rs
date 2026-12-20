//! Parameter sweeps: a setup run at several points, each point some
//! parameters given other values. See `book/src/design/parameter-sweeps.md`.

use super::{
    collection::{Collection, Entity, entity_id},
    project::ProjectError,
    setup::SetupId,
};
use crate::jobs::ParameterValue;
use serde::{Deserialize, Serialize};

entity_id!(SweepId);

/// The most points a sweep may have.
pub const MAX_POINTS: usize = 10_000;

/// A setup run at several points.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sweep {
    pub name: String,
    /// The setup each point runs.
    pub setup: SetupId,
    /// The swept parameters, at least one, each once.
    pub parameters: Vec<SweptParameter>,
    #[serde(default, skip_serializing_if = "Combine::is_all")]
    pub combine: Combine,
}

/// A parameter and the values it takes.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SweptParameter {
    /// The parameter's name.
    pub parameter: String,
    pub values: SweepValues,
}

/// The values a swept parameter takes, in order.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum SweepValues {
    /// Each an expression, as the parameter would take it.
    List { list: Vec<String> },
    /// `count` values from `from` to `to`, both included, evenly spaced
    /// or, with `spacing: "log"`, in equal ratios.
    Count {
        from: f64,
        to: f64,
        count: usize,
        #[serde(default, skip_serializing_if = "Spacing::is_linear")]
        spacing: Spacing,
    },
    /// From `from` on by `step` while not past `to`.
    Step { from: f64, to: f64, step: f64 },
}

/// How a range's values are spaced.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Spacing {
    /// Equal differences.
    #[default]
    Linear,
    /// Equal ratios, such as decades: `from` and `to` of one sign, not 0.
    Log,
}

impl Spacing {
    fn is_linear(&self) -> bool {
        *self == Self::Linear
    }
}

/// How the swept parameters' values make points.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Combine {
    /// Every combination, the first parameter changing slowest.
    #[default]
    All,
    /// The n-th value of each together: lists of one length.
    Together,
}

impl Combine {
    fn is_all(&self) -> bool {
        *self == Self::All
    }
}

impl Entity for Sweep {
    const KIND: &'static str = "sweep";

    fn name(&self) -> &str {
        &self.name
    }
}

impl SweepValues {
    /// The values, as expressions.
    pub fn expand(&self) -> Result<Vec<String>, String> {
        let number = |value: f64| format!("{value}");
        match *self {
            Self::List { ref list } => {
                if list.is_empty() {
                    return Err("a list needs at least one value".into());
                }
                if list.iter().any(|value| value.trim().is_empty()) {
                    return Err("a list's values must not be empty".into());
                }
                Ok(list.clone())
            }
            Self::Count {
                from,
                to,
                count,
                spacing,
            } => {
                if !from.is_finite() || !to.is_finite() {
                    return Err("`from` and `to` must be finite".into());
                }
                if spacing == Spacing::Log && from * to <= 0.0 {
                    return Err("a log range needs `from` and `to` of one sign, not 0".into());
                }
                if count == 0 || count > MAX_POINTS {
                    return Err(format!("`count` must be from 1 to {MAX_POINTS}"));
                }
                if count == 1 {
                    return Ok(vec![number(from)]);
                }
                let last = (count - 1) as f64;
                Ok((0..count)
                    .map(|i| {
                        let t = i as f64 / last;
                        number(match spacing {
                            Spacing::Linear => from + (to - from) * t,
                            // Rounded, so a decade is 10 rather than 10.000000000000002.
                            Spacing::Log => format!("{:.12e}", from * (to / from).powf(t))
                                .parse()
                                .expect("a formatted number parses"),
                        })
                    })
                    .collect())
            }
            Self::Step { from, to, step } => {
                if !from.is_finite() || !to.is_finite() || !step.is_finite() {
                    return Err("`from`, `to` and `step` must be finite".into());
                }
                if step == 0.0 || (to - from) * step < 0.0 {
                    return Err("`step` must lead from `from` toward `to`".into());
                }
                // A step that lands on `to` within rounding includes it.
                let steps = ((to - from) / step * (1.0 + 1e-12)).floor();
                if steps >= MAX_POINTS as f64 {
                    return Err(format!("more than {MAX_POINTS} values"));
                }
                Ok((0..=steps as usize)
                    .map(|i| number(from + step * i as f64))
                    .collect())
            }
        }
    }
}

impl Sweep {
    /// Every point's values, in order: the setup's job runs once per point.
    pub fn points(&self) -> Result<Vec<Vec<ParameterValue>>, String> {
        if self.parameters.is_empty() {
            return Err("a sweep sweeps at least one parameter".into());
        }
        let mut lists = Vec::with_capacity(self.parameters.len());
        for (index, swept) in self.parameters.iter().enumerate() {
            if self.parameters[..index]
                .iter()
                .any(|other| other.parameter == swept.parameter)
            {
                return Err(format!("`{}` is swept twice", swept.parameter));
            }
            let values = swept
                .values
                .expand()
                .map_err(|error| format!("`{}`: {error}", swept.parameter))?;
            lists.push(values);
        }
        let value = |index: usize, value: &str| ParameterValue {
            parameter: self.parameters[index].parameter.clone(),
            value: value.to_owned(),
        };
        match self.combine {
            Combine::Together => {
                let count = lists[0].len();
                if lists.iter().any(|list| list.len() != count) {
                    return Err("swept together, the parameters need as many values each".into());
                }
                Ok((0..count)
                    .map(|n| {
                        lists
                            .iter()
                            .enumerate()
                            .map(|(index, list)| value(index, &list[n]))
                            .collect()
                    })
                    .collect())
            }
            Combine::All => {
                let count = lists
                    .iter()
                    .try_fold(1usize, |count, list| count.checked_mul(list.len()))
                    .filter(|&count| count <= MAX_POINTS)
                    .ok_or_else(|| format!("more than {MAX_POINTS} points"))?;
                Ok((0..count)
                    .map(|mut n| {
                        let mut point = vec![None; lists.len()];
                        for (index, list) in lists.iter().enumerate().rev() {
                            point[index] = Some(value(index, &list[n % list.len()]));
                            n /= list.len();
                        }
                        point.into_iter().flatten().collect()
                    })
                    .collect())
            }
        }
    }
}

/// A sweep as clients see it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SweepInfo {
    pub id: SweepId,
    #[serde(flatten)]
    pub sweep: Sweep,
    /// How many points it runs.
    pub points: usize,
}

/// Fields to change on a sweep; absent fields are kept.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SweepPatch {
    pub name: Option<String>,
    pub setup: Option<SetupId>,
    pub parameters: Option<Vec<SweptParameter>>,
    pub combine: Option<Combine>,
}

/// The project's sweeps. Their setups and parameters are checked by the
/// project.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Sweeps {
    pub(crate) items: Collection<SweepId, Sweep>,
}

#[cfg(feature = "openapi")]
crate::data::collection::collection_schema!(Sweeps, Sweep);

impl Sweeps {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn get(&self, id: SweepId) -> Option<&Sweep> {
        self.items.get(id)
    }

    /// Every sweep, in id order.
    pub fn iter(&self) -> impl Iterator<Item = (SweepId, &Sweep)> {
        self.items.iter()
    }

    pub fn info(&self, id: SweepId) -> Option<SweepInfo> {
        let sweep = self.get(id)?;
        Some(SweepInfo {
            id,
            sweep: sweep.clone(),
            points: sweep.points().map_or(0, |points| points.len()),
        })
    }

    pub fn infos(&self) -> Vec<SweepInfo> {
        self.items
            .ids()
            .into_iter()
            .filter_map(|id| self.info(id))
            .collect()
    }

    /// Names of the sweeps that run `setup`.
    pub fn using_setup(&self, setup: SetupId) -> Vec<String> {
        self.iter()
            .filter(|(_, sweep)| sweep.setup == setup)
            .map(|(_, sweep)| format!("sweep '{}'", sweep.name))
            .collect()
    }

    /// Names of the sweeps that sweep `parameter`.
    pub fn using_parameter(&self, parameter: &str) -> Vec<String> {
        self.iter()
            .filter(|(_, sweep)| {
                sweep
                    .parameters
                    .iter()
                    .any(|swept| swept.parameter == parameter)
            })
            .map(|(_, sweep)| format!("sweep '{}'", sweep.name))
            .collect()
    }

    /// A parameter renamed from `old` to `new`, in every sweep.
    pub(crate) fn rename_parameter(&mut self, old: &str, new: &str) {
        for id in self.items.ids() {
            let sweep = self.items.get_mut(id).expect("listed sweep");
            for swept in &mut sweep.parameters {
                if swept.parameter == old {
                    swept.parameter = new.to_owned();
                }
            }
        }
    }

    pub(crate) fn create(&mut self, mut sweep: Sweep) -> Result<SweepId, ProjectError> {
        sweep.name = self.items.check_name(&sweep.name, None)?;
        sweep.points().map_err(ProjectError::InvalidSweep)?;
        Ok(self.items.push(sweep))
    }

    /// Applies a patch, all of it or nothing.
    pub(crate) fn update(&mut self, id: SweepId, patch: SweepPatch) -> Result<(), ProjectError> {
        let mut sweep = self
            .items
            .get(id)
            .ok_or(ProjectError::SweepNotFound(id))?
            .clone();
        if let Some(name) = patch.name {
            sweep.name = self.items.check_name(&name, Some(id))?;
        }
        if let Some(setup) = patch.setup {
            sweep.setup = setup;
        }
        if let Some(parameters) = patch.parameters {
            sweep.parameters = parameters;
        }
        if let Some(combine) = patch.combine {
            sweep.combine = combine;
        }
        sweep.points().map_err(ProjectError::InvalidSweep)?;
        *self.items.get_mut(id).expect("checked above") = sweep;
        Ok(())
    }

    pub(crate) fn delete(&mut self, id: SweepId) -> Result<(), ProjectError> {
        self.items
            .remove(id)
            .map(|_| ())
            .ok_or(ProjectError::SweepNotFound(id))
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        self.items.validate_names()?;
        for (_, sweep) in self.iter() {
            sweep
                .points()
                .map_err(|error| format!("sweep '{}': {error}", sweep.name))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sweep(parameters: Vec<(&str, SweepValues)>, combine: Combine) -> Sweep {
        Sweep {
            name: "s".into(),
            setup: SetupId(0),
            parameters: parameters
                .into_iter()
                .map(|(parameter, values)| SweptParameter {
                    parameter: parameter.into(),
                    values,
                })
                .collect(),
            combine,
        }
    }

    fn table(points: &[Vec<ParameterValue>]) -> Vec<String> {
        points
            .iter()
            .map(|point| {
                point
                    .iter()
                    .map(|value| format!("{}={}", value.parameter, value.value))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect()
    }

    #[test]
    fn values_expand_from_lists_and_ranges() {
        let count = SweepValues::Count {
            from: 1.0,
            to: 2.0,
            count: 5,
            spacing: Spacing::Linear,
        };
        assert_eq!(count.expand().unwrap(), ["1", "1.25", "1.5", "1.75", "2"]);
        let decades: SweepValues =
            serde_json::from_str(r#"{ "from": 1, "to": 1000, "count": 4, "spacing": "log" }"#)
                .unwrap();
        assert_eq!(decades.expand().unwrap(), ["1", "10", "100", "1000"]);
        let through_zero = SweepValues::Count {
            from: -1.0,
            to: 1.0,
            count: 3,
            spacing: Spacing::Log,
        };
        assert!(through_zero.expand().is_err());
        // 0.1 steps land on 0.3 within rounding.
        let step = SweepValues::Step {
            from: 0.0,
            to: 0.3,
            step: 0.1,
        };
        assert_eq!(step.expand().unwrap().len(), 4);
        let down = SweepValues::Step {
            from: 3.0,
            to: 0.0,
            step: -1.5,
        };
        assert_eq!(down.expand().unwrap(), ["3", "1.5", "0"]);
        let away = SweepValues::Step {
            from: 0.0,
            to: 1.0,
            step: -1.0,
        };
        assert!(away.expand().is_err());
        assert!(SweepValues::List { list: vec![] }.expand().is_err());
        let json: SweepValues =
            serde_json::from_str(r#"{ "from": 1, "to": 3, "step": 1 }"#).unwrap();
        assert!(matches!(json, SweepValues::Step { .. }));
        let json: SweepValues = serde_json::from_str(r#"{ "list": ["w0", "2 * w0"] }"#).unwrap();
        assert!(matches!(json, SweepValues::List { .. }));
        assert!(serde_json::from_str::<SweepValues>(r#"{ "from": 1, "to": 3 }"#).is_err());
    }

    #[test]
    fn points_combine_all_values_or_step_together() {
        let list = |values: &[&str]| SweepValues::List {
            list: values.iter().map(|value| value.to_string()).collect(),
        };
        let all = sweep(
            vec![("a", list(&["1", "2"])), ("b", list(&["x", "y", "z"]))],
            Combine::All,
        );
        assert_eq!(
            table(&all.points().unwrap()),
            [
                "a=1 b=x", "a=1 b=y", "a=1 b=z", "a=2 b=x", "a=2 b=y", "a=2 b=z"
            ]
        );
        let together = sweep(
            vec![("a", list(&["1", "2"])), ("b", list(&["x", "y"]))],
            Combine::Together,
        );
        assert_eq!(table(&together.points().unwrap()), ["a=1 b=x", "a=2 b=y"]);
        let uneven = sweep(
            vec![("a", list(&["1", "2"])), ("b", list(&["x"]))],
            Combine::Together,
        );
        assert!(uneven.points().is_err());
        let twice = sweep(vec![("a", list(&["1"])), ("a", list(&["2"]))], Combine::All);
        assert!(twice.points().is_err());
        let range = |count| SweepValues::Count {
            from: 0.0,
            to: 1.0,
            count,
            spacing: Spacing::Linear,
        };
        let huge = sweep(vec![("a", range(1000)), ("b", range(1000))], Combine::All);
        assert!(huge.points().unwrap_err().contains("10000"));
    }
}
