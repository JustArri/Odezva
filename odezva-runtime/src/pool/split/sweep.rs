//! Sweep jobs: a setup's job run once per point of a parameter sweep, the
//! points followed as a split job follows its parts. A point that fails
//! fails alone. See `book/src/design/parameter-sweeps.md`.

use super::{JobManager, JobsError, Part};
use crate::jobs::{
    Job, ParameterValue, PointSplit, SweepSpec,
    results::{OutputResult, Results},
    solver::check_supported,
    store::Owner,
};
use odezva_core::data::sweep::MAX_POINTS;
use std::sync::atomic::Ordering;

/// A point's values as messages show them: `w = 1.5, h = 2`.
pub(super) fn describe_values(values: &[ParameterValue]) -> String {
    values
        .iter()
        .map(|value| format!("{} = {}", value.parameter, value.value))
        .collect::<Vec<_>>()
        .join(", ")
}

impl JobManager {
    /// Runs `sweep`'s job once per point, each point a job of its own on
    /// the workers of `services` in turn (`here`, or other job services'
    /// addresses; by default this service alone), and starts following
    /// them. With `split`, each point is instead a split job here whose
    /// parts go to those workers. The sweep job's results are its points',
    /// each tagged with its point.
    pub fn sweep(
        &self,
        sweep: &SweepSpec,
        services: &[String],
        split: Option<PointSplit>,
    ) -> Result<Job, JobsError> {
        let spec = &sweep.spec;
        let failed = |message: String| JobsError::Split(message);
        if spec.excitations.is_some() || spec.band.is_some() || spec.values.is_some() {
            return Err(failed(
                "a sweep runs its setup's whole job at each point; leave out the spec's \
                 `excitations`, `band` and `values`"
                    .into(),
            ));
        }
        if sweep.points.is_empty() || sweep.points.len() > MAX_POINTS {
            return Err(failed(format!("a sweep has from 1 to {MAX_POINTS} points")));
        }
        let model = spec.model()?;
        let job = Job::queued(spec)?;
        let solver = self
            .infos
            .iter()
            .find(|info| info.id == job.solver)
            .ok_or_else(|| JobsError::NoSolver(job.solver.clone()))?;
        check_supported(&model, spec.setup, solver)?;
        // Values the parameters would not take are refused before any point
        // runs; a model they make invalid fails its point alone.
        for index in 0..sweep.points.len() {
            sweep
                .point(index)
                .project()
                .map_err(|error| failed(format!("point {index}: {error}")))?;
        }
        let runs = spec.runs(&model);
        let slots = self.slots(services, solver)?;
        let manager = self
            .me
            .upgrade()
            .ok_or_else(|| failed("the job service is stopping".into()))?;

        self.store.create(&job, spec)?;
        let mut submitted: Vec<Part> = Vec::new();
        for (index, service) in (0..sweep.points.len()).zip(slots.iter().cycle()) {
            let mut point = sweep.point(index);
            point.part_of = Some(job.id);
            // A point whose model cannot be built runs whole, to fail alone.
            let queued = match split {
                Some(split) if point.model().is_ok() => self
                    .split(&point, split.parts, services, split.by)
                    .map(|part| (part.id, None)),
                _ => self.queue_part(&point, service),
            };
            match queued {
                Ok((id, service)) => submitted.push(Part {
                    job: id,
                    excitations: runs.clone(),
                    band: None,
                    service,
                    values: point.values,
                }),
                Err(error) => {
                    self.abandon(job.id, &submitted);
                    return Err(error);
                }
            }
        }
        self.start_group(job, submitted, manager)
    }

    /// Writes a sweep job's results from its points': every finished
    /// point's outputs and diagnostics tagged with the point, their small
    /// arrays copied as `p<point>.<dataset>` and large ones left with the
    /// point; each point that did not finish named in the warnings, and
    /// the job failed if none did.
    pub(super) fn join_sweep(
        &self,
        id: crate::jobs::JobId,
        parts: &[Part],
        outcomes: &[Option<String>],
    ) -> Result<(), String> {
        if outcomes.iter().all(Option::is_some) {
            let first = outcomes[0].as_deref().unwrap_or_default();
            return Err(format!(
                "no point finished; {}",
                format_args!("{} {first}", super::describe(&parts[0], parts))
            ));
        }
        let limit = self.copy_limit.load(Ordering::Relaxed);
        let mut index = Results {
            points: parts
                .iter()
                .map(|part| part.values.clone().unwrap_or_default())
                .collect(),
            ..Results::default()
        };
        for (point, (part, outcome)) in parts.iter().zip(outcomes).enumerate() {
            if let Some(why) = outcome {
                index
                    .warnings
                    .push(format!("{} {why}", super::describe(part, parts)));
                continue;
            }
            let results = self.part_results(part)?;
            let renamed = |dataset: &str| Some(format!("p{point}.{dataset}"));
            for result in results.outputs {
                let owner = Owner::Output(result.output);
                let data = result.data.map(|_, array| {
                    let name = renamed(&array.dataset);
                    self.place(id, part, &owner, array, limit, name)
                })?;
                index.outputs.push(OutputResult {
                    point: Some(point),
                    data,
                    ..result
                });
            }
            for diagnostic in results.diagnostics {
                let owner = Owner::Diagnostic(diagnostic.id.clone());
                let mut diagnostic = diagnostic.map(|_, array| {
                    let name = renamed(&array.dataset);
                    self.place(id, part, &owner, array, limit, name)
                })?;
                diagnostic.point = Some(point);
                index.diagnostics.push(diagnostic);
            }
            for warning in results.warnings {
                index.warnings.push(format!("point {point}: {warning}"));
            }
        }
        self.store
            .save_index(id, &index)
            .map_err(|error| error.to_string())
    }
}
