//! Split jobs: one job's runs divided into parts, each a job of its own,
//! followed by a thread that joins their results once all have finished.
//! See `book/src/design/split-jobs.md`.

use super::{Active, JobManager, JobsError, PROGRESS_INTERVAL, interrupted_state};
use crate::jobs::{
    Job, JobId, JobSpec, JobState, Part, Phase, Progress,
    network::join_columns,
    results::{Array, ArrayRef, Location, OutputData, OutputResult, Results, SMatrix},
    solver::check_supported,
    store::{Owner, StoreError},
};
use chrono::Utc;
use odezva_core::data::excitation::ExcitationId;
use std::{
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// Bytes: by default, a part's arrays up to 1 MB are copied into its split
/// job.
pub(super) const COPY_LIMIT: u64 = 1 << 20;

/// How often a split job looks at its parts.
const FOLLOW_INTERVAL: Duration = Duration::from_millis(20);

impl JobManager {
    /// Sets the size up to which a part's arrays are copied into its split
    /// job, in bytes.
    pub fn set_copy_limit(&self, bytes: u64) {
        self.copy_limit.store(bytes, Ordering::Relaxed);
    }

    /// Splits the job of `spec` into `parts` parts, by default one per
    /// worker, each running some of its setup's excitations, and starts
    /// following them. Never more parts than excitations.
    pub fn split(&self, spec: &JobSpec, parts: Option<usize>) -> Result<Job, JobsError> {
        if spec.excitations.is_some() {
            return Err(JobsError::Split(
                "a split job runs every excitation of its setup; leave out `excitations`".into(),
            ));
        }
        if parts == Some(0) {
            return Err(JobsError::Split("a split job has at least one part".into()));
        }
        let model = spec.model()?;
        let mut job = Job::queued(spec)?;
        let solver = self
            .infos
            .iter()
            .find(|info| info.id == job.solver)
            .ok_or_else(|| JobsError::NoSolver(job.solver.clone()))?;
        check_supported(&model, spec.setup, solver)?;
        let runs = spec.runs(&model);
        if runs.is_empty() {
            return Err(JobsError::Split(
                "the setup solves its excitations together, in one run, so it has no runs to \
                 split"
                    .into(),
            ));
        }
        let count = parts.unwrap_or(self.worker_count).clamp(1, runs.len());
        let manager = self
            .me
            .upgrade()
            .ok_or_else(|| JobsError::Split("the job service is stopping".into()))?;

        self.store.create(&job, spec)?;
        let mut submitted: Vec<Part> = Vec::new();
        for excitations in divide(&runs, count) {
            let queued = spec
                .part(excitations.clone())
                .map_err(JobsError::from)
                .and_then(|part_spec| {
                    let mut part = Job::queued(&part_spec)?;
                    part.part_of = Some(job.id);
                    self.enqueue(part, &part_spec)
                });
            match queued {
                Ok(part) => submitted.push(Part {
                    job: part.id,
                    excitations,
                }),
                Err(error) => {
                    self.abandon(job.id, &submitted);
                    return Err(error);
                }
            }
        }
        job.parts = Some(submitted.clone());
        job.state = JobState::Running {
            started_at: Utc::now(),
            progress: progress(0, submitted.len(), 0.0),
        };
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut queue = self.queue.lock().unwrap();
            if queue.stopping {
                drop(queue);
                self.abandon(job.id, &submitted);
                return Err(JobsError::Split("the job service is stopping".into()));
            }
            queue.active.insert(
                job.id,
                Active {
                    job: job.clone(),
                    cancel: cancel.clone(),
                },
            );
        }
        self.save_and_publish(&job);
        let id = job.id;
        let handle = std::thread::Builder::new()
            .name(format!("split-{id}"))
            .spawn(move || manager.follow(id, cancel))
            .expect("failed to start a split job's thread");
        self.coordinators.lock().unwrap().push(handle);
        Ok(job)
    }

    /// Cancels and removes the parts of a split job that could not start,
    /// and the job itself.
    fn abandon(&self, id: JobId, parts: &[Part]) {
        for part in parts {
            let _ = self.cancel(part.job);
        }
        for part in parts {
            while self.queue.lock().unwrap().active.contains_key(&part.job) {
                std::thread::sleep(FOLLOW_INTERVAL);
            }
            let _ = self.store.delete(part.job);
            self.publish_deleted(part.job);
        }
        let _ = self.store.delete(id);
    }

    /// Follows a split job's parts until all have ended, then joins their
    /// results, or ends it as the first part that did not finish ended.
    fn follow(&self, id: JobId, cancel: Arc<AtomicBool>) {
        let Ok(mut job) = self.job(id) else {
            return;
        };
        let parts = job.parts.clone().unwrap_or_default();
        let JobState::Running { started_at, .. } = job.state else {
            return;
        };
        let mut published: Option<(Instant, Progress)> = None;
        // The first part to end unfinished, before the others are cancelled.
        let mut failed: Option<String> = None;
        job.state = loop {
            let states: Vec<Result<Job, JobsError>> =
                parts.iter().map(|part| self.job(part.job)).collect();
            let cancelled = cancel.load(Ordering::Relaxed);
            let found = states.iter().zip(&parts).find_map(|(state, part)| {
                let why = match state {
                    Err(_) => "was deleted".to_owned(),
                    Ok(Job {
                        state: JobState::Failed { error, .. },
                        ..
                    }) => format!("failed: {error}"),
                    Ok(Job {
                        state: JobState::Cancelled { .. },
                        ..
                    }) => "was cancelled".to_owned(),
                    Ok(_) => return None,
                };
                Some(format!(
                    "the part running excitations {} {why}",
                    list(&part.excitations)
                ))
            });
            if failed.is_none() && !cancelled {
                failed = found;
            }
            let ended = |state: &Result<Job, JobsError>| {
                state.as_ref().is_ok_and(Job::is_finished) || state.is_err()
            };
            if cancelled || failed.is_some() {
                for state in states.iter().flatten() {
                    if !state.is_finished() {
                        let _ = self.cancel(state.id);
                    }
                }
                if states.iter().all(ended) {
                    break match failed.take() {
                        _ if cancelled && self.queue.lock().unwrap().stopping => {
                            interrupted_state()
                        }
                        _ if cancelled => JobState::Cancelled {
                            finished_at: Utc::now(),
                        },
                        Some(error) => JobState::Failed {
                            finished_at: Utc::now(),
                            error,
                        },
                        None => unreachable!("failed or cancelled"),
                    };
                }
            } else if states.iter().all(|state| {
                matches!(
                    state,
                    Ok(Job {
                        state: JobState::Finished { .. },
                        ..
                    })
                )
            }) {
                self.progress(id, &Progress::new(Phase::PostProcessing));
                break match self.join(id, &parts) {
                    Ok(()) => JobState::Finished {
                        started_at,
                        finished_at: Utc::now(),
                    },
                    Err(error) => JobState::Failed {
                        finished_at: Utc::now(),
                        error: format!("joining the parts failed: {error}"),
                    },
                };
            } else {
                let done = states.iter().filter(|state| ended(state)).count();
                let fraction = states
                    .iter()
                    .map(|state| match state {
                        Ok(Job {
                            state: JobState::Running { progress, .. },
                            ..
                        }) => progress.fraction.unwrap_or(0.0),
                        Ok(Job {
                            state: JobState::Queued,
                            ..
                        }) => 0.0,
                        _ => 1.0,
                    })
                    .sum::<f64>()
                    / parts.len() as f64;
                let now = progress(done, parts.len(), fraction);
                let due = published.as_ref().is_none_or(|(time, last)| {
                    last.message != now.message
                        || (last.fraction != now.fraction && time.elapsed() >= PROGRESS_INTERVAL)
                });
                if due {
                    self.progress(id, &now);
                    published = Some((Instant::now(), now));
                }
            }
            std::thread::sleep(FOLLOW_INTERVAL);
        };
        // Saved before it leaves the active jobs, as a worker does.
        self.save(&job);
        self.queue.lock().unwrap().active.remove(&id);
        self.publish_job(&job);
    }

    /// Writes a split job's results from its finished parts': the joined
    /// S-matrices, and each part's runs, their small arrays copied and
    /// large ones left with the part.
    fn join(&self, id: JobId, parts: &[Part]) -> Result<(), String> {
        let text = |error: StoreError| error.to_string();
        let indexes: Vec<Results<ArrayRef>> = parts
            .iter()
            .map(|part| self.store.results(part.job))
            .collect::<Result<_, _>>()
            .map_err(text)?;
        let mut warnings: Vec<String> = Vec::new();
        let mut whole = Vec::new();
        for result in indexes[0]
            .outputs
            .iter()
            .filter(|result| result.terminal.is_none())
        {
            let data = if let OutputData::SMatrix(_) = result.data {
                let mut matrices = Vec::with_capacity(parts.len());
                for (part, index) in parts.iter().zip(&indexes) {
                    let own = index
                        .outputs
                        .iter()
                        .find(|own| {
                            own.output == result.output
                                && own.copy == result.copy
                                && own.terminal.is_none()
                        })
                        .ok_or_else(|| format!("a part has no '{}'", result.name))?;
                    match self.load_output(part.job, own).map_err(text)? {
                        OutputData::SMatrix(matrix) => matrices.push(matrix),
                        _ => return Err(format!("a part's '{}' is not an S-matrix", result.name)),
                    }
                }
                let matrices: Vec<&SMatrix<Array>> = matrices.iter().collect();
                OutputData::SMatrix(join_columns(&matrices)?)
            } else {
                warnings.push(format!(
                    "'{}' comes from the first part alone: only S-matrices are joined",
                    result.name
                ));
                self.load_output(parts[0].job, result).map_err(text)?
            };
            whole.push(OutputResult {
                output: result.output,
                name: result.name.clone(),
                copy: result.copy,
                terminal: None,
                data,
            });
        }
        let dir = self.store.data_dir(id).map_err(text)?;
        let mut index = crate::files::write_results(
            &dir,
            Results {
                outputs: whole,
                ..Results::default()
            },
        )
        .map_err(|error| error.to_string())?;

        let limit = self.copy_limit.load(Ordering::Relaxed);
        let mut outputs = Vec::new();
        let mut diagnostics = Vec::new();
        for (number, (part, results)) in parts.iter().zip(indexes).enumerate() {
            let place =
                |owner: &Owner, array: ArrayRef| self.place(id, part.job, owner, array, limit);
            for result in results.outputs {
                if result.terminal.is_none() {
                    continue;
                }
                let owner = Owner::Output(result.output);
                outputs.push(OutputResult {
                    data: result.data.map(|_, array| place(&owner, array))?,
                    ..result
                });
            }
            for diagnostic in results.diagnostics {
                // The whole job's diagnostics, such as its mesh, are alike in
                // every part.
                if diagnostic.terminal.is_none() && number > 0 {
                    continue;
                }
                let owner = Owner::Diagnostic(diagnostic.id.clone());
                diagnostics.push(diagnostic.map(|_, array| place(&owner, array))?);
            }
            for warning in results.warnings {
                if !warnings.contains(&warning) {
                    warnings.push(warning);
                }
            }
        }
        outputs.append(&mut index.outputs);
        index.outputs = outputs;
        index.diagnostics = diagnostics;
        index.warnings = warnings;
        self.store.save_index(id, &index).map_err(text)
    }

    /// One output of a job with its arrays loaded.
    fn load_output(
        &self,
        job: JobId,
        result: &OutputResult<ArrayRef>,
    ) -> Result<OutputData<Array>, StoreError> {
        let owner = Owner::Output(result.output);
        result
            .data
            .clone()
            .map(|_, array: ArrayRef| self.store.dataset(job, &owner, &array.dataset))
    }

    /// A part's array in its split job: copied there when small, else
    /// left with the part.
    fn place(
        &self,
        group: JobId,
        part: JobId,
        owner: &Owner,
        array: ArrayRef,
        limit: u64,
    ) -> Result<ArrayRef, String> {
        let source = self.store.dataset_path(part, owner, &array);
        let size = fs::metadata(&source)
            .map_err(|error| format!("reading {}: {error}", array.dataset))?
            .len();
        if size > limit {
            return Ok(ArrayRef {
                location: Some(Location { job: part }),
                ..array
            });
        }
        let target = self.store.dataset_path(group, owner, &array);
        if let Some(dir) = target.parent() {
            fs::create_dir_all(dir).map_err(|error| error.to_string())?;
        }
        fs::copy(&source, &target)
            .map_err(|error| format!("copying {}: {error}", array.dataset))?;
        Ok(array)
    }
}

/// `runs` in `count` parts in order, their sizes differing by one at most.
fn divide(runs: &[ExcitationId], count: usize) -> Vec<Vec<ExcitationId>> {
    let (size, extra) = (runs.len() / count, runs.len() % count);
    let mut rest = runs;
    (0..count)
        .map(|index| {
            let (part, after) = rest.split_at(size + usize::from(index < extra));
            rest = after;
            part.to_vec()
        })
        .collect()
}

fn progress(done: usize, count: usize, fraction: f64) -> Progress {
    Progress {
        fraction: Some(fraction),
        message: format!("{done} of {count} parts ended"),
        ..Progress::new(Phase::Solving)
    }
}

fn list(excitations: &[ExcitationId]) -> String {
    excitations
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        jobs::{
            results::{ArrayData, Complex},
            solver::Solver,
            store::JobStore,
            test_solver::{TestKind, TestSolver},
        },
        pool::split::Owner,
    };
    use odezva_core::data::{
        domain::{Dimension, Face},
        excitation::{ExcitationInput, ExcitationKind},
        geometry::Point,
        material::MaterialId,
        object::{ObjectInput, Shape},
        output::{Component, MonitorField, OutputInput, OutputKind, ProbeField, Sampling},
        project::Project,
        setup::{SetupId, SetupInput, SolverSetup},
        units::{Interval, Units},
    };
    use std::path::PathBuf;
    use tokio::sync::broadcast;

    /// A line between two ports, with a probe, a time monitor and
    /// S-parameters, and one setup of `solver`.
    fn project(solver: SolverSetup<String>, reference: Option<&str>) -> Project {
        let mut project = Project::new(
            "split".into(),
            Dimension::One,
            Units::default(),
            Interval::new("1".into(), "10".into()),
        )
        .unwrap();
        project
            .create_object(ObjectInput::new(
                "line",
                MaterialId(0),
                Shape::interval("0", "100"),
            ))
            .unwrap();
        for (name, face) in [("p1", Face::ZMin), ("p2", Face::ZMax)] {
            let mut kind = ExcitationKind::port(face);
            if let ExcitationKind::WaveguidePort {
                reference_impedance,
                ..
            } = &mut kind
            {
                *reference_impedance = reference.map(str::to_owned);
            }
            project
                .create_excitation(ExcitationInput {
                    placing: Default::default(),
                    name: name.into(),
                    signal: None,
                    kind,
                })
                .unwrap();
        }
        for (name, kind) in [
            (
                "probe",
                OutputKind::FieldProbe {
                    field: ProbeField::E,
                    component: Component::X,
                    position: Point::z("30".into()),
                    band: None,
                    conversion: None,
                },
            ),
            (
                "movie",
                OutputKind::FieldMonitor {
                    field: MonitorField::E,
                    at: Sampling::Times {
                        start: "0".into(),
                        end: Some("0.2".into()),
                        every: Some("20".into()),
                    },
                    region: None,
                    precision: Default::default(),
                },
            ),
            (
                "S",
                OutputKind::SParameters {
                    ports: None,
                    conversion: None,
                },
            ),
        ] {
            project
                .create_output(OutputInput {
                    placing: Default::default(),
                    name: name.into(),
                    kind,
                })
                .unwrap();
        }
        project
            .create_setup(SetupInput {
                name: "setup".into(),
                setup: solver,
            })
            .unwrap();
        project
    }

    fn spec(project: &Project) -> JobSpec {
        JobSpec::new(project, SetupId(0), None).unwrap()
    }

    struct Fixture {
        root: PathBuf,
        manager: Arc<JobManager>,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            self.manager.stop();
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn start(solver: Arc<dyn Solver>, workers: usize) -> Fixture {
        let root = std::env::temp_dir().join(format!("odezva-split-{}", uuid::Uuid::new_v4()));
        let (notifications, _) = broadcast::channel(1024);
        let manager = JobManager::start(
            JobStore::open(&root).unwrap(),
            vec![solver],
            workers,
            notifications,
        )
        .unwrap();
        Fixture { root, manager }
    }

    fn test_solver(step_ms: u64) -> Arc<dyn Solver> {
        Arc::new(
            TestSolver::new(TestKind::TimeDomain).with_step_delay(Duration::from_millis(step_ms)),
        )
    }

    /// Waits until the job has ended, for at most twenty seconds.
    fn ended(manager: &JobManager, id: JobId) -> Job {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let job = manager.job(id).unwrap();
            if job.is_finished() {
                return job;
            }
            assert!(Instant::now() < deadline, "job stuck in {:?}", job.state);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn finished(manager: &JobManager, id: JobId) -> Job {
        let job = ended(manager, id);
        assert!(
            matches!(job.state, JobState::Finished { .. }),
            "{:?}",
            job.state
        );
        job
    }

    fn s_values(manager: &JobManager, id: JobId) -> Vec<Complex> {
        let results = manager.store().load_results(id).unwrap();
        let matrix = results
            .outputs
            .iter()
            .find_map(|result| match &result.data {
                OutputData::SMatrix(matrix) => Some(matrix),
                _ => None,
            })
            .expect("an S-matrix");
        assert!(matrix.driven.is_empty());
        match &matrix.values.data {
            ArrayData::Complex(values) => values.clone(),
            _ => panic!("complex S"),
        }
    }

    fn worst(a: &[Complex], b: &[Complex]) -> f64 {
        assert_eq!(a.len(), b.len());
        a.iter()
            .zip(b)
            .map(|(a, b)| (*a - *b).abs())
            .fold(0.0, f64::max)
    }

    #[test]
    fn a_split_job_joins_its_parts_into_the_whole_jobs_results() {
        let fixture = start(test_solver(0), 2);
        let manager = &fixture.manager;
        // Everything left with the parts but what is joined.
        manager.set_copy_limit(0);
        let project = project(
            SolverSetup::new("test_time_domain").with_diagnostic("steps"),
            None,
        );
        let whole = manager.submit(&spec(&project)).unwrap();
        let group = manager.split(&spec(&project), None).unwrap();
        let parts = group.parts.clone().unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].excitations, [ExcitationId(0)]);
        assert_eq!(parts[1].excitations, [ExcitationId(1)]);
        for part in &parts {
            let part = manager.job(part.job).unwrap();
            assert_eq!(part.part_of, Some(group.id));
        }
        finished(manager, whole.id);
        let group = finished(manager, group.id);
        assert!(group.parts.is_some());

        let store = manager.store();
        let (joined, alone) = (
            store.results(group.id).unwrap(),
            store.results(whole.id).unwrap(),
        );
        let listed = |results: &Results<ArrayRef>| {
            let mut listed: Vec<_> = results
                .outputs
                .iter()
                .map(|result| (result.output, result.terminal))
                .collect();
            listed.sort_by_key(|(output, terminal)| (output.0, terminal.map(|t| t.excitation.0)));
            listed
        };
        assert_eq!(listed(&joined), listed(&alone));
        assert_eq!(joined.diagnostics.len(), alone.diagnostics.len());
        assert!(worst(&s_values(manager, group.id), &s_values(manager, whole.id)) < 1e-12);

        // A run's arrays stay with its part, and read the same through the
        // split job.
        for result in joined
            .outputs
            .iter()
            .filter(|result| result.terminal.is_some())
        {
            let owner = Owner::Output(result.output);
            let same = alone
                .outputs
                .iter()
                .find(|own| own.output == result.output && own.terminal == result.terminal)
                .unwrap();
            for ((_, array), (_, own)) in result.data.arrays().into_iter().zip(same.data.arrays()) {
                let location = array.location.as_ref().expect("left with its part");
                assert_eq!(
                    location.job,
                    parts[result.terminal.unwrap().excitation.0].job
                );
                assert_eq!(
                    store.dataset(group.id, &owner, &array.dataset).unwrap(),
                    store.dataset(whole.id, &owner, &own.dataset).unwrap()
                );
            }
        }
        // The joined S-matrix is the split job's own.
        let s = joined
            .outputs
            .iter()
            .find(|result| result.terminal.is_none())
            .unwrap();
        assert!(
            s.data
                .arrays()
                .iter()
                .all(|(_, array)| array.location.is_none())
        );

        // A part goes with its split job only.
        assert!(matches!(
            manager.delete(parts[0].job),
            Err(JobsError::InGroup { .. })
        ));
        let again = manager.rerun(group.id).unwrap();
        assert_eq!(again.parts.as_ref().map(Vec::len), Some(2));
        finished(manager, again.id);
        manager.delete(group.id).unwrap();
        for part in &parts {
            assert!(manager.job(part.job).is_err());
        }
    }

    #[test]
    fn small_arrays_are_copied_into_the_split_job() {
        let fixture = start(test_solver(0), 1);
        let manager = &fixture.manager;
        let project = project(SolverSetup::new("test_time_domain"), None);
        // One worker, but two parts asked for.
        let group = manager.split(&spec(&project), Some(2)).unwrap();
        let group = finished(manager, group.id);
        let parts = group.parts.unwrap();
        let joined = manager.store().results(group.id).unwrap();
        assert!(joined.outputs.iter().all(|result| {
            result
                .data
                .arrays()
                .iter()
                .all(|(_, array)| array.location.is_none())
        }));
        // Copied, so they outlive the parts' own files.
        for part in &parts {
            fs::remove_dir_all(fixture.root.join(part.job.to_string())).unwrap();
        }
        for result in &joined.outputs {
            let owner = Owner::Output(result.output);
            for (_, array) in result.data.arrays() {
                manager
                    .store()
                    .dataset(group.id, &owner, &array.dataset)
                    .unwrap();
            }
        }
    }

    #[test]
    fn a_part_that_ends_early_ends_its_split_job() {
        let fixture = start(test_solver(20), 2);
        let manager = &fixture.manager;
        let project = project(SolverSetup::new("test_time_domain"), None);

        let group = manager.split(&spec(&project), None).unwrap();
        let parts = group.parts.unwrap();
        manager.cancel(parts[1].job).unwrap();
        let ended_group = ended(manager, group.id);
        let JobState::Failed { error, .. } = &ended_group.state else {
            panic!("{:?}", ended_group.state);
        };
        assert!(error.contains("excitations 1 was cancelled"), "{error}");
        assert!(matches!(
            manager.job(parts[0].job).unwrap().state,
            JobState::Cancelled { .. }
        ));

        let group = manager.split(&spec(&project), None).unwrap();
        manager.cancel(group.id).unwrap();
        assert!(matches!(
            ended(manager, group.id).state,
            JobState::Cancelled { .. }
        ));
        for part in group.parts.unwrap() {
            assert!(matches!(
                manager.job(part.job).unwrap().state,
                JobState::Cancelled { .. }
            ));
        }
        // A split job is no solver's load: two parts, two workers.
        let group = manager.split(&spec(&project), None).unwrap();
        assert_eq!(manager.load().0 + manager.load().1, 2);
        manager.cancel(group.id).unwrap();
        ended(manager, group.id);
    }

    #[test]
    fn a_split_job_needs_runs_to_split() {
        let fixture = start(test_solver(0), 2);
        let manager = &fixture.manager;
        let project = project(SolverSetup::new("test_time_domain"), None);
        let part = spec(&project).part(vec![ExcitationId(0)]).unwrap();
        assert!(matches!(
            manager.split(&part, None),
            Err(JobsError::Split(_))
        ));
        assert!(matches!(
            manager.split(&spec(&project), Some(0)),
            Err(JobsError::Split(_))
        ));
        // Never more parts than runs.
        let group = manager.split(&spec(&project), Some(5)).unwrap();
        assert_eq!(group.parts.as_ref().map(Vec::len), Some(2));
        finished(manager, group.id);
    }

    /// The 1D FDTD referred to 50 Ω, so the join must renormalize. It shows
    /// the results are right, not that splitting is faster: a 1D run takes
    /// milliseconds, less than following the parts.
    #[test]
    fn a_split_fdtd_job_gives_the_whole_jobs_s_matrix() {
        let fixture = start(Arc::new(odezva_solvers_1d::fdtd_1d::Fdtd1d), 2);
        let manager = &fixture.manager;
        let project = project(
            SolverSetup::new("fdtd_1d")
                .with("cells_per_wavelength", "30")
                .with("min_cell_size", "0.01"),
            Some("50"),
        );
        let whole = manager.submit(&spec(&project)).unwrap();
        let group = manager.split(&spec(&project), None).unwrap();
        finished(manager, whole.id);
        finished(manager, group.id);
        let (joined, alone) = (s_values(manager, group.id), s_values(manager, whole.id));
        // Not a delay: 50 Ω references on a 377 Ω line reflect.
        assert!(alone.iter().any(|s| s.abs() > 0.1 && s.abs() < 0.9));
        assert!(
            worst(&joined, &alone) < 1e-9,
            "off by {}",
            worst(&joined, &alone)
        );
    }
}
