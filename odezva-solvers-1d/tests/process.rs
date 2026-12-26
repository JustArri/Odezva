//! The 1D solver programs against the same solvers in process.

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
        solver::{RunContext, Solver, mesh_job, run_job, run_job_into},
    },
    worker::{Arrays, process_solvers},
};
use odezva_solvers_1d::fdtd_1d::{Fdfd1d, Fdtd1d};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

const FDTD: SetupId = SetupId(0);
const FDFD: SetupId = SetupId(1);
const LONG: SetupId = SetupId(2);

/// A slab with a port and a probe; a 1D FDTD setup, a 1D FDFD one, and an
/// FDTD one that runs for a millisecond.
fn spec(setup: SetupId) -> JobSpec {
    let mut project = Project::new(
        "worker".into(),
        Dimension::One,
        Units::default(),
        Interval::new("1".into(), "10".into()),
    )
    .unwrap();
    // Tests set the padding they rely on.
    project
        .update_domain(odezva_core::data::domain::DomainPatch {
            padding: Some(odezva_core::data::domain::Faces::all(
                odezva_core::data::domain::Dimension::One,
                "0".to_owned(),
            )),
            ..Default::default()
        })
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
            placing: Default::default(),
            name: "p1".into(),
            signal: None,
            kind: ExcitationKind::port(Face::ZMin),
        })
        .unwrap();
    project
        .create_output(OutputInput {
            placing: Default::default(),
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
    let long = SolverSetup::new("fdtd_1d")
        .with_choice("stop", "duration")
        .with("duration", "1e6");
    for (name, setup) in [
        ("fdtd", SolverSetup::new("fdtd_1d")),
        ("fdfd", SolverSetup::new("fdfd_1d")),
        ("long", long),
    ] {
        project
            .create_setup(SetupInput {
                name: name.into(),
                setup,
            })
            .unwrap();
    }
    JobSpec {
        project: serde_json::from_value(serde_json::to_value(&project).unwrap()).unwrap(),
        setup,
        project_id: None,
        excitations: None,
        part_of: None,
        band: None,
        values: None,
        mesh_lines: None,
        priority: 0,
    }
}

fn program(path: &str, id: &str, arrays: Arrays) -> Arc<dyn Solver> {
    process_solvers(path, arrays)
        .unwrap()
        .into_iter()
        .find(|solver| solver.info().id == id)
        .expect("the program hosts it")
}

fn fdtd(arrays: Arrays) -> Arc<dyn Solver> {
    program(env!("CARGO_BIN_EXE_odezva-fdtd-1d"), "fdtd_1d", arrays)
}

fn fdfd(arrays: Arrays) -> Arc<dyn Solver> {
    program(env!("CARGO_BIN_EXE_odezva-fdfd-1d"), "fdfd_1d", arrays)
}

#[test]
fn each_program_describes_its_solver_as_in_process() {
    for (solver, local) in [
        (fdtd(Arrays::Files), &Fdtd1d as &dyn Solver),
        (fdfd(Arrays::Files), &Fdfd1d),
    ] {
        assert_eq!(solver.info(), local.info());
        assert_eq!(
            solver.mesher().map(|mesher| mesher.info()),
            local.mesher().map(|mesher| mesher.info())
        );
    }
    assert_eq!(
        process_solvers(env!("CARGO_BIN_EXE_odezva-fdtd-1d"), Arrays::Files)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_program_meshes_as_the_mesher_in_process() {
    let spec = spec(FDTD);
    let solver = fdtd(Arrays::Inline);
    let mesh = mesh_job(&spec, &solver.info(), solver.mesher().unwrap().as_ref()).unwrap();
    let local = mesh_job(&spec, &Fdtd1d.info(), Fdtd1d.mesher().unwrap().as_ref()).unwrap();
    assert_eq!(mesh, local);
}

#[test]
fn programs_solve_as_the_solvers_in_process() {
    for (setup, solver, local) in [
        (FDTD, fdtd(Arrays::Inline), &Fdtd1d as &dyn Solver),
        (FDFD, fdfd(Arrays::Inline), &Fdfd1d),
    ] {
        let spec = spec(setup);
        let run = |solver: &dyn Solver| {
            let mut progress = Vec::new();
            let mut context = RunContext::new(Arc::default(), |p| progress.push(p.clone()));
            let results = run_job(&spec, solver, &mut context).unwrap();
            drop(context);
            (results, progress)
        };
        let ((remote, remote_progress), (here, local_progress)) =
            (run(solver.as_ref()), run(local));
        assert_eq!(remote, here);
        assert_eq!(remote_progress.last(), local_progress.last());
    }
}

#[test]
fn a_program_writes_the_arrays_an_in_process_run_would() {
    let spec = spec(FDFD);
    let root = std::env::temp_dir().join(format!("odezva-fdfd-{}", std::process::id()));
    let (here, there) = (root.join("here"), root.join("there"));
    let local = run_job(&spec, &Fdfd1d, &mut RunContext::detached()).unwrap();
    let expected = write_results(&here, local).unwrap();
    let index = run_job_into(
        &spec,
        fdfd(Arrays::Files).as_ref(),
        &mut RunContext::detached(),
        &there,
    )
    .unwrap();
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
fn cancelling_stops_the_program() {
    let spec = spec(LONG);
    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = cancelled.clone();
    let mut context = RunContext::new(cancelled, move |_| flag.store(true, Ordering::Relaxed));
    let started = std::time::Instant::now();
    let error = run_job(&spec, fdtd(Arrays::Files).as_ref(), &mut context).unwrap_err();
    assert!(error.is_cancelled(), "{error}");
    assert!(started.elapsed().as_secs_f64() < 2.0);
}

#[test]
fn a_program_without_the_solver_fails_the_job() {
    let mut spec = spec(FDTD);
    spec.project = serde_json::from_value({
        let mut value = serde_json::to_value(&spec.project).unwrap();
        value["setups"]["0"]["setup"]["solver"] = "nowhere".into();
        value
    })
    .unwrap();
    let error = run_job(
        &spec,
        fdtd(Arrays::Inline).as_ref(),
        &mut RunContext::detached(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("nowhere"), "{error}");
}

#[test]
fn a_program_runs_only_a_parts_excitations() {
    let mut whole = spec(FDTD);
    whole
        .project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "p2".into(),
            signal: None,
            kind: ExcitationKind::port(Face::ZMax),
        })
        .unwrap();
    let part = whole
        .part(vec![odezva_core::data::excitation::ExcitationId(1)])
        .unwrap();
    let remote = run_job(
        &part,
        fdtd(Arrays::Inline).as_ref(),
        &mut RunContext::detached(),
    )
    .unwrap();
    let here = run_job(&part, &Fdtd1d, &mut RunContext::detached()).unwrap();
    assert_eq!(remote, here);
    let runs: Vec<_> = remote
        .outputs
        .iter()
        .filter_map(|result| result.terminal)
        .map(|terminal| terminal.excitation.0)
        .collect();
    assert_eq!(runs, [1]);
}

#[test]
fn a_program_runs_only_a_parts_band() {
    let mut whole = spec(FDTD);
    whole
        .project
        .create_output(OutputInput {
            placing: Default::default(),
            name: "S".into(),
            kind: OutputKind::SParameters {
                ports: None,
                conversion: None,
            },
        })
        .unwrap();
    let part = whole
        .band_part(odezva_core::jobs::BandSlice {
            start: 2e9,
            end: 4e9,
            points: 11,
            mesh_frequency: 10e9,
        })
        .unwrap();
    let remote = run_job(
        &part,
        fdtd(Arrays::Inline).as_ref(),
        &mut RunContext::detached(),
    )
    .unwrap();
    let here = run_job(&part, &Fdtd1d, &mut RunContext::detached()).unwrap();
    assert_eq!(remote, here);
    let frequencies = remote
        .outputs
        .iter()
        .find_map(|result| match &result.data {
            odezva_solver::jobs::results::OutputData::SMatrix(matrix) => {
                Some(matrix.frequencies.data.real_values().unwrap().to_vec())
            }
            _ => None,
        })
        .expect("an S-matrix");
    assert_eq!(frequencies.len(), 11);
    assert!((frequencies[0] - 2e9).abs() < 1.0 && (frequencies[10] - 4e9).abs() < 1.0);
}

#[test]
fn a_program_serves_job_after_job_even_after_it_ended_waiting() {
    let command = format!("{} --idle 0.3", env!("CARGO_BIN_EXE_odezva-fdtd-1d"));
    let solver = program(&command, "fdtd_1d", Arrays::Inline);
    let spec = spec(FDTD);
    let here = run_job(&spec, &Fdtd1d, &mut RunContext::detached()).unwrap();
    let run = || run_job(&spec, solver.as_ref(), &mut RunContext::detached()).unwrap();
    assert_eq!(run(), here);
    assert_eq!(run(), here);
    std::thread::sleep(std::time::Duration::from_millis(800));
    assert_eq!(run(), here);
}

#[test]
fn a_program_runs_the_next_job_after_one_is_cancelled() {
    let solver = fdtd(Arrays::Inline);
    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = cancelled.clone();
    let mut context = RunContext::new(cancelled, move |_| flag.store(true, Ordering::Relaxed));
    let error = run_job(&spec(LONG), solver.as_ref(), &mut context).unwrap_err();
    assert!(error.is_cancelled(), "{error}");
    let spec = spec(FDTD);
    let here = run_job(&spec, &Fdtd1d, &mut RunContext::detached()).unwrap();
    let there = run_job(&spec, solver.as_ref(), &mut RunContext::detached()).unwrap();
    assert_eq!(there, here);
}
