//! Adaptive mesh passes: a setup's job run again and again here, its mesh
//! settings raised each pass, until its S-parameters settle. The passes
//! are the job's parts, one after another; a thread follows them as a
//! split job's are. See `book/src/design/mesh-refinement.md`.

use super::{FOLLOW_INTERVAL, JobManager, JobsError, Part, interrupted_state};
use crate::jobs::{
    Job, JobId, JobState, Phase, Progress,
    adapt::{
        AdaptOutcome, AdaptSpec, Adaptation, Pass, PassState, as_values, pass_spec, s_change,
        start_settings,
    },
    solver::check_supported,
};
use chrono::Utc;
use odezva_core::data::{output::OutputKind, setting::SettingKind};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

impl JobManager {
    /// Starts adaptive mesh passes of `request`'s setup, on this service's
    /// workers, and returns their job: running, its passes as `parts`.
    pub fn adapt(&self, request: &AdaptSpec) -> Result<Job, JobsError> {
        let failed = |message: String| JobsError::Split(message);
        let spec = &request.spec;
        request.settings.check().map_err(failed)?;
        if spec.excitations.is_some() || spec.band.is_some() || spec.values.is_some() {
            return Err(failed(
                "mesh passes run their setup's whole job; leave out the spec's `excitations`, \
                 `band` and `values`"
                    .into(),
            ));
        }
        let model = spec.model()?;
        if !model
            .outputs
            .iter()
            .any(|output| matches!(output.kind, OutputKind::SParameters { .. }))
        {
            return Err(failed(
                "mesh passes compare S-parameters; the project has no S-parameter output".into(),
            ));
        }
        let mut job = Job::queued(spec)?;
        let solver = self
            .infos
            .iter()
            .find(|info| info.id == job.solver)
            .ok_or_else(|| JobsError::NoSolver(job.solver.clone()))?;
        check_supported(&model, spec.setup, solver)?;
        let defaults: BTreeMap<String, f64> = solver
            .settings
            .iter()
            .filter_map(|setting| match setting.kind {
                SettingKind::Number { default, .. } => Some((setting.key.clone(), default)),
                SettingKind::Integer { default, .. } => Some((setting.key.clone(), default as f64)),
                SettingKind::Choice { .. } => None,
            })
            .collect();
        let start = start_settings(spec, &defaults)?;
        let record = Adaptation {
            settings: request.settings,
            start,
            passes: Vec::new(),
            outcome: None,
        };
        let manager = self
            .me
            .upgrade()
            .ok_or_else(|| failed("the job service is stopping".into()))?;

        job.adapt = true;
        job.parts = Some(Vec::new());
        job.state = JobState::Running {
            started_at: Utc::now(),
            progress: Progress {
                message: "starting pass 1".into(),
                ..Progress::new(Phase::Solving)
            },
        };
        self.store.create(&job, spec)?;
        self.store.save_adaptation(job.id, &record)?;
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut queue = self.queue.lock().unwrap();
            if queue.stopping {
                drop(queue);
                let _ = self.store.delete(job.id);
                return Err(failed("the job service is stopping".into()));
            }
            queue.active.insert(
                job.id,
                super::Active {
                    job: job.clone(),
                    cancel: cancel.clone(),
                    gpu: None,
                    running: None,
                },
            );
        }
        self.save_and_publish(&job);
        let id = job.id;
        let handle = std::thread::Builder::new()
            .name(format!("adapt-{id}"))
            .spawn(move || manager.follow_adaptation(id, record, cancel))
            .expect("failed to start an adaptation's thread");
        self.coordinators.lock().unwrap().push(handle);
        Ok(job)
    }

    /// Adaptive mesh passes' record.
    pub fn adaptation_record(&self, id: JobId) -> Result<Adaptation, JobsError> {
        let job = self.job(id)?;
        if !job.adapt {
            return Err(JobsError::Split(format!("job {id} has no mesh passes")));
        }
        Ok(self.store.adaptation(id)?)
    }

    /// Queues pass `index` of adaptation `id`, adding it to the job's parts.
    fn queue_pass(&self, id: JobId, record: &mut Adaptation, index: usize) -> Result<(), String> {
        let base = self.store.spec(id).map_err(|error| error.to_string())?;
        let settings = record.pass_settings(index);
        let mut spec = pass_spec(&base, &settings)?;
        spec.part_of = Some(id);
        // A pass's setup differs from the project's by the raised settings
        // alone, so it is outdated only as the passes' job is.
        let mut queued = Job::queued(&spec).map_err(|error| error.to_string())?;
        queued.fingerprint = Job::queued(&base)
            .map_err(|error| error.to_string())?
            .fingerprint;
        let job = self
            .enqueue(queued, &spec)
            .map_err(|error| error.to_string())?
            .id;
        let part = Part {
            job,
            excitations: Vec::new(),
            band: None,
            service: None,
            values: Some(as_values(&settings)),
        };
        record.passes.push(Pass {
            job,
            settings,
            state: PassState::Queued,
            change: None,
            error: None,
        });
        let updated = {
            let mut queue = self.queue.lock().unwrap();
            queue.active.get_mut(&id).map(|active| {
                active.job.parts.get_or_insert_default().push(part);
                active.job.clone()
            })
        };
        if let Some(job) = updated {
            self.save_and_publish(&job);
        }
        Ok(())
    }

    /// Runs adaptation `id`'s passes one after another until they settle,
    /// run out or stop, then joins their results as a sweep's points.
    fn follow_adaptation(&self, id: JobId, mut record: Adaptation, cancel: Arc<AtomicBool>) {
        let Ok(job) = self.job(id) else {
            return;
        };
        let JobState::Running { started_at, .. } = job.state else {
            return;
        };
        let save = |record: &Adaptation| {
            if let Err(error) = self.store.save_adaptation(id, record) {
                tracing::error!("saving adaptation {id} failed: {error}");
            }
        };
        let mut published = String::new();
        let mut why_failed: Option<String> = None;
        let state = loop {
            let cancelled = cancel.load(Ordering::Relaxed);
            let running = record
                .passes
                .last()
                .filter(|pass| matches!(pass.state, PassState::Queued | PassState::Running))
                .map(|pass| pass.job);
            match running {
                Some(job) => {
                    let part = Part {
                        job,
                        excitations: Vec::new(),
                        band: None,
                        service: None,
                        values: None,
                    };
                    if cancelled {
                        self.cancel_part(&part);
                    }
                    let index = record.passes.len() - 1;
                    let seen = self.part_job(&part);
                    let pass = &mut record.passes[index];
                    let before = pass.state;
                    match seen {
                        Ok(Some(found)) => match found.state {
                            JobState::Queued => {}
                            JobState::Running { .. } => pass.state = PassState::Running,
                            JobState::Finished { .. } => pass.state = PassState::Done,
                            JobState::Failed { error, .. } => {
                                pass.state = PassState::Failed;
                                pass.error = Some(error);
                            }
                            JobState::Cancelled { .. } => pass.state = PassState::Cancelled,
                        },
                        Ok(None) => {
                            pass.state = PassState::Failed;
                            pass.error = Some("was deleted".into());
                        }
                        Err(error) => {
                            pass.state = PassState::Failed;
                            pass.error = Some(error);
                        }
                    }
                    if pass.state == PassState::Done && index > 0 {
                        let compared = self
                            .store
                            .load_results(record.passes[index - 1].job)
                            .and_then(|old| {
                                self.store
                                    .load_results(record.passes[index].job)
                                    .map(|new| s_change(&old, &new))
                            });
                        let pass = &mut record.passes[index];
                        match compared {
                            Ok(Some(change)) => pass.change = Some(change),
                            Ok(None) => {
                                pass.state = PassState::Failed;
                                pass.error = Some(
                                    "its S-parameters cannot be compared with the last pass's"
                                        .into(),
                                );
                            }
                            Err(error) => {
                                pass.state = PassState::Failed;
                                pass.error = Some(format!("reading its results failed: {error}"));
                            }
                        }
                    }
                    if record.passes[index].state != before {
                        save(&record);
                    }
                }
                None if cancelled => {
                    break match self.queue.lock().unwrap().stopping {
                        true => interrupted_state(),
                        false => JobState::Cancelled {
                            finished_at: Utc::now(),
                        },
                    };
                }
                None => {
                    if let Some(outcome) = record.judge() {
                        record.outcome = Some(outcome);
                        save(&record);
                        if outcome == AdaptOutcome::Stopped {
                            let last = record.passes.last();
                            why_failed = Some(format!(
                                "pass {} {}",
                                record.passes.len(),
                                last.and_then(|pass| pass.error.clone())
                                    .unwrap_or_else(|| "was cancelled".into())
                            ));
                        }
                        self.progress(id, &Progress::new(Phase::PostProcessing));
                        break self.join_passes(id, &record, started_at, why_failed.take());
                    }
                    let index = record.passes.len();
                    if let Err(error) = self.queue_pass(id, &mut record, index) {
                        record.outcome = Some(AdaptOutcome::Stopped);
                        save(&record);
                        break JobState::Failed {
                            finished_at: Utc::now(),
                            error: format!("pass {} could not start: {error}", index + 1),
                        };
                    }
                    save(&record);
                }
            }
            let message = summary(&record);
            if message != published {
                self.progress(
                    id,
                    &Progress {
                        message: message.clone(),
                        ..Progress::new(Phase::Solving)
                    },
                );
                published = message;
            }
            std::thread::sleep(FOLLOW_INTERVAL);
        };
        if record.outcome.is_none() {
            for pass in &mut record.passes {
                if matches!(pass.state, PassState::Queued | PassState::Running) {
                    pass.state = PassState::Cancelled;
                }
            }
            record.outcome = Some(AdaptOutcome::Stopped);
            save(&record);
        }
        let mut job = self
            .queue
            .lock()
            .unwrap()
            .active
            .get(&id)
            .map(|active| active.job.clone())
            .unwrap_or(job);
        job.state = state;
        self.save(&job);
        self.queue.lock().unwrap().active.remove(&id);
        self.publish_job(&job);
    }

    /// The adaptation's results: its passes' as a sweep's points. Stopped
    /// by a failed pass, it fails, the passes before it kept as parts.
    fn join_passes(
        &self,
        id: JobId,
        record: &Adaptation,
        started_at: chrono::DateTime<Utc>,
        failed: Option<String>,
    ) -> JobState {
        let parts: Vec<Part> = record
            .passes
            .iter()
            .map(|pass| Part {
                job: pass.job,
                excitations: Vec::new(),
                band: None,
                service: None,
                values: Some(as_values(&pass.settings)),
            })
            .collect();
        let outcomes: Vec<Option<String>> = record
            .passes
            .iter()
            .map(|pass| match pass.state {
                PassState::Done => None,
                _ => Some(
                    pass.error
                        .clone()
                        .unwrap_or_else(|| "did not finish".into()),
                ),
            })
            .collect();
        let joined = self.join_sweep(id, &parts, &outcomes);
        match (failed, joined) {
            (Some(error), _) | (None, Err(error)) => JobState::Failed {
                finished_at: Utc::now(),
                error,
            },
            (None, Ok(())) => JobState::Finished {
                started_at,
                finished_at: Utc::now(),
            },
        }
    }
}

/// Passes so far as progress shows them: `pass 3 of up to 5 · ΔS 0.031`.
fn summary(record: &Adaptation) -> String {
    let n = record.passes.len();
    let change = record
        .passes
        .iter()
        .rev()
        .find_map(|pass| pass.change)
        .map(|change| format!(" · last |ΔS| {change:.3}"))
        .unwrap_or_default();
    format!(
        "pass {n} of up to {} · tolerance {}{change}",
        record.settings.max_passes, record.settings.tolerance
    )
}
