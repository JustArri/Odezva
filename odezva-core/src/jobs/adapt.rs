//! Adaptive mesh passes: a setup's job run again with its mesh settings
//! raised by a factor each pass, until its S-parameters change by less
//! than a tolerance from one pass to the next. See
//! `book/src/design/mesh-refinement.md`.

use super::{
    JobId, JobSpec, ParameterValue, SubmitError,
    results::{Array, ArrayData, OutputData, Results},
};
use crate::data::{
    project::Project,
    setup::{SettingValue, SetupPatch},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The mesh settings a pass raises, those its solver has: each pass
/// multiplies them by the factor; one at 0 (off) stays off.
pub const RAISED: [&str; 3] = [
    "cells_per_wavelength",
    "cells_per_radius",
    "edge_refinement",
];

/// How passes go on and when they stop.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdaptSettings {
    /// What each pass multiplies the raised settings by, above 1.
    #[serde(default = "default_factor")]
    pub factor: f64,
    /// The passes have settled when every S-parameter of a pass differs
    /// from the last pass's by at most this, |ΔS| at each frequency.
    #[serde(default = "default_tolerance")]
    pub tolerance: f64,
    /// Passes run at least, the first included.
    #[serde(default = "default_min")]
    pub min_passes: usize,
    /// Passes run at most.
    #[serde(default = "default_max")]
    pub max_passes: usize,
}

fn default_factor() -> f64 {
    1.3
}

fn default_tolerance() -> f64 {
    0.02
}

fn default_min() -> usize {
    2
}

fn default_max() -> usize {
    5
}

impl Default for AdaptSettings {
    fn default() -> Self {
        Self {
            factor: default_factor(),
            tolerance: default_tolerance(),
            min_passes: default_min(),
            max_passes: default_max(),
        }
    }
}

impl AdaptSettings {
    pub fn check(&self) -> Result<(), String> {
        if !(self.factor > 1.0 && self.factor <= 4.0) {
            return Err("the factor lies above 1, up to 4".into());
        }
        if self.tolerance.is_nan() || self.tolerance <= 0.0 {
            return Err("the tolerance is above 0".into());
        }
        if self.min_passes < 2 || self.max_passes < self.min_passes || self.max_passes > 10 {
            return Err("passes run at least 2, and at most from that up to 10".into());
        }
        Ok(())
    }
}

/// A setup's job to adapt the mesh of.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Serialize, Deserialize)]
pub struct AdaptSpec {
    pub spec: JobSpec,
    #[serde(default)]
    pub settings: AdaptSettings,
}

/// Where a pass stands.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PassState {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

/// One pass: its job and the raised settings it ran with.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pass {
    pub job: JobId,
    /// The raised settings, by key, as the pass ran them.
    pub settings: BTreeMap<String, f64>,
    pub state: PassState,
    /// The largest |ΔS| from the pass before, once both are done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// How the passes ended.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdaptOutcome {
    /// The last pass changed by at most the tolerance: its settings are
    /// the ones to use.
    Settled,
    /// The most passes ran without settling.
    Unsettled,
    /// A pass failed or was cancelled.
    Stopped,
}

/// An adaptation's record.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Adaptation {
    pub settings: AdaptSettings,
    /// The setup's raised settings as it has them: the first pass's.
    pub start: BTreeMap<String, f64>,
    pub passes: Vec<Pass>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<AdaptOutcome>,
}

impl Adaptation {
    /// The raised settings of pass `index`: the start's times the factor
    /// to the pass's number.
    pub fn pass_settings(&self, index: usize) -> BTreeMap<String, f64> {
        let scale = self.settings.factor.powi(index as i32);
        self.start
            .iter()
            .map(|(key, value)| (key.clone(), round(value * scale)))
            .collect()
    }

    /// Whether the passes should stop, and how they ended; `None` to run
    /// another.
    pub fn judge(&self) -> Option<AdaptOutcome> {
        let last = self.passes.last()?;
        match last.state {
            PassState::Failed | PassState::Cancelled => return Some(AdaptOutcome::Stopped),
            PassState::Done => {}
            _ => return None,
        }
        let n = self.passes.len();
        let settled = last
            .change
            .is_some_and(|change| change <= self.settings.tolerance);
        if n >= self.settings.min_passes && settled {
            Some(AdaptOutcome::Settled)
        } else if n >= self.settings.max_passes {
            Some(AdaptOutcome::Unsettled)
        } else {
            None
        }
    }
}

/// Four significant digits: settings a user would write.
fn round(value: f64) -> f64 {
    if value == 0.0 {
        return 0.0;
    }
    let digits = 4 - value.abs().log10().ceil() as i32;
    let scale = 10f64.powi(digits);
    (value * scale).round() / scale
}

/// The raised settings `setup` runs with: its own values, or the solver's
/// defaults (`defaults`, by key) for those it leaves out. Keys the solver
/// does not have are left out.
pub fn start_settings(
    spec: &JobSpec,
    defaults: &BTreeMap<String, f64>,
) -> Result<BTreeMap<String, f64>, SubmitError> {
    let project = spec.project()?;
    let setup = project
        .setup(spec.setup)
        .ok_or_else(|| SubmitError::Snapshot(format!("no setup {}", spec.setup)))?;
    let mut start = BTreeMap::new();
    for key in RAISED {
        let Some(&default) = defaults.get(key) else {
            continue;
        };
        let value = match setup.setup.settings.get(key) {
            Some(SettingValue::Expression(info)) => info.value.constant().ok_or_else(|| {
                SubmitError::Snapshot(format!("setting '{key}' has no constant value"))
            })?,
            _ => default,
        };
        start.insert(key.to_owned(), value);
    }
    if !start.contains_key("cells_per_wavelength") {
        return Err(SubmitError::Snapshot(
            "the setup's solver has no cells_per_wavelength to raise".into(),
        ));
    }
    Ok(start)
}

/// `spec` with the setup's raised settings at `settings`.
pub fn pass_spec(spec: &JobSpec, settings: &BTreeMap<String, f64>) -> Result<JobSpec, String> {
    let mut copy: JobSpec = serde_json::to_value(spec)
        .and_then(serde_json::from_value)
        .map_err(|error| error.to_string())?;
    let project: &mut Project = &mut copy.project;
    let info = project
        .setup(spec.setup)
        .ok_or_else(|| format!("no setup {}", spec.setup))?;
    let mut setup = crate::data::field::FieldSet::map(info.setup, &mut |_, info| info.expression);
    for (key, value) in settings {
        setup
            .settings
            .insert(key.clone(), SettingValue::Expression(value.to_string()));
    }
    project
        .update_setup(
            spec.setup,
            SetupPatch {
                name: None,
                setup: Some(setup),
            },
        )
        .map_err(|error| error.to_string())?;
    Ok(copy)
}

/// A pass's raised settings as a sweep point's values, which label it in
/// the joined results.
pub fn as_values(settings: &BTreeMap<String, f64>) -> Vec<ParameterValue> {
    settings
        .iter()
        .map(|(key, value)| ParameterValue {
            parameter: key.clone(),
            value: value.to_string(),
        })
        .collect()
}

/// The largest |ΔS| between two passes' S-matrices, output by output and
/// at each frequency; `None` when they have none to compare or their
/// frequencies differ.
pub fn s_change(before: &Results<Array>, after: &Results<Array>) -> Option<f64> {
    let mut largest: Option<f64> = None;
    for result in &after.outputs {
        let OutputData::SMatrix(matrix) = &result.data else {
            continue;
        };
        let Some(old) = before.outputs.iter().find_map(|own| match &own.data {
            OutputData::SMatrix(old)
                if own.output == result.output
                    && own.copy == result.copy
                    && own.terminal == result.terminal =>
            {
                Some(old)
            }
            _ => None,
        }) else {
            continue;
        };
        if old.frequencies.data != matrix.frequencies.data {
            return None;
        }
        let (ArrayData::Complex(new), ArrayData::Complex(old)) =
            (&matrix.values.data, &old.values.data)
        else {
            continue;
        };
        if new.len() != old.len() {
            return None;
        }
        for (a, b) in new.iter().zip(old) {
            let d = *a - *b;
            let change = d.re.hypot(d.im);
            largest = Some(largest.map_or(change, |largest: f64| largest.max(change)));
        }
    }
    largest
}
