//! The worker binary and the runtime's process solvers, end to end.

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
use odezva_runtime::{
    jobs::{
        JobSpec,
        solver::{RunContext, Solver, mesh_job, run_job},
        test_solver::{TestKind, TestSolver},
    },
    solvers::fdtd_1d::Fdtd1d,
    worker::remote_solvers,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

const TD: SetupId = SetupId(0);
const FDTD: SetupId = SetupId(1);

fn command(extra: &str) -> String {
    format!(
        "{} --test-solver {extra}",
        env!("CARGO_BIN_EXE_odezva-worker")
    )
}

/// A slab with a port and a probe; a test-solver setup and a 1D FDTD one.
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
    for (name, solver) in [("td", "test_time_domain"), ("fdtd", "fdtd_1d")] {
        project
            .create_setup(SetupInput {
                name: name.into(),
                setup: SolverSetup::new(solver),
            })
            .unwrap();
    }
    JobSpec {
        project: serde_json::from_value(serde_json::to_value(&project).unwrap()).unwrap(),
        setup,
        project_id: None,
    }
}

fn remote(extra: &str, id: &str) -> Arc<dyn Solver> {
    remote_solvers(&command(extra))
        .unwrap()
        .into_iter()
        .find(|solver| solver.info().id == id)
        .expect("the worker hosts it")
}

#[test]
fn a_worker_describes_its_solvers_as_the_runtime_does() {
    let solver = remote("", "fdtd_1d");
    assert_eq!(solver.info(), Fdtd1d.info());
    assert_eq!(
        solver.mesher().map(|mesher| mesher.info()),
        Fdtd1d.mesher().map(|mesher| mesher.info())
    );
}

#[test]
fn a_job_in_a_worker_gives_the_results_and_progress_of_one_in_process() {
    let spec = spec(TD);
    let run = |solver: &dyn Solver| {
        let mut progress = Vec::new();
        let mut context = RunContext::new(Arc::default(), |p| progress.push(p.clone()));
        let results = run_job(&spec, solver, &mut context).unwrap();
        drop(context);
        (results, progress)
    };
    let (local, local_progress) = run(&TestSolver::new(TestKind::TimeDomain));
    let (remote, remote_progress) = run(remote("", "test_time_domain").as_ref());
    assert_eq!(remote, local);
    assert!(remote_progress.len() >= local_progress.len() - 1);
    assert_eq!(remote_progress.last(), local_progress.last());
}

#[test]
fn a_worker_meshes_as_the_mesher_in_process() {
    let spec = spec(FDTD);
    let solver = remote("", "fdtd_1d");
    let mesh = mesh_job(&spec, &solver.info(), solver.mesher().unwrap().as_ref()).unwrap();
    let local = mesh_job(&spec, &Fdtd1d.info(), Fdtd1d.mesher().unwrap().as_ref()).unwrap();
    assert_eq!(mesh, local);
}

#[test]
fn cancelling_stops_the_worker() {
    let spec = spec(TD);
    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = cancelled.clone();
    let mut context = RunContext::new(cancelled, move |_| flag.store(true, Ordering::Relaxed));
    let solver = remote("--test-solver-step-ms 200", "test_time_domain");
    let started = std::time::Instant::now();
    let error = run_job(&spec, solver.as_ref(), &mut context).unwrap_err();
    assert!(error.is_cancelled(), "{error}");
    assert!(started.elapsed().as_secs_f64() < 2.0);
}

#[test]
fn a_worker_without_the_solver_fails_the_job() {
    let mut spec = spec(TD);
    spec.project = serde_json::from_value({
        let mut value = serde_json::to_value(&spec.project).unwrap();
        value["setups"]["0"]["setup"]["solver"] = "nowhere".into();
        value
    })
    .unwrap();
    let solver = remote("", "test_time_domain");
    let error = run_job(&spec, solver.as_ref(), &mut RunContext::detached()).unwrap_err();
    assert!(error.to_string().contains("nowhere"), "{error}");
}
