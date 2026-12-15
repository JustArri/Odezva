use super::{
    Job, JobSpec, JobState, Phase, SubmitError,
    results::{ArrayData, Complex, Dtype, OutputData},
    solver::{JobError, RunContext, run_job},
    store::{JobStore, StoreError},
    test_solver::TestSolver,
};
use crate::data::{
    capability::SolverKind,
    domain::{Dimension, Face},
    excitation::{ExcitationInput, ExcitationKind},
    material::MaterialId,
    model::IssueCode,
    object::{ObjectInput, Shape},
    output::{Component, MonitorField, OutputInput, OutputKind, ProbeField, Sampling},
    project::{Project, ProjectId},
    setup::{Mesh, SetupId, SetupInput, SolverSetup, StopCriterion},
    units::{Interval, Units},
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

fn mesh() -> Mesh<String> {
    Mesh {
        cells_per_wavelength: "20".into(),
        min_cell_size: "0.01".into(),
    }
}

/// A slab between two ports, with a probe, a time monitor and S-parameters,
/// and a time-domain setup (id 0) and a frequency-domain one (id 1).
fn project() -> Project {
    let mut project = Project::new(
        "jobs".into(),
        Dimension::One,
        Units::default(),
        Interval::new("1".into(), "10".into()),
    )
    .unwrap();
    project
        .create_object(ObjectInput::new(
            "slab",
            MaterialId(0),
            Shape::interval("0", "5"),
        ))
        .unwrap();
    for (name, face) in [("p1", Face::ZMin), ("p2", Face::ZMax)] {
        project
            .create_excitation(ExcitationInput {
                name: name.into(),
                signal: None,
                kind: ExcitationKind::port(face),
            })
            .unwrap();
    }
    for (name, kind) in [
        (
            "probe",
            OutputKind::FieldProbe {
                field: ProbeField::E,
                component: Component::X,
                position: "2".into(),
            },
        ),
        (
            "movie",
            OutputKind::FieldMonitor {
                field: MonitorField::E,
                at: Sampling::Times {
                    start: "0".into(),
                    end: "1".into(),
                    step: "0.25".into(),
                },
            },
        ),
        ("S", OutputKind::SParameters { ports: None }),
    ] {
        project
            .create_output(OutputInput {
                name: name.into(),
                kind,
            })
            .unwrap();
    }
    project
        .create_setup(SetupInput {
            name: "td".into(),
            setup: SolverSetup::TimeDomain {
                frequency_points: None,
                mesh: mesh(),
                stop: StopCriterion::EnergyDecay {
                    level_db: "-40".into(),
                },
                excitations: None,
            },
        })
        .unwrap();
    project
        .create_setup(SetupInput {
            name: "fd".into(),
            setup: SolverSetup::FrequencyDomain {
                mesh: mesh(),
                points: "11".into(),
                excitations: None,
            },
        })
        .unwrap();
    project
}

const TD: SetupId = SetupId(0);
const FD: SetupId = SetupId(1);

#[test]
fn submitting_checks_the_setup_and_copies_the_project() {
    let mut project = project();
    assert!(matches!(
        JobSpec::new(&project, SetupId(7)),
        Err(SubmitError::SetupNotFound(_))
    ));
    // The frequency-domain solver cannot record a time monitor.
    let Err(SubmitError::NotRunnable { issues }) = JobSpec::new(&project, FD) else {
        panic!("the frequency-domain setup should not run");
    };
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].code, IssueCode::Unsupported);

    let spec = JobSpec::new(&project, TD).unwrap();
    let job = Job::queued(ProjectId::random(), &project, &spec);
    assert_eq!(
        (job.setup_name.as_str(), job.solver, &job.state),
        ("td", SolverKind::TimeDomain, &JobState::Queued)
    );

    // The snapshot is the project, survives JSON and does not follow later
    // edits.
    assert_eq!(spec.project.fingerprint(), job.fingerprint);
    let spec: JobSpec = serde_json::from_str(&serde_json::to_string(&spec).unwrap()).unwrap();
    assert_eq!(spec.project.fingerprint(), job.fingerprint);
    project.set_name("renamed".into()).unwrap();
    assert_eq!(spec.project.name(), "jobs");
    assert_ne!(project.fingerprint(), job.fingerprint);
}

#[test]
fn the_test_solver_produces_results_per_excitation() {
    let spec = JobSpec::new(&project(), TD).unwrap();
    let phases = Mutex::new(Vec::new());
    let mut context = RunContext::new(Arc::default(), |progress| {
        phases.lock().unwrap().push(progress.phase);
    });
    let results = run_job(
        &spec,
        &TestSolver::new(SolverKind::TimeDomain),
        &mut context,
    )
    .unwrap();
    drop(context);

    let summary: Vec<_> = results
        .outputs
        .iter()
        .map(|result| (result.name.as_str(), result.excitation.map(|id| id.0)))
        .collect();
    assert_eq!(
        summary,
        [
            ("probe", Some(0)),
            ("movie", Some(0)),
            ("probe", Some(1)),
            ("movie", Some(1)),
            ("S", None),
        ]
    );
    let OutputData::FieldSeries(movie) = &results.outputs[1].data else {
        panic!("field series expected");
    };
    // 0, 0.25, …, 1 ns.
    assert_eq!(movie.x.shape, [5, 51]);
    assert_eq!(movie.times.unit, "s");
    let OutputData::SMatrix(s) = &results.outputs[4].data else {
        panic!("S-matrix expected");
    };
    assert_eq!(s.values.shape, [1001, 2, 2]);
    // Ports without a reference impedance use their own line's.
    assert_eq!(s.reference_impedances, [376.730_313_668; 2]);

    let phases = phases.into_inner().unwrap();
    assert_eq!(phases.first(), Some(&Phase::Preparing));
    assert_eq!(phases.last(), Some(&Phase::PostProcessing));

    let error = run_job(
        &spec,
        &TestSolver::new(SolverKind::FrequencyDomain),
        &mut RunContext::detached(),
    )
    .unwrap_err();
    assert!(matches!(error, JobError::WrongSolver { .. }), "{error}");
}

#[test]
fn a_cancelled_job_stops_without_results() {
    let spec = JobSpec::new(&project(), TD).unwrap();
    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = cancelled.clone();
    let mut steps = 0;
    let mut context = RunContext::new(cancelled, move |progress| {
        if progress.phase == Phase::Solving {
            steps += 1;
            if steps == 3 {
                flag.store(true, Ordering::Relaxed);
            }
        }
    });
    let solver = TestSolver::new(SolverKind::TimeDomain).with_step_delay(Duration::ZERO);
    let error = run_job(&spec, &solver, &mut context).unwrap_err();
    assert!(error.is_cancelled());
}

#[test]
fn the_store_keeps_jobs_and_results() {
    let root = std::env::temp_dir().join(format!("odezva-jobs-{}", uuid::Uuid::new_v4()));
    let store = JobStore::open(&root).unwrap();
    let project = project();
    let spec = JobSpec::new(&project, TD).unwrap();
    let mut job = Job::queued(ProjectId::random(), &project, &spec);
    store.create(&job, &spec).unwrap();
    assert!(matches!(
        store.results(job.id),
        Err(StoreError::NoResults(_))
    ));

    let results = run_job(
        &spec,
        &TestSolver::new(SolverKind::TimeDomain),
        &mut RunContext::detached(),
    )
    .unwrap();
    let index = store.save_results(job.id, results.clone()).unwrap();
    assert_eq!(store.results(job.id).unwrap(), index);

    // Every dataset reads back as it was written.
    for (stored, original) in index.outputs.iter().zip(&results.outputs) {
        for ((_, reference), (_, array)) in
            stored.data.arrays().into_iter().zip(original.data.arrays())
        {
            let read = store
                .dataset(job.id, stored.output, &reference.dataset)
                .unwrap();
            assert_eq!(&read, array, "{}", reference.dataset);
        }
    }
    let probe = &index.outputs[2];
    let OutputData::TimeSignal(signal) = &probe.data else {
        panic!("time signal expected");
    };
    assert_eq!(
        (signal.values.dataset.as_str(), signal.values.dtype),
        ("e1.values", Dtype::Real)
    );
    let s = &index.outputs[4];
    let read = store.dataset(job.id, s.output, "values").unwrap();
    assert_eq!(read.data, ArrayData::Complex(vec![Complex::ZERO; 1001 * 4]));
    assert!(matches!(
        store.dataset(job.id, s.output, "../job"),
        Err(StoreError::DatasetNotFound { .. })
    ));

    // A job left running is failed on recovery; finished ones stay.
    job.state = JobState::Running {
        started_at: chrono::Utc::now(),
        progress: super::Progress::new(Phase::Solving),
    };
    store.save(&job).unwrap();
    let spec = JobSpec::new(&project, TD).unwrap();
    let mut finished = Job::queued(ProjectId::random(), &project, &spec);
    finished.state = JobState::Cancelled {
        finished_at: chrono::Utc::now(),
    };
    store.create(&finished, &spec).unwrap();
    let recovered = store.recover_interrupted().unwrap();
    assert_eq!(recovered.len(), 1);
    assert!(matches!(
        store.job(job.id).unwrap().state,
        JobState::Failed { .. }
    ));
    assert_eq!(store.jobs().unwrap().len(), 2);
    assert_eq!(store.spec(job.id).unwrap().setup, TD);

    store.delete(job.id).unwrap();
    assert!(matches!(store.job(job.id), Err(StoreError::JobNotFound(_))));
    assert_eq!(store.jobs().unwrap().len(), 1);
    std::fs::remove_dir_all(root).unwrap();
}
