//! Checks against analytic solutions. Units: mm, GHz, ns.

use super::{Fdtd3d, Fdtd3dGpu};
use crate::{
    data::{
        domain::{Boundary, Dimension, DomainPatch, Faces},
        excitation::{Direction, ExcitationInput, ExcitationKind, Polarization},
        geometry::{Point, Region},
        material::{MaterialId, MaterialInput, MaterialKind, NormalMaterial},
        object::{ObjectInput, Shape},
        output::{Component, MonitorField, OutputInput, OutputKind, ProbeField, Sampling},
        project::Project,
        setup::{SetupInput, SolverSetup},
        units::{Interval, Units},
    },
    jobs::{
        Job, JobSpec,
        results::{Array, ArrayData, Complex, Grid, OutputData, Results},
        solver::{JobError, RunContext, Solver, run_job},
    },
    waveform::Waveform,
};
use std::f64::consts::PI;

const C_0: f64 = super::medium::C_0;
const VACUUM: MaterialId = MaterialId(0);
const PEC: MaterialId = MaterialId(1);

fn point(x: &str, y: &str, z: &str) -> Point<String> {
    Point {
        x: Some(x.into()),
        y: Some(y.into()),
        z: Some(z.into()),
    }
}

fn cuboid(min: (&str, &str, &str), max: (&str, &str, &str)) -> Shape<String> {
    Shape::Box {
        min: point(min.0, min.1, min.2),
        max: point(max.0, max.1, max.2),
    }
}

/// A project of vacuum from the origin to `size` mm, 1–10 GHz, with no
/// padding: faces along x and y `side`, along z `ends`.
fn project(size: (&str, &str, &str), side: Boundary, ends: Boundary) -> Project {
    let mut project = Project::new(
        "fdtd 3d".into(),
        Dimension::Three,
        Units::default(),
        Interval::new("1".into(), "10".into()),
    )
    .unwrap();
    project
        .update_domain(DomainPatch {
            boundaries: Some(Faces {
                x_min: Some(side),
                x_max: Some(side),
                y_min: Some(side),
                y_max: Some(side),
                z_min: ends,
                z_max: ends,
            }),
            padding: Some(Faces::all(Dimension::Three, "0".to_owned())),
            ..Default::default()
        })
        .unwrap();
    project
        .create_object(ObjectInput::new(
            "space",
            VACUUM,
            cuboid(("0", "0", "0"), size),
        ))
        .unwrap();
    project
}

/// A plane wave of amplitude 1 along (θ, φ), E at ψ from θ̂.
fn plane_wave(project: &mut Project, theta: &str, phi: &str, psi: &str) {
    project
        .create_excitation(ExcitationInput {
            name: format!("wave {theta} {phi} {psi}"),
            signal: None,
            kind: ExcitationKind::PlaneWave {
                direction: Direction {
                    theta: theta.into(),
                    phi: phi.into(),
                },
                polarization: Polarization { angle: psi.into() },
                amplitude: "1".into(),
                ellipticity: None,
                reference_frequency: None,
            },
        })
        .unwrap();
}

fn probe(project: &mut Project, component: Component, at: (&str, &str, &str)) {
    project
        .create_output(OutputInput {
            name: format!("E{component:?} at {at:?}"),
            kind: OutputKind::FieldProbe {
                field: ProbeField::E,
                component,
                position: point(at.0, at.1, at.2),
                band: None,
                conversion: None,
            },
        })
        .unwrap();
}

/// A frequency monitor of E along the line x = y = `middle` mm.
fn line_monitor(project: &mut Project, frequency: &str, middle: &str, length: &str) {
    project
        .create_output(OutputInput {
            name: format!("E at {frequency}"),
            kind: OutputKind::FieldMonitor {
                field: MonitorField::E,
                at: Sampling::Frequency {
                    frequency: frequency.into(),
                },
                region: Some(Region {
                    min: point(middle, middle, "0"),
                    max: point(middle, middle, length),
                }),
            },
        })
        .unwrap();
}

fn material(project: &mut Project, epsilon_r: &str, sigma: &str) -> MaterialId {
    project
        .create_material(MaterialInput {
            name: format!("ε {epsilon_r} σ {sigma}"),
            preview_color: None,
            kind: MaterialKind::Normal(NormalMaterial {
                epsilon_r: epsilon_r.into(),
                mu_r: "1".into(),
                sigma: sigma.into(),
                sigma_m: "0".into(),
                electric_dispersion: Vec::new(),
                magnetic_dispersion: Vec::new(),
                loss_tangent: None,
                magnetic_loss_tangent: None,
                dispersion_table: None,
                magnetic_dispersion_table: None,
                anisotropy: None,
                nonlinear: None,
            }),
        })
        .unwrap()
}

fn run_setup(
    project: &mut Project,
    setup: SolverSetup<String>,
) -> Result<Results<Array>, JobError> {
    run_on(project, setup, &Fdtd3d)
}

fn run_on(
    project: &mut Project,
    setup: SolverSetup<String>,
    solver: &dyn Solver,
) -> Result<Results<Array>, JobError> {
    let setup = project
        .create_setup(SetupInput {
            name: format!("td {}", project.revision()),
            setup,
        })
        .unwrap();
    let spec = JobSpec::new(project, setup, None).unwrap();
    let _ = Job::queued(&spec).unwrap();
    run_job(&spec, solver, &mut RunContext::detached())
}

/// A run at `cells` per wavelength to −60 dB.
fn run(project: &mut Project, cells: &str) -> Results<Array> {
    run_setup(
        project,
        SolverSetup::new("fdtd_3d")
            .with("cells_per_wavelength", cells)
            .with("min_cell_size", "0.01")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-60"),
    )
    .unwrap()
}

fn real(data: &ArrayData) -> &[f64] {
    match data {
        ArrayData::Real(values) => values,
        ArrayData::Complex(_) => panic!("real values expected"),
    }
}

fn complex(data: &ArrayData) -> &[Complex] {
    match data {
        ArrayData::Complex(values) => values,
        ArrayData::Real(_) => panic!("complex values expected"),
    }
}

/// `(start, step, values)` of a probe result.
fn signal(results: &Results<Array>, index: usize) -> (f64, f64, Vec<f64>) {
    let OutputData::TimeSignal(signal) = &results.outputs[index].data else {
        panic!("time signal expected");
    };
    (
        signal.start,
        signal.step,
        real(&signal.values.data).to_vec(),
    )
}

/// The largest difference between a probe's signal and the project's
/// default Gaussian, scaled by `share`, delayed by `delay` s.
fn probe_error(results: &Results<Array>, index: usize, share: f64, delay: f64) -> f64 {
    let mut waveform = Waveform::gaussian(1e9, 10e9);
    let (start, step, values) = signal(results, index);
    values
        .iter()
        .enumerate()
        .map(|(n, value)| {
            let expected = share * waveform.value(start + n as f64 * step - delay).unwrap();
            (value - expected).abs()
        })
        .fold(0.0, f64::max)
}

/// A frequency monitor's E along z: `(z, E)` of `component` (0, 1, 2).
fn along_z(results: &Results<Array>, index: usize, component: usize) -> Vec<(f64, Complex)> {
    let OutputData::FieldSnapshot(snapshot) = &results.outputs[index].data else {
        panic!("field snapshot expected");
    };
    let Grid::Rectilinear { z: Some(z), .. } = &snapshot.grid else {
        panic!("a rectilinear grid expected");
    };
    let values = complex(&[&snapshot.x, &snapshot.y, &snapshot.z][component].data);
    real(&z.data)
        .iter()
        .copied()
        .zip(values.iter().copied())
        .collect()
}

#[test]
fn a_normal_plane_wave_crosses_a_periodic_cell_unchanged() {
    for (psi, component, other) in [
        ("0", Component::X, Component::Y),
        ("90", Component::Y, Component::X),
    ] {
        let mut project = project(("6", "6", "60"), Boundary::Periodic, Boundary::Open);
        plane_wave(&mut project, "0", "0", psi);
        probe(&mut project, component, ("3", "3", "15"));
        probe(&mut project, component, ("1", "5", "45"));
        probe(&mut project, other, ("3", "3", "30"));
        let results = run(&mut project, "30");
        for (index, z) in [(0, 15e-3), (1, 45e-3)] {
            let error = probe_error(&results, index, 1.0, z / C_0);
            assert!(error < 0.01, "ψ {psi}: E at z = {z} m is off by {error}");
        }
        let (_, _, cross) = signal(&results, 2);
        let worst = cross.iter().map(|v| v.abs()).fold(0.0, f64::max);
        assert!(worst < 1e-9, "ψ {psi}: the cross component reaches {worst}");
    }
}

#[test]
fn oblique_plane_waves_cross_an_open_box_unchanged_and_leave_nothing_behind() {
    for (theta, phi, psi) in [
        (30.0f64, 0.0f64, 0.0f64),
        (45.0, 30.0, 90.0),
        (60.0, 120.0, 40.0),
    ] {
        let mut project = project(("40", "40", "40"), Boundary::Open, Boundary::Open);
        plane_wave(
            &mut project,
            &theta.to_string(),
            &phi.to_string(),
            &psi.to_string(),
        );
        let (k, e) = crate::data::excitation::plane_wave_vectors(
            theta.to_radians(),
            phi.to_radians(),
            psi.to_radians(),
        );
        let inside = [("20", "20", "20"), ("28", "12", "30")];
        for at in inside {
            for component in [Component::X, Component::Y, Component::Z] {
                probe(&mut project, component, at);
            }
        }
        // In the scattered field, between the box and the PML.
        probe(&mut project, Component::X, ("0.5", "20", "20"));
        probe(&mut project, Component::Y, ("20", "39.5", "20"));
        let results = run_setup(
            &mut project,
            SolverSetup::new("fdtd_3d")
                .with("cells_per_wavelength", "25")
                .with("min_cell_size", "0.01")
                .with_choice("stop", "duration")
                .with("duration", "3"),
        )
        .unwrap();
        // The wave reaches the extent at the corner nearest it.
        let corner: f64 = k.iter().map(|k| k.min(0.0) * 40e-3).sum();
        let mut index = 0;
        for (x, y, z) in inside {
            let at = [x, y, z].map(|v| v.parse::<f64>().unwrap() * 1e-3);
            let delay = (k[0] * at[0] + k[1] * at[1] + k[2] * at[2] - corner) / C_0;
            for share in e {
                let error = probe_error(&results, index, share, delay);
                assert!(
                    error < 0.03,
                    "θ {theta} φ {phi} ψ {psi}: probe {index} is off by {error}"
                );
                index += 1;
            }
        }
        // Nothing comes back from the PML once the pulse has left, nor
        // stays behind at the box's faces.
        for probe in 0..index + 2 {
            let (start, step, values) = signal(&results, probe);
            let after = values
                .iter()
                .enumerate()
                .filter(|(n, _)| start + *n as f64 * step > 2.0e-9)
                .map(|(_, value)| value.abs())
                .fold(0.0, f64::max);
            assert!(
                after < 1e-4,
                "θ {theta} φ {phi} ψ {psi}: probe {probe} sees {after} after the pulse"
            );
        }
    }
}

/// The analytic field at `z` of a unit plane wave from z = 0 hitting a slab
/// of relative permittivity `eps` from `z1` to `z2` (m).
fn slab_field(frequency: f64, eps: Complex, z1: f64, z2: f64, z: f64) -> Complex {
    let sqrt = |z: Complex| Complex::cis(z.arg() / 2.0) * z.abs().sqrt();
    let one = Complex::new(1.0, 0.0);
    let k = 2.0 * PI * frequency / C_0;
    let eta = sqrt(one / eps);
    let index = sqrt(eps);
    let r12 = (eta - one) / (eta + one);
    let r21 = r12 * -1.0;
    let (t12, t21) = (eta * 2.0 / (eta + one), one * 2.0 / (eta + one));
    let phase = (Complex::new(0.0, -1.0) * index * (k * (z2 - z1))).exp();
    let denominator = one - r21 * r21 * phase * phase;
    if z < z1 {
        let rho = r12 + t12 * t21 * r21 * phase * phase / denominator;
        Complex::cis(-k * z) + rho * Complex::cis(-k * z1) * Complex::cis(-k * (z1 - z))
    } else {
        let tau = t12 * t21 * phase / denominator;
        Complex::cis(-k * z1) * tau * Complex::cis(-k * (z - z2))
    }
}

#[test]
fn a_slab_across_a_periodic_cell_reflects_and_transmits_as_the_analytic_slab() {
    for (psi, component) in [("0", 0), ("90", 1)] {
        let mut project = project(("2", "2", "100"), Boundary::Periodic, Boundary::Open);
        let slab = material(&mut project, "4", "0.2");
        project
            .create_object(ObjectInput::new(
                "slab",
                slab,
                cuboid(("0", "0", "40"), ("2", "2", "50")),
            ))
            .unwrap();
        plane_wave(&mut project, "0", "0", psi);
        for frequency in ["3", "5", "8"] {
            line_monitor(&mut project, frequency, "1", "100");
        }
        let results = run(&mut project, "60");
        for (index, frequency) in [3e9, 5e9, 8e9].into_iter().enumerate() {
            let omega = 2.0 * PI * frequency;
            let eps = Complex::new(4.0, -0.2 / (omega * super::medium::EPS_0));
            let worst = along_z(&results, index, component)
                .into_iter()
                .filter(|(z, _)| !(40e-3..=50e-3).contains(z))
                .map(|(z, value)| (value - slab_field(frequency, eps, 40e-3, 50e-3, z)).abs())
                .fold(0.0, f64::max);
            assert!(worst < 0.015, "ψ {psi} at {frequency} Hz: off by {worst}");
        }
    }
}

#[test]
fn a_conducting_sheet_reflects_everything() {
    let mut project = project(("2", "2", "100"), Boundary::Periodic, Boundary::Open);
    project
        .create_object(ObjectInput::new(
            "sheet",
            PEC,
            cuboid(("0", "0", "50"), ("2", "2", "60")),
        ))
        .unwrap();
    plane_wave(&mut project, "0", "0", "0");
    line_monitor(&mut project, "5", "1", "100");
    let results = run(&mut project, "60");
    let k = 2.0 * PI * 5e9 / C_0;
    let worst = along_z(&results, 0, 0)
        .into_iter()
        .map(|(z, value)| {
            let expected = if z < 50e-3 {
                Complex::cis(-k * z) - Complex::cis(-k * (100e-3 - z))
            } else {
                Complex::ZERO
            };
            (value - expected).abs()
        })
        .fold(0.0, f64::max);
    assert!(worst < 0.01, "off by {worst}");
}

#[test]
fn a_sphere_scatters_symmetrically_about_its_planes_of_symmetry() {
    for conductor in [true, false] {
        let mut project = project(("40", "40", "40"), Boundary::Open, Boundary::Open);
        let sphere = if conductor {
            PEC
        } else {
            material(&mut project, "4", "0")
        };
        project
            .create_object(ObjectInput::new(
                "sphere",
                sphere,
                Shape::Sphere {
                    center: point("20", "20", "20"),
                    radius: "7".into(),
                },
            ))
            .unwrap();
        // Along z, E along x: the fields mirror about x = 20 and y = 20.
        plane_wave(&mut project, "0", "0", "0");
        for at in [
            ("12", "20", "10"),
            ("28", "20", "10"),
            ("20", "12", "30"),
            ("20", "28", "30"),
        ] {
            probe(&mut project, Component::X, at);
        }
        let results = run_setup(
            &mut project,
            SolverSetup::new("fdtd_3d")
                .with("cells_per_wavelength", "15")
                .with("min_cell_size", "0.01")
                .with_choice("stop", "duration")
                .with("duration", "2"),
        )
        .unwrap();
        for (a, b) in [(0, 1), (2, 3)] {
            let (_, _, first) = signal(&results, a);
            let (_, _, second) = signal(&results, b);
            let peak = first.iter().map(|v| v.abs()).fold(0.0, f64::max);
            let worst = first
                .iter()
                .zip(&second)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f64::max);
            assert!(peak > 0.1, "probe {a} sees nothing");
            assert!(worst < 1e-3 * peak, "probes {a} and {b} differ by {worst}");
        }
    }
}

/// Steps per second on a grid of about a million points: a dielectric
/// sphere in an open box, 2 ns.
fn speed_of(solver: &dyn Solver, id: &str) {
    let mut project = project(("60", "60", "60"), Boundary::Open, Boundary::Open);
    let sphere = material(&mut project, "4", "0");
    project
        .create_object(ObjectInput::new(
            "sphere",
            sphere,
            Shape::Sphere {
                center: point("30", "30", "30"),
                radius: "10".into(),
            },
        ))
        .unwrap();
    plane_wave(&mut project, "0", "0", "0");
    probe(&mut project, Component::X, ("30", "30", "50"));
    let cells = std::env::var("CELLS").unwrap_or_else(|_| "20".into());
    let duration = std::env::var("DURATION").unwrap_or_else(|_| "2".into());
    let started = std::time::Instant::now();
    let results = run_on(
        &mut project,
        SolverSetup::new(id)
            .with("cells_per_wavelength", &cells)
            .with("min_cell_size", "0.01")
            .with_choice("stop", "duration")
            .with("duration", &duration),
        solver,
    )
    .unwrap();
    let elapsed = started.elapsed().as_secs_f64();
    let steps = signal(&results, 0).2.len();
    eprintln!(
        "{id}, {cells} cells per wavelength: {steps} steps in {elapsed:.2} s: {:.1} steps/s",
        steps as f64 / elapsed
    );
}

#[test]
#[ignore = "a benchmark: cargo test --release -p odezva-solvers-3d speed -- --ignored --nocapture"]
fn speed() {
    speed_of(&Fdtd3d, "fdtd_3d");
}

#[test]
#[ignore = "a benchmark: cargo test --release -p odezva-solvers-3d speed -- --ignored --nocapture"]
fn speed_gpu() {
    if super::gpu::probe().is_err() {
        return;
    }
    speed_of(&Fdtd3dGpu, "fdtd_3d_gpu");
}

/// Every output of two runs' results: probes' signals and monitors'
/// values, as flat lists of real numbers.
fn flat(results: &Results<Array>) -> Vec<Vec<f64>> {
    let values = |data: &ArrayData| match data {
        ArrayData::Real(values) => values.clone(),
        ArrayData::Complex(values) => values.iter().flat_map(|c| [c.re, c.im]).collect(),
    };
    results
        .outputs
        .iter()
        .map(|output| match &output.data {
            OutputData::TimeSignal(signal) => values(&signal.values.data),
            OutputData::FieldSnapshot(snapshot) => [&snapshot.x, &snapshot.y, &snapshot.z]
                .into_iter()
                .flat_map(|array| values(&array.data))
                .collect(),
            OutputData::FieldSeries(series) => [&series.x, &series.y, &series.z]
                .into_iter()
                .flat_map(|array| values(&array.data))
                .collect(),
            other => panic!("unexpected output {other:?}"),
        })
        .collect()
}

/// The GPU steps every boundary, materials, conductors and plane waves as
/// the CPU does, to single precision.
#[test]
fn the_gpu_steps_as_the_cpu_does() {
    if let Err(why) = super::gpu::probe() {
        eprintln!("skipped: {why}");
        return;
    }
    // The walls take a wave along them with E across the electric ones and
    // H across the magnetic ones.
    for (side, y_side, ends, theta, phi, psi) in [
        (
            Boundary::Open,
            Boundary::Open,
            Boundary::Open,
            "35",
            "20",
            "30",
        ),
        (
            Boundary::Periodic,
            Boundary::Periodic,
            Boundary::Open,
            "0",
            "0",
            "30",
        ),
        (
            Boundary::Electric,
            Boundary::Magnetic,
            Boundary::Open,
            "180",
            "0",
            "0",
        ),
    ] {
        let mut project = project(("24", "24", "30"), side, ends);
        project
            .update_domain(DomainPatch {
                boundaries: Some(Faces {
                    x_min: Some(side),
                    x_max: Some(side),
                    y_min: Some(y_side),
                    y_max: Some(y_side),
                    z_min: ends,
                    z_max: ends,
                }),
                ..Default::default()
            })
            .unwrap();
        let dielectric = material(&mut project, "3", "0.05");
        project
            .create_object(ObjectInput::new(
                "sphere",
                dielectric,
                Shape::Sphere {
                    center: point("12", "12", "15"),
                    radius: "5".into(),
                },
            ))
            .unwrap();
        project
            .create_object(ObjectInput::new(
                "block",
                PEC,
                cuboid(("6", "6", "20"), ("10", "14", "22")),
            ))
            .unwrap();
        plane_wave(&mut project, theta, phi, psi);
        probe(&mut project, Component::X, ("12", "12", "8"));
        probe(&mut project, Component::Y, ("3", "20", "27"));
        probe(&mut project, Component::Z, ("0.5", "0.5", "0.5"));
        line_monitor(&mut project, "6", "11", "30");
        project
            .create_output(OutputInput {
                name: "E over time".into(),
                kind: OutputKind::FieldMonitor {
                    field: MonitorField::E,
                    at: Sampling::Times {
                        start: "0.2".into(),
                        end: Some("0.6".into()),
                        step: Some("0.1".into()),
                    },
                    region: None,
                },
            })
            .unwrap();
        let setup = |id: &str| {
            SolverSetup::new(id)
                .with("cells_per_wavelength", "12")
                .with("min_cell_size", "0.01")
                .with_choice("stop", "energy_decay")
                .with("level_db", "-30")
        };
        let cpu = run_on(&mut project, setup("fdtd_3d"), &Fdtd3d).unwrap();
        let gpu = run_on(&mut project, setup("fdtd_3d_gpu"), &Fdtd3dGpu).unwrap();
        let (cpu, gpu) = (flat(&cpu), flat(&gpu));
        assert_eq!(cpu.len(), gpu.len());
        for (index, (a, b)) in cpu.iter().zip(&gpu).enumerate() {
            assert_eq!(
                a.len(),
                b.len(),
                "{side:?}: output {index} differs in length"
            );
            let peak = a.iter().map(|v| v.abs()).fold(0.0, f64::max);
            let worst = a
                .iter()
                .zip(b)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f64::max);
            eprintln!(
                "{side:?}: output {index}, peak {peak:.3e}, off by {:.2e}",
                worst / peak
            );
            assert!(peak > 0.0, "{side:?}: output {index} sees nothing");
            assert!(
                worst < 1e-4 * peak,
                "{side:?}: output {index} is off by {worst} of {peak}"
            );
        }
    }
}

/// Between metal walls the waves near the channel's cutoff barely move
/// along the open ends' PML. Without its stretch κ, a scatterer kept them
/// growing long after the pulse had passed: from 2·10⁻⁴ at 12 ns to
/// 1.3·10⁻³ at 40 ns here, where with κ they keep decaying.
#[test]
fn metal_walls_with_a_scatterer_stay_stable() {
    // E across the electric x faces and H across the magnetic y faces, as
    // a plane wave along them must have.
    let mut project = project(("24", "24", "30"), Boundary::Electric, Boundary::Open);
    project
        .update_domain(DomainPatch {
            boundaries: Some(Faces {
                x_min: Some(Boundary::Electric),
                x_max: Some(Boundary::Electric),
                y_min: Some(Boundary::Magnetic),
                y_max: Some(Boundary::Magnetic),
                z_min: Boundary::Open,
                z_max: Boundary::Open,
            }),
            ..Default::default()
        })
        .unwrap();
    let dielectric = material(&mut project, "3", "0.05");
    project
        .create_object(ObjectInput::new(
            "sphere",
            dielectric,
            Shape::Sphere {
                center: point("12", "12", "15"),
                radius: "5".into(),
            },
        ))
        .unwrap();
    project
        .create_object(ObjectInput::new(
            "block",
            PEC,
            cuboid(("6", "6", "20"), ("10", "14", "22")),
        ))
        .unwrap();
    plane_wave(&mut project, "0", "0", "0");
    probe(&mut project, Component::X, ("12", "12", "8"));
    let results = run_setup(
        &mut project,
        SolverSetup::new("fdtd_3d")
            .with("cells_per_wavelength", "12")
            .with("min_cell_size", "0.01")
            .with_choice("stop", "duration")
            .with("duration", "40"),
    )
    .unwrap();
    let (_, step, values) = signal(&results, 0);
    let peak = |from: f64, to: f64| {
        values[(from * 1e-9 / step) as usize..(to * 1e-9 / step) as usize]
            .iter()
            .fold(0.0_f64, |peak, value| peak.max(value.abs()))
    };
    let (early, late) = (peak(12.0, 16.0), peak(36.0, 40.0));
    assert!(late < early, "{late} after 36 ns, {early} after 12 ns");
}
