//! Solver programs and the job service's process solvers, end to end, with
//! the test solvers.

use odezva_core::data::{
    domain::{Dimension, Face},
    excitation::{ExcitationInput, ExcitationKind},
    geometry::Point,
    material::MaterialId,
    object::{ObjectInput, Shape},
    output::{Component, OutputInput, OutputKind, ProbeField},
    project::Project,
    setup::{SetupId, SetupInput, SolverSetup},
    units::{Interval, Units},
};
use odezva_solver::{
    files::write_results,
    jobs::{
        JobSpec,
        solver::{RunContext, Solver, run_job, run_job_into},
        test_solver::{TestKind, TestSolver},
    },
    worker::{Arrays, process_solvers},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

const TD: SetupId = SetupId(0);

fn command(extra: &str) -> String {
    format!("{} {extra}", env!("CARGO_BIN_EXE_odezva-test-solver"))
}

/// A slab with a port and a probe, and a test-solver setup.
fn spec(setup: SetupId) -> JobSpec {
    let mut project = Project::new(
        "worker".into(),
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
    project
        .create_excitation(ExcitationInput {
            name: "p1".into(),
            signal: None,
            kind: ExcitationKind::port(Face::ZMin),
        })
        .unwrap();
    project
        .create_output(OutputInput {
            name: "probe".into(),
            kind: OutputKind::FieldProbe {
                field: ProbeField::E,
                component: Component::X,
                position: Point::z("1".into()),
                band: None,
                conversion: None,
            },
        })
        .unwrap();
    project
        .create_setup(SetupInput {
            name: "td".into(),
            setup: SolverSetup::new("test_time_domain"),
        })
        .unwrap();
    JobSpec {
        project: serde_json::from_value(serde_json::to_value(&project).unwrap()).unwrap(),
        setup,
        project_id: None,
    }
}

fn process(extra: &str, arrays: Arrays) -> Arc<dyn Solver> {
    process_solvers(&command(extra), arrays)
        .unwrap()
        .into_iter()
        .find(|solver| solver.info().id == "test_time_domain")
        .expect("the program hosts it")
}

#[test]
fn a_job_in_a_process_gives_the_results_and_progress_of_one_in_process() {
    let spec = spec(TD);
    let run = |solver: &dyn Solver| {
        let mut progress = Vec::new();
        let mut context = RunContext::new(Arc::default(), |p| progress.push(p.clone()));
        let results = run_job(&spec, solver, &mut context).unwrap();
        drop(context);
        (results, progress)
    };
    let (local, local_progress) = run(&TestSolver::new(TestKind::TimeDomain));
    let (remote, remote_progress) = run(process("", Arrays::Inline).as_ref());
    assert_eq!(remote, local);
    assert!(remote_progress.len() >= local_progress.len() - 1);
    assert_eq!(remote_progress.last(), local_progress.last());
}

#[test]
fn a_process_writes_the_arrays_an_in_process_run_would() {
    let spec = spec(TD);
    let root = std::env::temp_dir().join(format!("odezva-process-{}", std::process::id()));
    let (here, there) = (root.join("here"), root.join("there"));
    let local = run_job(
        &spec,
        &TestSolver::new(TestKind::TimeDomain),
        &mut RunContext::detached(),
    )
    .unwrap();
    let expected = write_results(&here, local).unwrap();
    let solver = process("", Arrays::Files);
    let index = run_job_into(&spec, solver.as_ref(), &mut RunContext::detached(), &there).unwrap();
    assert_eq!(index, expected);
    let mut files = 0;
    for output in &index.outputs {
        let dir = output.output.to_string();
        for (_, array) in output.data.arrays() {
            let name = format!("{}.npy", array.dataset);
            let read = |base: &std::path::Path| std::fs::read(base.join(&dir).join(&name)).unwrap();
            assert_eq!(read(&there), read(&here), "{name}");
            files += 1;
        }
    }
    assert!(files > 0);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn cancelling_stops_the_process() {
    let spec = spec(TD);
    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = cancelled.clone();
    let mut context = RunContext::new(cancelled, move |_| flag.store(true, Ordering::Relaxed));
    let solver = process("--step-ms 200", Arrays::Files);
    let started = std::time::Instant::now();
    let error = run_job(&spec, solver.as_ref(), &mut context).unwrap_err();
    assert!(error.is_cancelled(), "{error}");
    assert!(started.elapsed().as_secs_f64() < 2.0);
}

#[test]
fn a_process_without_the_solver_fails_the_job() {
    let mut spec = spec(TD);
    spec.project = serde_json::from_value({
        let mut value = serde_json::to_value(&spec.project).unwrap();
        value["setups"]["0"]["setup"]["solver"] = "nowhere".into();
        value
    })
    .unwrap();
    let solver = process("", Arrays::Inline);
    let error = run_job(&spec, solver.as_ref(), &mut RunContext::detached()).unwrap_err();
    assert!(error.to_string().contains("nowhere"), "{error}");
}
