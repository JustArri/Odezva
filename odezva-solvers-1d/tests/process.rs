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
    jobs::{
        JobSpec,
        solver::{RunContext, Solver, mesh_job, run_job, run_job_into},
    },
    worker::{Arrays, process_solvers},
};
use odezva_solvers_1d::fdtd_1d::{Fdfd1d, Fdtd1d};
use std::sync::Arc;

const FDTD: SetupId = SetupId(0);
const FDFD: SetupId = SetupId(1);

/// A slab with a port and a probe; a 1D FDTD setup and a 1D FDFD one.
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
    for (name, solver) in [("fdtd", "fdtd_1d"), ("fdfd", "fdfd_1d")] {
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
        let remote = run_job(&spec, solver.as_ref(), &mut RunContext::detached()).unwrap();
        let here = run_job(&spec, local, &mut RunContext::detached()).unwrap();
        assert_eq!(remote, here);
    }
}

#[test]
fn a_program_writes_its_arrays_into_the_directory_given() {
    let spec = spec(FDFD);
    let dir = std::env::temp_dir().join(format!("odezva-fdfd-{}", std::process::id()));
    let index = run_job_into(
        &spec,
        fdfd(Arrays::Files).as_ref(),
        &mut RunContext::detached(),
        &dir,
    )
    .unwrap();
    let probe = &index.outputs[0];
    for (_, array) in probe.data.arrays() {
        let path = dir
            .join(probe.output.to_string())
            .join(format!("{}.npy", array.dataset));
        assert!(path.is_file(), "{}", path.display());
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
