use super::{
    Job, JobSpec, JobState, Phase, SubmitError,
    goals::{Goal, Measure, Number, Operator, Part, Told},
    network::NetworkParameters,
    resonances::Span,
    results::{ArrayData, Complex, Dtype, Grid, OutputData},
    solver::{JobError, RunContext, run_job, run_job_into},
    store::{JobStore, Owner, ResonanceRequest, StoreError},
    test_solver::{TestKind, TestSolver},
    touchstone::{TouchstoneFormat, TouchstoneOptions, TouchstoneVersion},
};
use crate::data::{
    domain::{Dimension, Face},
    excitation::{ExcitationInput, ExcitationKind},
    geometry::Point,
    material::MaterialId,
    model::IssueCode,
    object::{ObjectInput, Shape},
    output::{Component, MonitorField, OutputInput, OutputKind, ProbeField, Sampling},
    project::Project,
    setup::{SetupId, SetupInput, SetupPatch, SolverSetup},
    units::{FrequencyUnit, Interval, Units},
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// A slab between two ports, with a probe, a time monitor and S-parameters,
/// and a time-domain setup (id 0) asking for the `steps` diagnostic and a
/// frequency-domain one (id 1).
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
                placing: Default::default(),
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
                position: Point::z("2".into()),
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
                    end: Some("1".into()),
                    // 50 steps of 5 ps, 1/(20·10 GHz): 0.25 ns.
                    every: Some("50".into()),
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
            name: "td".into(),
            setup: SolverSetup::new("test_time_domain").with_diagnostic("steps"),
        })
        .unwrap();
    project
        .create_setup(SetupInput {
            name: "fd".into(),
            setup: SolverSetup::new("test_frequency_domain").with("points", "11"),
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
        JobSpec::new(&project, SetupId(7), None),
        Err(SubmitError::SetupNotFound(_))
    ));
    // The editor knows no solvers; the job service finds that the
    // frequency-domain solver cannot record a time monitor.
    let spec = JobSpec::new(&project, FD, None).unwrap();
    let error = run_job(
        &spec,
        &TestSolver::new(TestKind::FrequencyDomain),
        &mut RunContext::detached(),
    )
    .unwrap_err();
    let JobError::Submit(SubmitError::NotRunnable { issues }) = error else {
        panic!("the frequency-domain setup should not run: {error}");
    };
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].code, IssueCode::Unsupported);

    let spec = JobSpec::new(&project, TD, None).unwrap();
    let job = Job::queued(&spec).unwrap();
    assert_eq!(
        (job.setup_name.as_str(), job.solver.as_str(), &job.state),
        ("td", "test_time_domain", &JobState::Queued)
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
    let spec = JobSpec::new(&project(), TD, None).unwrap();
    let phases = Mutex::new(Vec::new());
    let mut context = RunContext::new(Arc::default(), |progress| {
        phases.lock().unwrap().push(progress.phase);
    });
    let results = run_job(&spec, &TestSolver::new(TestKind::TimeDomain), &mut context).unwrap();
    drop(context);

    let summary: Vec<_> = results
        .outputs
        .iter()
        .map(|result| {
            (
                result.name.as_str(),
                result.terminal.map(|terminal| terminal.excitation.0),
            )
        })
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

    // One diagnostic per run, as asked.
    let diagnostics: Vec<_> = results
        .diagnostics
        .iter()
        .map(|result| (result.id.as_str(), result.terminal.unwrap().excitation.0))
        .collect();
    assert_eq!(diagnostics, [("steps", 0), ("steps", 1)]);
    assert_eq!(
        results.diagnostics[0].arrays["fraction"].axes,
        ["step".to_owned()]
    );

    let phases = phases.into_inner().unwrap();
    assert_eq!(phases.first(), Some(&Phase::Preparing));
    assert_eq!(phases.last(), Some(&Phase::PostProcessing));

    let error = run_job(
        &spec,
        &TestSolver::new(TestKind::FrequencyDomain),
        &mut RunContext::detached(),
    )
    .unwrap_err();
    assert!(matches!(error, JobError::WrongSolver { .. }), "{error}");
}

#[test]
fn settings_the_solver_does_not_take_fail_the_job() {
    let mut project = project();
    project
        .update_setup(
            TD,
            SetupPatch {
                setup: Some(
                    SolverSetup::new("test_time_domain")
                        .with_diagnostic("mesh")
                        .with("frequency_points", "2.5")
                        .with_choice("cells_per_wavelength", "many")
                        .with("color", "1"),
                ),
                ..Default::default()
            },
        )
        .unwrap();
    let spec = JobSpec::new(&project, TD, None).unwrap();
    let error = run_job(
        &spec,
        &TestSolver::new(TestKind::TimeDomain),
        &mut RunContext::detached(),
    )
    .unwrap_err();
    let JobError::Submit(SubmitError::NotRunnable { issues }) = error else {
        panic!("the setup should not run: {error}");
    };
    let fields: Vec<_> = issues
        .iter()
        .map(|issue| (issue.field.as_deref().unwrap(), issue.code))
        .collect();
    assert_eq!(
        fields,
        [
            ("diagnostics", IssueCode::InvalidSetting),
            ("settings.color", IssueCode::InvalidSetting),
            ("settings.cells_per_wavelength", IssueCode::InvalidSetting),
            ("settings.frequency_points", IssueCode::OutOfRange),
        ]
    );
}

#[test]
fn a_cancelled_job_stops_without_results() {
    let spec = JobSpec::new(&project(), TD, None).unwrap();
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
    let solver = TestSolver::new(TestKind::TimeDomain).with_step_delay(Duration::ZERO);
    let error = run_job(&spec, &solver, &mut context).unwrap_err();
    assert!(error.is_cancelled());
}

#[test]
fn a_run_into_the_store_writes_its_recordings_as_it_goes() {
    let root = std::env::temp_dir().join(format!("odezva-jobs-{}", uuid::Uuid::new_v4()));
    let store = JobStore::open(&root).unwrap();
    let spec = JobSpec::new(&project(), TD, None).unwrap();
    let job = Job::queued(&spec).unwrap();
    store.create(&job, &spec).unwrap();
    let solver = TestSolver::new(TestKind::TimeDomain);
    let dir = store.data_dir(job.id).unwrap();
    let index = run_job_into(&spec, &solver, &mut RunContext::detached(), &dir).unwrap();
    store.save_index(job.id, &index).unwrap();
    let in_memory = run_job(&spec, &solver, &mut RunContext::detached()).unwrap();

    // The snapshots went to `data.recording` and moved into `data`.
    let OutputData::FieldSeries(movie) = &index.outputs[1].data else {
        panic!("a field series expected");
    };
    assert!(movie.x.encoding.is_some());
    assert!(!dir.with_file_name("data.recording").exists());
    let OutputData::FieldSeries(expected) = &in_memory.outputs[1].data else {
        panic!("a field series expected");
    };
    let owner = Owner::Output(index.outputs[1].output);
    for (stored, expected) in [(&movie.x, &expected.x), (&movie.z, &expected.z)] {
        let read = store.dataset(job.id, &owner, &stored.dataset).unwrap();
        assert_eq!(read.shape, expected.shape);
        assert_eq!(read.data, expected.data.clone().plain());
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_store_keeps_jobs_and_results() {
    let root = std::env::temp_dir().join(format!("odezva-jobs-{}", uuid::Uuid::new_v4()));
    let store = JobStore::open(&root).unwrap();
    let project = project();
    let spec = JobSpec::new(&project, TD, None).unwrap();
    let mut job = Job::queued(&spec).unwrap();
    store.create(&job, &spec).unwrap();
    assert!(matches!(
        store.results(job.id),
        Err(StoreError::NoResults(_))
    ));

    let results = run_job(
        &spec,
        &TestSolver::new(TestKind::TimeDomain),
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
                .dataset(job.id, &Owner::Output(stored.output), &reference.dataset)
                .unwrap();
            // Packed arrays read back unpacked.
            assert_eq!(read.shape, array.shape, "{}", reference.dataset);
            assert_eq!(
                read.data,
                array.data.clone().plain(),
                "{}",
                reference.dataset
            );
        }
    }
    let probe = &index.outputs[2];
    let OutputData::TimeSignal(signal) = &probe.data else {
        panic!("time signal expected");
    };
    assert_eq!(
        (signal.values.dataset.as_str(), signal.values.dtype),
        ("e1m0.values", Dtype::Real)
    );
    let OutputData::FieldSeries(movie) = &index.outputs[1].data else {
        panic!("field series expected");
    };
    let Grid::Rectilinear {
        x: None,
        y: None,
        z: Some(z),
        ..
    } = &movie.grid
    else {
        panic!("a grid along z expected");
    };
    assert_eq!(z.dataset, "e0m0.grid.z");

    // Frames of a series read alone, and its extent without reading it.
    let owner = Owner::Output(index.outputs[1].output);
    let full = store.dataset(job.id, &owner, &movie.y.dataset).unwrap();
    let (frames, width) = (full.shape[0], full.shape[1..].iter().product::<usize>());
    let bytes = store
        .dataset_frames(job.id, &owner, &movie.y.dataset, 1, 2)
        .unwrap();
    let (shape, data) = super::npy::read(bytes.as_slice()).unwrap();
    assert_eq!(shape[0], 2);
    assert_eq!(&shape[1..], &full.shape[1..]);
    let ArrayData::Real(all) = &full.data else {
        panic!("real values expected");
    };
    assert_eq!(data, ArrayData::Real(all[width..3 * width].to_vec()));
    for (start, count) in [(frames, 1), (frames - 1, 2), (0, 0)] {
        assert!(matches!(
            store.dataset_frames(job.id, &owner, &movie.y.dataset, start, count),
            Err(StoreError::Invalid(_))
        ));
    }
    let names = [&movie.x, &movie.y, &movie.z].map(|array| array.dataset.clone());
    let extent = store.extent(job.id, &owner, &names).unwrap();
    let components = names.map(
        |name| match store.dataset(job.id, &owner, &name).unwrap().data {
            ArrayData::Real(values) => values,
            _ => panic!("real values expected"),
        },
    );
    for (range, values) in extent.datasets.iter().zip(&components) {
        let min = values.iter().copied().fold(f64::INFINITY, f64::min);
        let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        assert_eq!((range.min, range.max), (min, max));
    }
    let magnitude = (0..components[0].len())
        .map(|i| components.iter().map(|c| c[i] * c[i]).sum::<f64>().sqrt())
        .fold(0.0, f64::max);
    assert!((extent.magnitude.unwrap() - magnitude).abs() <= 1e-12 * magnitude);
    // The 99th percentiles, to their bins' 1 %, as a sort finds them.
    let p99 = |mut values: Vec<f64>| {
        values.iter_mut().for_each(|v| *v = v.abs());
        values.sort_by(f64::total_cmp);
        values[(0.99 * (values.len() - 1) as f64).ceil() as usize]
    };
    for (range, values) in extent.datasets.iter().zip(&components) {
        let largest = values.iter().fold(0.0, |m: f64, v| m.max(v.abs()));
        let exact = match p99(values.clone()) {
            0.0 => largest,
            p => p,
        };
        assert!(range.p99 >= exact && range.p99 <= 1.02 * exact);
    }
    let magnitudes = (0..components[0].len())
        .map(|i| components.iter().map(|c| c[i] * c[i]).sum::<f64>().sqrt())
        .collect();
    let exact = p99(magnitudes);
    let found = extent.magnitude_p99.unwrap();
    assert!(found >= exact && found <= 1.02 * exact);
    let s = &index.outputs[4];
    let read = store
        .dataset(job.id, &Owner::Output(s.output), "values")
        .unwrap();
    assert_eq!(read.data, ArrayData::Complex(vec![Complex::ZERO; 1001 * 4]));
    assert!(matches!(
        store.dataset(job.id, &Owner::Output(s.output), "../job"),
        Err(StoreError::DatasetNotFound { .. })
    ));

    // Its other forms: matched loads have Z = diag(R), and against R′ they
    // reflect (R − R′)/(R + R′).
    let OutputData::SMatrix(matrix) = &s.data else {
        panic!("an S-matrix expected");
    };
    let reference = matrix.reference_impedances.clone();
    let z = store
        .network(job.id, s.output, None, NetworkParameters::Z, None)
        .unwrap();
    assert_eq!(
        (z.shape.as_slice(), z.unit.as_str()),
        ([1001, 2, 2].as_slice(), "Ω")
    );
    let ArrayData::Complex(z) = z.data else {
        panic!("complex values expected");
    };
    for (index, value) in z[..4].iter().enumerate() {
        let expected = if index % 3 == 0 {
            reference[index / 2]
        } else {
            0.0
        };
        assert!(
            (*value - Complex::new(expected, 0.0)).abs() < 1e-9,
            "Z at {index}"
        );
    }
    let to = [50.0, 75.0];
    let real = to.map(|r| Complex::new(r, 0.0));
    let renormalized = store
        .network(job.id, s.output, None, NetworkParameters::S, Some(&real))
        .unwrap();
    let ArrayData::Complex(renormalized) = renormalized.data else {
        panic!("complex values expected");
    };
    for i in 0..2 {
        let expected = (reference[i] - to[i]) / (reference[i] + to[i]);
        assert!((renormalized[3 * i] - Complex::new(expected, 0.0)).abs() < 1e-9);
    }
    // Against complex loads, as power waves: (R − L*)/(R + L).
    let load = [Complex::new(15.0, -133.8), Complex::new(50.0, 20.0)];
    let waves = store
        .network(job.id, s.output, None, NetworkParameters::S, Some(&load))
        .unwrap();
    let ArrayData::Complex(waves) = waves.data else {
        panic!("complex values expected");
    };
    for i in 0..2 {
        let r = Complex::new(reference[i], 0.0);
        let expected = (r - load[i].conj()) / (r + load[i]);
        assert!((waves[3 * i] - expected).abs() < 1e-9, "power wave {i}");
    }
    let c = |values: &[f64]| {
        values
            .iter()
            .map(|&r| Complex::new(r, 0.0))
            .collect::<Vec<_>>()
    };
    for (parameters, impedances) in [
        (NetworkParameters::S, c(&[50.0, 75.0, 100.0])),
        (NetworkParameters::S, c(&[50.0, -1.0])),
        (NetworkParameters::S, vec![Complex::new(0.0, 50.0)]),
        (NetworkParameters::Z, real.to_vec()),
    ] {
        assert!(matches!(
            store.network(job.id, s.output, None, parameters, Some(&impedances)),
            Err(StoreError::Invalid(_))
        ));
    }
    assert!(matches!(
        store.network(job.id, probe.output, None, NetworkParameters::Z, None),
        Err(StoreError::NoSMatrix { .. })
    ));

    // Goals: Z11 is R at every frequency, so an impedance goal misses by
    // what its target is off, and |S11| against R′ is |R − R′|/(R + R′).
    let ArrayData::Real(frequencies) = store
        .dataset(
            job.id,
            &Owner::Output(s.output),
            &matrix.frequencies.dataset,
        )
        .unwrap()
        .data
    else {
        panic!("real frequencies expected");
    };
    let r = reference[0];
    let network =
        |parameters, distance_from, references: Option<Vec<f64>>, part, band| Measure::Network {
            output: None,
            parameters,
            row: 0,
            column: 0,
            reference_impedances: references,
            load_impedances: None,
            distance_from,
            part,
            band,
        };
    let goal = |measure, operator, target: f64| Goal {
        measure,
        operator,
        target: target.into(),
        weight: 1.0,
    };
    let one = Some(
        Span {
            start: frequencies[10],
            end: frequencies[10],
        }
        .into(),
    );
    let goals = [
        goal(
            network(NetworkParameters::Z, None, None, Part::Real, None),
            Operator::Equal,
            r + 3.0,
        ),
        // A dual-band design's second impedance, at one frequency.
        goal(
            network(
                NetworkParameters::Z,
                Some(Complex::new(r + 3.0, 4.0)),
                None,
                Part::Db,
                one,
            ),
            Operator::Below,
            2.0,
        ),
        goal(
            network(
                NetworkParameters::S,
                None,
                Some(vec![50.0]),
                Part::Magnitude,
                None,
            ),
            Operator::Below,
            1.0,
        ),
        goal(
            Measure::Told {
                name: "mass".into(),
            },
            Operator::Below,
            1.0,
        ),
    ];
    let told = Told::from([("mass".to_owned(), 1.5)]);
    let report = store.goals(job.id, None, &goals, &told).unwrap();
    let values = &report.goals;
    assert_eq!(values[0].count, frequencies.len());
    assert!((values[0].violation - 3.0).abs() < 1e-9);
    assert_eq!(values[1].count, 1);
    assert!((values[1].min - 5.0).abs() < 1e-9 && (values[1].violation - 3.0).abs() < 1e-9);
    let reflection = ((r - 50.0) / (r + 50.0)).abs();
    assert!((values[2].max - reflection).abs() < 1e-9 && values[2].cost == 0.0);
    assert!((values[3].violation - 0.5).abs() < 1e-12);
    assert!((report.cost - (9.0 + 9.0 + 0.25)).abs() < 1e-6);
    let refused = |goal: Goal, told: &Told| {
        matches!(
            store.goals(job.id, None, &[goal], told),
            Err(StoreError::Invalid(message)) if message.starts_with("goal 0:")
        )
    };
    // A target written as an expression is evaluated in the job's project.
    let mut written = goals[0].clone();
    written.target = Number::Expression(format!("{r} + 1.5 * 2"));
    let report = store
        .goals(job.id, None, &[written.clone()], &told)
        .unwrap();
    assert!((report.goals[0].violation - 3.0).abs() < 1e-9);
    written.target = Number::Expression("no_such_parameter".into());
    assert!(refused(written, &told));
    let mut beyond = network(NetworkParameters::S, None, None, Part::Db, None);
    if let Measure::Network { row, .. } = &mut beyond {
        *row = 2;
    }
    assert!(refused(goal(beyond, Operator::Below, 0.0), &told));
    assert!(refused(goals[3].clone(), &Told::new()));
    assert!(refused(
        goal(
            network(NetworkParameters::Z, None, Some(vec![50.0]), Part::Db, None),
            Operator::Below,
            0.0
        ),
        &told
    ));

    // Against a chip of R + j20 Ω, the power wave reflects
    // (R − (R − j20))/(R + R + j20), and the chip takes 1 − |s|².
    let chip = |part, load: Vec<Complex>| {
        let mut measure = network(NetworkParameters::S, None, None, part, None);
        if let Measure::Network {
            load_impedances, ..
        } = &mut measure
        {
            *load_impedances = Some(load);
        }
        goal(measure, Operator::Above, 1.0)
    };
    let load = Complex::new(r, 20.0);
    let report = store
        .goals(
            job.id,
            None,
            &[
                chip(Part::Magnitude, vec![load]),
                chip(Part::Accepted, vec![load]),
            ],
            &told,
        )
        .unwrap();
    let s = 20.0 / (4.0 * r * r + 400.0).sqrt();
    assert!((report.goals[0].max - s).abs() < 1e-9, "{report:?}");
    assert!((report.goals[1].min - (1.0 - s * s)).abs() < 1e-9);
    assert!(refused(
        chip(Part::Db, vec![Complex::new(-1.0, 0.0)]),
        &told
    ));
    assert!(refused(chip(Part::Db, vec![load, load, load]), &told));

    // Diagnostics are stored apart, their datasets prefixed by the run.
    for (stored, original) in index.diagnostics.iter().zip(&results.diagnostics) {
        for (name, entry) in &stored.arrays {
            let owner = Owner::Diagnostic(stored.id.clone());
            let read = store.dataset(job.id, &owner, &entry.array.dataset).unwrap();
            assert_eq!(read, original.arrays[name].array, "{name}");
        }
    }
    let steps = &index.diagnostics[1];
    assert_eq!(steps.arrays["fraction"].array.dataset, "e1m0.fraction");
    assert!(matches!(
        store.dataset(job.id, &Owner::Diagnostic("steps".into()), "fraction"),
        Err(StoreError::DatasetNotFound { .. })
    ));

    // A job left running is failed on recovery; finished ones stay.
    job.state = JobState::Running {
        started_at: chrono::Utc::now(),
        progress: super::Progress::new(Phase::Solving),
    };
    store.save(&job).unwrap();
    let spec = JobSpec::new(&project, TD, None).unwrap();
    let mut finished = Job::queued(&spec).unwrap();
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

#[test]
fn resonances_are_fitted_to_a_named_time_signal() {
    let root = std::env::temp_dir().join(format!("odezva-jobs-{}", uuid::Uuid::new_v4()));
    let store = JobStore::open(&root).unwrap();
    let spec = JobSpec::new(&project(), TD, None).unwrap();
    let job = Job::queued(&spec).unwrap();
    store.create(&job, &spec).unwrap();
    let results = run_job(
        &spec,
        &TestSolver::new(TestKind::TimeDomain),
        &mut RunContext::detached(),
    )
    .unwrap();
    let index = store.save_results(job.id, results).unwrap();
    let probe = index
        .outputs
        .iter()
        .find_map(|result| match &result.data {
            OutputData::TimeSignal(signal) => Some((result.output, signal.values.dataset.clone())),
            _ => None,
        })
        .unwrap();
    let request = |dataset: Option<&str>, column: usize, band: Option<(f64, f64)>| {
        store.resonances(
            job.id,
            probe.0,
            &ResonanceRequest {
                dataset: dataset.map(str::to_owned),
                column,
                band_start: band.map(|band| band.0),
                band_end: band.map(|band| band.1),
                window_start: None,
                point: None,
            },
        )
    };

    // Each run has a probe signal of its own.
    let several = request(None, 0, None).unwrap_err();
    assert!(
        several.to_string().contains("several time signals"),
        "{several}"
    );
    let found = request(Some(&probe.1), 0, None).unwrap();
    assert_eq!(found.band.start, 1e9);
    assert_eq!(found.band.end, 10e9);
    // The window starts after the default signal.
    assert!(found.window.unwrap().start > 0.0);
    assert!(matches!(
        request(Some(&probe.1), 1, None),
        Err(StoreError::Invalid(_))
    ));
    assert!(matches!(
        request(Some(&probe.1), 0, Some((5e9, 2e9))),
        Err(StoreError::Invalid(_))
    ));
    assert!(matches!(
        request(Some("nothing"), 0, None),
        Err(StoreError::DatasetNotFound { .. })
    ));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_s_parameter_that_jumps_at_one_frequency_is_warned_of() {
    let root = std::env::temp_dir().join(format!("odezva-jobs-{}", uuid::Uuid::new_v4()));
    let store = JobStore::open(&root).unwrap();
    let spec = JobSpec::new(&project(), TD, None).unwrap();
    let job = Job::queued(&spec).unwrap();
    store.create(&job, &spec).unwrap();
    let mut results = run_job(
        &spec,
        &TestSolver::new(TestKind::TimeDomain),
        &mut RunContext::detached(),
    )
    .unwrap();
    let OutputData::SMatrix(matrix) = &mut results.outputs[4].data else {
        panic!("an S-matrix expected");
    };
    let ArrayData::Real(frequencies) = &matrix.frequencies.data else {
        panic!("real frequencies expected");
    };
    let at = frequencies[500];
    let n = matrix.terminals.len();
    let ArrayData::Complex(values) = &mut matrix.values.data else {
        panic!("complex values expected");
    };
    // S21 leaves both neighbors at one frequency only.
    let k = (500 * n + 1) * n;
    values[k] = Complex {
        re: values[k].re + 0.6,
        im: values[k].im,
    };
    store.save_results(job.id, results).unwrap();
    let warnings = store.results(job.id).unwrap().warnings;
    let expected = format!(
        "'S': S21 jumps at {}",
        odezva_core::data::units::frequency_text(at)
    );
    assert!(
        warnings
            .iter()
            .any(|warning| warning.starts_with(&expected)),
        "{warnings:?}"
    );
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn s_matrices_export_as_touchstone_files() {
    let root = std::env::temp_dir().join(format!("odezva-jobs-{}", uuid::Uuid::new_v4()));
    let store = JobStore::open(&root).unwrap();
    let spec = JobSpec::new(&project(), TD, None).unwrap();
    let job = Job::queued(&spec).unwrap();
    store.create(&job, &spec).unwrap();
    let mut results = run_job(
        &spec,
        &TestSolver::new(TestKind::TimeDomain),
        &mut RunContext::detached(),
    )
    .unwrap();
    // A run that ended early says so in its files.
    results.warnings.push(format!(
        "run 1: the energy had fallen only 9.0 dB below its peak at the time limit: {}",
        odezva_core::data::part_model::TRUNCATED_RUN
    ));
    results.warnings.push("an unrelated warning".to_owned());
    let index = store.save_results(job.id, results).unwrap();
    let s = &index.outputs[4];
    let OutputData::SMatrix(matrix) = &s.data else {
        panic!("an S-matrix expected");
    };
    let eta = matrix.reference_impedances[0];
    let export =
        |options: TouchstoneOptions| store.touchstone(job.id, s.output, None, &options, "Odezva");
    let data = |text: &str| -> Vec<Vec<f64>> {
        text.lines()
            .filter(|line| !line.starts_with(['!', '#', '[']))
            .map(|line| {
                line.split_whitespace()
                    .map(|w| w.parse().unwrap())
                    .collect()
            })
            .collect()
    };

    // Matched loads against both ports' own impedance: version 1.
    let (name, text) = export(TouchstoneOptions::default()).unwrap();
    assert_eq!(name, "S.s2p");
    for line in [
        "! Odezva",
        "! Output: S, job",
        "! Port 1: p1",
        "! Port 2: p2",
        "# GHz S MA R 376.7303137",
    ] {
        assert!(text.contains(line), "{line} missing from\n{text}");
    }
    let rows = data(&text);
    assert_eq!(rows.len(), 1001);
    assert_eq!(rows[0][1..], [0.0; 8]);

    // Against 50 and 75 Ω: version 2.0, each port reflecting (η − R)/(η + R).
    let (name, text) = export(TouchstoneOptions {
        format: TouchstoneFormat::Ri,
        reference_impedances: Some(vec![50.0, 75.0]),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(name, "S.ts");
    assert!(text.contains("[Reference] 50 75") && text.contains("[Two-Port Data Order] 21_12"));
    let first = &data(&text)[0];
    assert!((first[1] - (eta - 50.0) / (eta + 50.0)).abs() < 1e-9);
    assert!((first[7] - (eta - 75.0) / (eta + 75.0)).abs() < 1e-9);
    assert!(text.contains("! Warning: run 1:") && !text.contains("unrelated"));
    // Read back as a block: its ports named, S referred to 50 Ω for both,
    // and the early end noted.
    let (network, notes) =
        odezva_core::data::part_model::read_touchstone_noted(&text, &name).unwrap();
    assert_eq!(network.port_names, ["p1", "p2"]);
    assert_eq!(network.reference_impedance, 50.0);
    let s22 = network.values[0][3];
    assert!(
        (s22.re - (eta - 50.0) / (eta + 50.0)).abs() < 1e-9,
        "{s22:?}"
    );
    assert!(
        notes.iter().any(|n| n.contains("renormalized")),
        "{notes:?}"
    );
    assert!(notes.iter().any(|n| n.contains("energy")), "{notes:?}");

    // Z in Ω in version 2.0, normalized by R in version 1.
    let (name, text) = export(TouchstoneOptions {
        parameters: NetworkParameters::Z,
        format: TouchstoneFormat::Ri,
        frequency_unit: Some(FrequencyUnit::Megahertz),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(name, "S.ts");
    assert!(text.contains("# MHz Z RI") && !text.contains("[Reference]"));
    assert!((data(&text)[0][1] - eta).abs() < 1e-6);
    let (name, text) = export(TouchstoneOptions {
        parameters: NetworkParameters::Z,
        format: TouchstoneFormat::Ri,
        version: Some(TouchstoneVersion::One),
        reference_impedances: Some(vec![50.0]),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(name, "S.z2p");
    assert!(text.contains("# GHz Z RI R 50"));
    assert!((data(&text)[0][1] - eta / 50.0).abs() < 1e-9);

    for options in [
        TouchstoneOptions {
            version: Some(TouchstoneVersion::One),
            reference_impedances: Some(vec![50.0, 75.0]),
            ..Default::default()
        },
        TouchstoneOptions {
            parameters: NetworkParameters::Y,
            reference_impedances: Some(vec![50.0]),
            ..Default::default()
        },
        TouchstoneOptions {
            frequency_unit: Some(FrequencyUnit::Terahertz),
            ..Default::default()
        },
        TouchstoneOptions {
            reference_impedances: Some(vec![50.0, 75.0, 100.0]),
            ..Default::default()
        },
    ] {
        assert!(
            matches!(export(options.clone()), Err(StoreError::Invalid(_))),
            "{options:?}"
        );
    }
    let probe = &index.outputs[2];
    assert!(matches!(
        store.touchstone(
            job.id,
            probe.output,
            None,
            &TouchstoneOptions::default(),
            "Odezva"
        ),
        Err(StoreError::NoSMatrix { .. })
    ));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_few_extreme_values_leave_the_99th_percentile_alone() {
    let mut histogram = super::store::Histogram::new();
    let mut largest: f64 = 0.0;
    for i in 0..10_000 {
        // Values to 100, and 20 points at a conductor's edge 1000 times stronger.
        let value = if i < 20 { 1e5 } else { (i % 100) as f64 + 1.0 };
        histogram.include(value);
        largest = largest.max(value);
    }
    let p99 = histogram.p99(largest);
    assert!((99.0..=101.0).contains(&p99), "{p99}");
    assert_eq!(super::store::Histogram::new().p99(0.0), 0.0);
}
