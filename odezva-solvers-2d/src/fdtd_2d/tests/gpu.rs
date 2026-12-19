//! The GPU solver against the CPU one, run for run: f32 against f64.
//! Skipped where no GPU is found.

use super::*;
use crate::fdtd_2d::{Fdtd2dGpu, gpu};

/// Both solvers' outputs for `project`, stopped after `duration` ns, or
/// `None` without a GPU.
fn both(project: &mut Project, cells: &str, duration: &str) -> Option<[Results<Array>; 2]> {
    if let Err(why) = gpu::probe() {
        eprintln!("skipped: {why}");
        return None;
    }
    let mut run = |solver: &dyn crate::jobs::solver::Solver| {
        let id = solver.info().id;
        let setup = project
            .create_setup(SetupInput {
                name: format!("{id} {}", project.revision()),
                setup: SolverSetup::new(&id)
                    .with("cells_per_wavelength", cells)
                    .with("min_cell_size", "0.01")
                    .with_choice("stop", "duration")
                    .with("duration", duration),
            })
            .unwrap();
        let spec = JobSpec::new(project, setup, None).unwrap();
        run_job(&spec, solver, &mut RunContext::detached()).unwrap()
    };
    Some([run(&Fdtd2d), run(&Fdtd2dGpu)])
}

/// Every array of each output alike, within `tolerance` of the largest
/// value of the arrays as long in it.
fn agree([cpu, gpu]: &[Results<Array>; 2], tolerance: f64) {
    assert_eq!(cpu.outputs.len(), gpu.outputs.len());
    for (a, b) in cpu.outputs.iter().zip(&gpu.outputs) {
        // Its residual and stored energy are differences near 0: compared
        // with what came in instead.
        if matches!(a.data, OutputData::EnergyBalance(_)) {
            continue;
        }
        let a = serde_json::to_value(a).unwrap();
        let b = serde_json::to_value(b).unwrap();
        let (mut arrays_a, mut arrays_b) = (Vec::new(), Vec::new());
        arrays(&a, &mut arrays_a);
        arrays(&b, &mut arrays_b);
        assert_eq!(arrays_a.len(), arrays_b.len(), "output shapes differ");
        let name = a["name"].as_str().unwrap_or_default().to_owned();
        let mut worst: f64 = 0.0;
        let largest = |values: &[f64]| values.iter().fold(0f64, |m, v| m.max(v.abs()));
        for (x, y) in arrays_a.iter().zip(&arrays_b) {
            assert_eq!(x.len(), y.len(), "{name}: array lengths differ");
            // Arrays as long are the other components of the same quantity.
            let scale = arrays_a
                .iter()
                .filter(|other| other.len() == x.len())
                .map(|other| largest(other))
                .fold(0.0, f64::max);
            if scale == 0.0 {
                continue;
            }
            let off = x
                .iter()
                .zip(y)
                .map(|(x, y)| (x - y).abs())
                .fold(0.0, f64::max)
                / scale;
            if off > tolerance {
                eprintln!(
                    "{name}: array of {} off by {off:.2e}: {:?} against {:?}",
                    x.len(),
                    &x[..x.len().min(6)],
                    &y[..y.len().min(6)]
                );
            }
            worst = worst.max(off);
        }
        eprintln!("{name}: off by {worst:.2e}");
        assert!(worst <= tolerance, "{name}: off by {worst:e}");
    }
}

/// The values of `value` per array of numbers or complex numbers,
/// flattened; a number alone is an array of one.
fn arrays(value: &serde_json::Value, into: &mut Vec<Vec<f64>>) {
    fn leaves(value: &serde_json::Value, into: &mut Vec<f64>) -> bool {
        match value {
            serde_json::Value::Number(number) => {
                into.push(number.as_f64().unwrap());
                true
            }
            serde_json::Value::Array(values) => values.iter().all(|v| leaves(v, into)),
            // A complex number.
            serde_json::Value::Object(map) if map.contains_key("re") => {
                map.values().all(|v| leaves(v, into))
            }
            _ => false,
        }
    }
    let mut flat = Vec::new();
    if leaves(value, &mut flat) {
        into.push(flat);
        return;
    }
    match value {
        serde_json::Value::Array(values) => values.iter().for_each(|v| arrays(v, into)),
        serde_json::Value::Object(map) => map.values().for_each(|v| arrays(v, into)),
        _ => {}
    }
}

/// A monitor of `field` from 0.1 ns, every 10 steps until `end`.
fn time_monitor(project: &mut Project, field: MonitorField, end: Option<&str>) {
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: format!("{field:?} over time"),
            kind: OutputKind::FieldMonitor {
                field,
                at: Sampling::Times {
                    start: "0.1".into(),
                    end: end.map(Into::into),
                    every: Some("10".into()),
                },
                region: None,
                precision: Default::default(),
            },
        })
        .unwrap();
}

#[test]
fn a_dielectric_cylinder_scatters_alike_on_the_gpu() {
    for psi in ["90", "0"] {
        let mut project = project("60", "60", Boundary::Open, Boundary::Open);
        let rod = material(&mut project, "6", "0");
        project
            .create_object(ObjectInput::new(
                "rod",
                rod,
                Shape::Circle {
                    center: Point::xz("30".into(), "30".into()),
                    radius: "8".into(),
                },
            ))
            .unwrap();
        plane_wave(&mut project, "30", psi);
        probe(&mut project, ProbeField::E, Component::Y, ("20", "45"));
        probe(&mut project, ProbeField::H, Component::Y, ("40", "15"));
        monitor(&mut project, "5", None);
        time_monitor(&mut project, MonitorField::E, None);
        time_monitor(&mut project, MonitorField::PowerFlow, Some("1.2"));
        if let Some(results) = both(&mut project, "20", "2") {
            agree(&results, 1e-4);
        }
    }
}

#[test]
fn a_conductor_with_conformal_walls_scatters_alike_on_the_gpu() {
    for psi in ["90", "0"] {
        let mut project = project("60", "60", Boundary::Open, Boundary::Open);
        project
            .create_object(ObjectInput::new(
                "rod",
                MaterialId(1),
                Shape::Circle {
                    center: Point::xz("30".into(), "30".into()),
                    radius: "7.3".into(),
                },
            ))
            .unwrap();
        plane_wave(&mut project, "20", psi);
        probe(&mut project, ProbeField::E, Component::Y, ("15", "50"));
        probe(&mut project, ProbeField::E, Component::X, ("45", "10"));
        time_monitor(&mut project, MonitorField::E, None);
        time_monitor(&mut project, MonitorField::SurfaceCurrent, None);
        time_monitor(&mut project, MonitorField::SurfaceCharge, None);
        super::voltage(&mut project, ("10", "20"), ("50", "40"));
        super::current(&mut project, ("20", "20"), ("40", "40"));
        project
            .create_output(OutputInput {
                placing: Default::default(),
                name: "far field".into(),
                kind: OutputKind::FarField {
                    frequency: "5".into(),
                    region: None,
                    step: Some("10".into()),
                },
            })
            .unwrap();
        if let Some(results) = both(&mut project, "20", "2") {
            agree(&results, 1e-4);
        }
    }
}

#[test]
fn a_lossy_slab_in_a_periodic_cell_balances_alike_on_the_gpu() {
    for psi in ["90", "0"] {
        let mut project = project("10", "100", Boundary::Periodic, Boundary::Open);
        let slab = material(&mut project, "4", "0.2");
        project
            .create_object(ObjectInput::new(
                "slab",
                slab,
                Shape::rectangle(("0", "40"), ("10", "50")),
            ))
            .unwrap();
        plane_wave(&mut project, "0", psi);
        energy_balance(&mut project);
        monitor(&mut project, "5", None);
        if let Some(results) = both(&mut project, "30", "3") {
            agree(&results, 1e-4);
            let [cpu, gpu] = results.each_ref().map(balance_of);
            let incident = real(&cpu.incident.data);
            let scale = incident.iter().fold(0f64, |m, v| m.max(v.abs()));
            for (a, b) in [
                (&cpu.incident, &gpu.incident),
                (&cpu.faces, &gpu.faces),
                (&cpu.materials, &gpu.materials),
                (&cpu.residual, &gpu.residual),
            ] {
                let off = real(&a.data)
                    .iter()
                    .zip(real(&b.data))
                    .map(|(x, y)| (x - y).abs())
                    .fold(0.0, f64::max);
                assert!(
                    off < 1e-4 * scale,
                    "ψ {psi}: balance off by {off:e} of {scale:e}"
                );
            }
        }
    }
}

#[test]
fn a_slab_guide_between_ports_transmits_alike_on_the_gpu() {
    for system in [System::TmY, System::TeY] {
        let mut project = project_in("40", "60", Boundary::Open, Boundary::Open, ("7", "10"));
        let core = material(&mut project, "10", "0");
        project
            .create_object(ObjectInput::new(
                "core",
                core,
                Shape::rectangle(("16", "0"), ("24", "60")),
            ))
            .unwrap();
        eigen_port(&mut project, "in", Face::ZMin, &[(system, 1)], None);
        eigen_port(&mut project, "out", Face::ZMax, &[(system, 1)], None);
        s_parameters(&mut project);
        time_monitor(&mut project, MonitorField::E, None);
        if let Some(results) = both(&mut project, "20", "4") {
            agree(&results, 1e-4);
        }
    }
}

/// Seconds of stepping per point and step of `solver` on a 300 mm square
/// of open vacuum around a dielectric rod at `cells` per wavelength, with
/// or without an E monitor over time: the difference of two durations, so
/// meshing and setup cancel.
fn stepping(
    solver: &dyn crate::jobs::solver::Solver,
    cells: &str,
    monitored: bool,
) -> (usize, f64) {
    let mut project = project("300", "300", Boundary::Open, Boundary::Open);
    let rod = material(&mut project, "4", "0");
    project
        .create_object(ObjectInput::new(
            "rod",
            rod,
            Shape::Circle {
                center: Point::xz("150".into(), "150".into()),
                radius: "40".into(),
            },
        ))
        .unwrap();
    plane_wave(&mut project, "30", "90");
    probe(&mut project, ProbeField::E, Component::Y, ("100", "200"));
    if monitored {
        time_monitor(&mut project, MonitorField::E, None);
    }
    let mut time = |duration: &str| {
        let id = solver.info().id;
        let setup = project
            .create_setup(SetupInput {
                name: format!("{id} {}", project.revision()),
                setup: SolverSetup::new(&id)
                    .with("cells_per_wavelength", cells)
                    .with("min_cell_size", "0.01")
                    .with_choice("stop", "duration")
                    .with("duration", duration)
                    .with_diagnostic("mesh"),
            })
            .unwrap();
        let spec = JobSpec::new(&project, setup, None).unwrap();
        let start = std::time::Instant::now();
        let results = run_job(&spec, solver, &mut RunContext::detached()).unwrap();
        let elapsed = start.elapsed().as_secs_f64();
        let mesh = results
            .diagnostics
            .iter()
            .find(|d| d.id == "mesh")
            .expect("the mesh diagnostic");
        let points = mesh.arrays["x"].array.shape[0] * mesh.arrays["z"].array.shape[0];
        (elapsed, points)
    };
    let (short, points) = time("1");
    let (long, _) = time("3");
    (points, (long - short))
}

#[test]
#[ignore = "a benchmark: cargo test --release benchmark -- --ignored --nocapture"]
fn benchmark() {
    if gpu::probe().is_err() {
        return;
    }
    for cells in std::env::var("CELLS")
        .unwrap_or("80".into())
        .split(',')
        .map(str::to_owned)
        .collect::<Vec<_>>()
    {
        for monitored in [false, true] {
            // Its snapshots would take gigabytes.
            if monitored && cells == "160" {
                continue;
            }
            let (points, cpu) = stepping(&Fdtd2d, &cells, monitored);
            let (_, gpu) = stepping(&Fdtd2dGpu, &cells, monitored);
            eprintln!(
                "{cells} cells per λ, {points} points{}: CPU {cpu:.3} s, GPU {gpu:.3} s for 2 ns, {:.1}×",
                if monitored { ", E monitor" } else { "" },
                cpu / gpu
            );
        }
    }
}

#[test]
#[ignore = "prints the GPU found"]
fn adapter() {
    eprintln!("adapter: {:?}", gpu::probe());
}
