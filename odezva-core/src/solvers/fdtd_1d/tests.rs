//! Checks against analytic solutions. Units: mm, GHz, ns.

use super::{Fdtd1d, signal::Waveform};
use crate::{
    data::{
        domain::{Boundary, DomainPatch, Face, Faces},
        excitation::{Direction, ExcitationInput, ExcitationKind, Polarization},
        material::{MaterialId, MaterialInput, MaterialKind, NormalMaterial},
        object::{ObjectInput, Shape},
        output::{Component, MonitorField, OutputInput, OutputKind, ProbeField, Sampling},
        project::{Project, ProjectId},
        setup::{Mesh, SetupInput, SolverSetup, StopCriterion},
        signal::{SignalInput, SignalKind},
        units::{Interval, Units},
    },
    jobs::{
        Job, JobSpec,
        results::{ArrayData, Complex, OutputData, Results},
        solver::{JobError, RunContext, SolverError, run_job},
    },
};
use std::f64::consts::PI;

const C_0: f64 = super::medium::C_0;
const VACUUM: MaterialId = MaterialId(0);

/// A project from 0 to `length` mm, 1–10 GHz, filled with vacuum.
fn project(length: &str) -> Project {
    let mut project = Project::new(
        "fdtd".into(),
        crate::data::domain::Dimension::One,
        Units::default(),
        Interval::new("1".into(), "10".into()),
    )
    .unwrap();
    project
        .create_object(ObjectInput::new(
            "space",
            VACUUM,
            Shape::interval("0", length),
        ))
        .unwrap();
    project
}

fn boundaries(project: &mut Project, z_min: Boundary, z_max: Boundary) {
    project
        .update_domain(DomainPatch {
            boundaries: Some(Faces { z_min, z_max }),
            ..Default::default()
        })
        .unwrap();
}

fn plane_wave(project: &mut Project, direction: Direction, polarization: Polarization) {
    project
        .create_excitation(ExcitationInput {
            name: "wave".into(),
            signal: None,
            kind: ExcitationKind::PlaneWave {
                direction,
                polarization,
                amplitude: "1".into(),
            },
        })
        .unwrap();
}

fn probe(project: &mut Project, field: ProbeField, component: Component, position: &str) {
    project
        .create_output(OutputInput {
            name: format!("{field:?}{component:?} at {position}"),
            kind: OutputKind::FieldProbe {
                field,
                component,
                position: position.into(),
            },
        })
        .unwrap();
}

fn monitor(project: &mut Project, field: MonitorField, frequency: &str) {
    project
        .create_output(OutputInput {
            name: format!("{field:?} at {frequency}"),
            kind: OutputKind::FieldMonitor {
                field,
                at: Sampling::Frequency {
                    frequency: frequency.into(),
                },
            },
        })
        .unwrap();
}

fn run_with(
    project: &mut Project,
    stop: StopCriterion<String>,
) -> Result<Results<crate::jobs::results::Array>, JobError> {
    let setup = project
        .create_setup(SetupInput {
            name: format!("td {}", project.revision()),
            setup: SolverSetup::TimeDomain {
                mesh: Mesh {
                    cells_per_wavelength: "30".into(),
                    min_cell_size: "0.01".into(),
                },
                stop,
                excitations: None,
            },
        })
        .unwrap();
    let spec = JobSpec::new(project, setup).unwrap();
    let _ = Job::queued(ProjectId::random(), project, &spec);
    run_job(&spec, &Fdtd1d, &mut RunContext::detached())
}

fn run(project: &mut Project) -> Results<crate::jobs::results::Array> {
    run_with(
        project,
        StopCriterion::EnergyDecay {
            level_db: "-60".into(),
        },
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
fn signal(results: &Results<crate::jobs::results::Array>, index: usize) -> (f64, f64, Vec<f64>) {
    let OutputData::TimeSignal(signal) = &results.outputs[index].data else {
        panic!("time signal expected");
    };
    (
        signal.start,
        signal.step,
        real(&signal.values.data).to_vec(),
    )
}

/// `(positions, x, y, z)` of a frequency monitor result.
fn snapshot(
    results: &Results<crate::jobs::results::Array>,
    index: usize,
) -> (Vec<f64>, [Vec<Complex>; 3]) {
    let OutputData::FieldSnapshot(snapshot) = &results.outputs[index].data else {
        panic!("field snapshot expected");
    };
    (
        real(&snapshot.positions.data).to_vec(),
        [&snapshot.x, &snapshot.y, &snapshot.z].map(|array| complex(&array.data).to_vec()),
    )
}

/// The project's default Gaussian, as a function of time.
fn gaussian() -> impl FnMut(f64) -> f64 {
    let mut waveform = Waveform::gaussian(1e9, 10e9);
    move |t| waveform.value(t).unwrap()
}

#[test]
fn a_plane_wave_crosses_vacuum_unchanged() {
    let mut project = project("100");
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    probe(&mut project, ProbeField::E, Component::X, "20");
    probe(&mut project, ProbeField::E, Component::X, "80");
    probe(&mut project, ProbeField::H, Component::Y, "80");
    probe(&mut project, ProbeField::E, Component::Y, "80");
    let results = run(&mut project);

    let mut expected = gaussian();
    let eta_0 = super::medium::MU_0 * C_0;
    for (index, z) in [(0, 20e-3), (1, 80e-3)] {
        let (start, step, values) = signal(&results, index);
        let error = values
            .iter()
            .enumerate()
            .map(|(n, value)| (value - expected(start + n as f64 * step - z / C_0)).abs())
            .fold(0.0, f64::max);
        assert!(error < 0.01, "E at {z} m is off by {error}");
    }
    // Hᵧ = Eₓ / η₀, half a step later; no Eᵧ at all.
    let (start, step, values) = signal(&results, 2);
    let error = values
        .iter()
        .enumerate()
        .map(|(n, value)| (value * eta_0 - expected(start + n as f64 * step - 80e-3 / C_0)).abs())
        .fold(0.0, f64::max);
    assert!(error < 0.01, "H is off by {error}");
    assert!(signal(&results, 3).2.iter().all(|value| *value == 0.0));
}

#[test]
fn the_pml_absorbs_what_reaches_it() {
    let mut project = project("300");
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    probe(&mut project, ProbeField::E, Component::X, "5");
    let results = run(&mut project);
    let (start, step, values) = signal(&results, 0);
    // The pulse has passed after 1 ns; a reflection from z = 300 mm would
    // arrive 1.97 ns later.
    let after = values
        .iter()
        .enumerate()
        .filter(|(n, _)| start + *n as f64 * step > 1.0e-9)
        .map(|(_, value)| value.abs())
        .fold(0.0, f64::max);
    assert!(after < 1e-4, "reflection {after}");
}

#[test]
fn a_y_polarized_wave_travelling_down_has_its_own_fields() {
    let mut project = project("100");
    plane_wave(&mut project, Direction::MinusZ, Polarization::Y);
    probe(&mut project, ProbeField::E, Component::Y, "30");
    probe(&mut project, ProbeField::H, Component::X, "30");
    probe(&mut project, ProbeField::E, Component::X, "30");
    let results = run(&mut project);

    // Along −z from z = 100 mm: Eᵧ = s(t − (0.1 − z)/c), Hₓ = Eᵧ/η₀ (for
    // −z, E × H points along −z: Eᵧ Hₓ > 0 … −(Eᵧ Hₓ) ẑ).
    let mut expected = gaussian();
    let eta_0 = super::medium::MU_0 * C_0;
    let delay = 70e-3 / C_0;
    let (start, step, ey) = signal(&results, 0);
    let error = ey
        .iter()
        .enumerate()
        .map(|(n, value)| (value - expected(start + n as f64 * step - delay)).abs())
        .fold(0.0, f64::max);
    assert!(error < 0.01, "Eᵧ is off by {error}");
    let (start, step, hx) = signal(&results, 1);
    let error = hx
        .iter()
        .enumerate()
        .map(|(n, value)| (value * eta_0 - expected(start + n as f64 * step - delay)).abs())
        .fold(0.0, f64::max);
    assert!(error < 0.01, "Hₓ is off by {error}");
    assert!(signal(&results, 2).2.iter().all(|value| *value == 0.0));
}

fn sqrt(z: Complex) -> Complex {
    Complex::cis(z.arg() / 2.0) * z.abs().sqrt()
}

/// The analytic field at `z` of a unit plane wave from z = 0 hitting a slab
/// from `z1` to `z2` (m) with complex relative permittivity and
/// permeability (e^{jωt}: lossy parts are negative).
fn slab_field(frequency: f64, eps: Complex, mu: Complex, z1: f64, z2: f64, z: f64) -> Complex {
    let one = Complex::new(1.0, 0.0);
    let k = 2.0 * PI * frequency / C_0;
    let eta = sqrt(mu / eps);
    let index = sqrt(mu * eps);
    let r12 = (eta - one) / (eta + one);
    let r21 = r12 * -1.0;
    let (t12, t21) = (eta * 2.0 / (eta + one), one * 2.0 / (eta + one));
    // e^{-jδ} with δ = k n d.
    let phase = (Complex::new(0.0, -1.0) * index * (k * (z2 - z1))).exp();
    let denominator = one - r21 * r21 * phase * phase;
    if z < z1 {
        let rho = r12 + t12 * t21 * r21 * phase * phase / denominator;
        Complex::cis(-k * z) + rho * Complex::cis(-k * z1) * Complex::cis(-k * (z1 - z))
    } else {
        assert!(z > z2);
        let tau = t12 * t21 * phase / denominator;
        Complex::cis(-k * z1) * tau * Complex::cis(-k * (z - z2))
    }
}

#[test]
fn slabs_reflect_and_transmit_as_the_analytic_solution_says() {
    // (ε_r, σ S/m, μ_r, σm Ω/m)
    for (epsilon_r, sigma, mu_r, sigma_m) in [
        (4.0, 0.0, 1.0, 0.0),
        (2.0, 0.5, 1.0, 0.0),
        (1.5, 0.0, 3.0, 0.0),
        (2.0, 0.1, 2.0, 20_000.0),
    ] {
        let mut project = project("100");
        let slab = project
            .create_material(MaterialInput {
                name: "slab".into(),
                color: None,
                kind: MaterialKind::Normal(NormalMaterial {
                    epsilon_r: epsilon_r.to_string(),
                    mu_r: mu_r.to_string(),
                    sigma: sigma.to_string(),
                    sigma_m: sigma_m.to_string(),
                    electric_dispersion: Vec::new(),
                    magnetic_dispersion: Vec::new(),
                }),
            })
            .unwrap();
        // Objects may not overlap: vacuum, slab, vacuum.
        project
            .update_object(
                crate::data::object::ObjectId(0),
                crate::data::object::ObjectPatch {
                    shape: Some(Shape::interval("0", "40")),
                    ..Default::default()
                },
            )
            .unwrap();
        project
            .create_object(ObjectInput::new("slab", slab, Shape::interval("40", "50")))
            .unwrap();
        project
            .create_object(ObjectInput::new(
                "behind",
                VACUUM,
                Shape::interval("50", "100"),
            ))
            .unwrap();
        plane_wave(&mut project, Direction::PlusZ, Polarization::X);
        for frequency in ["3", "5", "8"] {
            monitor(&mut project, MonitorField::E, frequency);
        }
        let results = run(&mut project);

        for (index, frequency) in [3e9, 5e9, 8e9].into_iter().enumerate() {
            let omega = 2.0 * PI * frequency;
            let eps = Complex::new(epsilon_r, -sigma / (omega * super::medium::EPS_0));
            let mu = Complex::new(mu_r, -sigma_m / (omega * super::medium::MU_0));
            let (positions, [ex, ey, _]) = snapshot(&results, index);
            assert!(ey.iter().all(|value| *value == Complex::ZERO));
            let worst = positions
                .iter()
                .zip(&ex)
                .filter(|(z, _)| !(40e-3..=50e-3).contains(*z))
                .map(|(z, value)| (*value - slab_field(frequency, eps, mu, 40e-3, 50e-3, *z)).abs())
                .fold(0.0, f64::max);
            assert!(
                worst < 0.01,
                "ε_r {epsilon_r}, σ {sigma}, μ_r {mu_r}, σm {sigma_m} at {frequency} Hz: off by {worst}"
            );
        }
    }
}

#[test]
fn a_plane_wave_cannot_enter_through_a_wall() {
    let mut project = project("100");
    boundaries(&mut project, Boundary::Electric, Boundary::Open);
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    let setup = project
        .create_setup(SetupInput {
            name: "td".into(),
            setup: SolverSetup::TimeDomain {
                mesh: Mesh {
                    cells_per_wavelength: "20".into(),
                    min_cell_size: "0.01".into(),
                },
                stop: StopCriterion::Duration { time: "1".into() },
                excitations: None,
            },
        })
        .unwrap();
    let Err(crate::jobs::SubmitError::NotRunnable { issues }) = JobSpec::new(&project, setup)
    else {
        panic!("the setup should not run");
    };
    assert_eq!(
        issues[0].message,
        "plane wave 'wave' enters through z_min, which must be open, not electric"
    );
}

#[test]
fn walls_reflect_with_their_sign() {
    for (wall, sign) in [(Boundary::Electric, -1.0), (Boundary::Magnetic, 1.0)] {
        let mut project = project("100");
        boundaries(&mut project, Boundary::Open, wall);
        plane_wave(&mut project, Direction::PlusZ, Polarization::X);
        monitor(&mut project, MonitorField::E, "5");
        let results = run(&mut project);
        let (positions, [ex, ..]) = snapshot(&results, 0);
        let k = 2.0 * PI * 5e9 / C_0;
        let worst = positions
            .iter()
            .zip(&ex)
            .map(|(z, value)| {
                let expected = Complex::cis(-k * z) + Complex::cis(-k * (0.2 - z)) * sign;
                (*value - expected).abs()
            })
            .fold(0.0, f64::max);
        assert!(worst < 0.01, "{wall:?}: off by {worst}");
    }
}

#[test]
fn power_flow_is_the_incident_power() {
    let mut project = project("100");
    plane_wave(&mut project, Direction::PlusZ, Polarization::Y);
    monitor(&mut project, MonitorField::PowerFlow, "5");
    let results = run(&mut project);
    let (_, [x, y, z]) = snapshot(&results, 0);
    let eta_0 = super::medium::MU_0 * C_0;
    assert!(x.iter().chain(&y).all(|value| *value == Complex::ZERO));
    // ½ |E|² / η₀ along +z for a 1 V/m wave.
    for value in &z {
        assert!((value.re * eta_0 * 2.0 - 1.0).abs() < 0.01, "{value:?}");
        assert!(value.im.abs() * eta_0 < 0.01);
    }
}

#[test]
fn a_port_launches_one_watt_per_square_metre() {
    let mut project = project("100");
    project
        .create_excitation(ExcitationInput {
            name: "port".into(),
            signal: None,
            kind: ExcitationKind::port(Face::ZMax),
        })
        .unwrap();
    monitor(&mut project, MonitorField::PowerFlow, "5");
    let results = run(&mut project);
    let (_, [.., z]) = snapshot(&results, 0);
    // From z-max downwards: ½ |E|²/η = ½ W/m² for E = √η, along −z.
    for value in &z {
        assert!((value.re + 0.5).abs() < 0.01, "{value:?}");
    }
}

#[test]
fn the_stop_criteria_decide_the_run_length() {
    let mut project = project("100");
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    probe(&mut project, ProbeField::E, Component::X, "50");
    let results = run_with(&mut project, StopCriterion::Duration { time: "2".into() }).unwrap();
    let (_, step, values) = signal(&results, 0);
    let duration = (values.len() - 1) as f64 * step;
    assert!((duration - 2e-9).abs() <= step, "{duration}");

    // The pulse ends at 0.8 ns and leaves the domain 0.33 ns later.
    let results = run(&mut project);
    let (_, step, values) = signal(&results, 0);
    let duration = (values.len() - 1) as f64 * step;
    assert!((0.8e-9..2e-9).contains(&duration), "{duration}");
}

#[test]
fn expression_signals_are_evaluated_in_project_time_units() {
    let mut project = project("100");
    let burst = project
        .create_signal(SignalInput {
            name: "burst".into(),
            kind: SignalKind::Expression {
                // 2 GHz for 1 ns; $t in ns.
                waveform: "sin(2*PI*2*$t)".into(),
                duration: "1".into(),
            },
        })
        .unwrap();
    project
        .create_excitation(ExcitationInput {
            name: "wave".into(),
            signal: Some(burst),
            kind: ExcitationKind::PlaneWave {
                direction: Direction::PlusZ,
                polarization: Polarization::X,
                amplitude: "2".into(),
            },
        })
        .unwrap();
    probe(&mut project, ProbeField::E, Component::X, "30");
    let results = run_with(&mut project, StopCriterion::Duration { time: "1.5".into() }).unwrap();
    let (start, step, values) = signal(&results, 0);
    let delay = 30e-3 / C_0;
    let error = values
        .iter()
        .enumerate()
        .map(|(n, value)| {
            let t = start + n as f64 * step - delay;
            let expected = if (0.0..=1e-9).contains(&t) {
                2.0 * (2.0 * PI * 2e9 * t).sin()
            } else {
                0.0
            };
            (value - expected).abs()
        })
        .fold(0.0, f64::max);
    // The burst switches on and off abruptly, which the mesh does not
    // resolve exactly.
    assert!(error < 0.1, "off by {error}");
}

#[test]
fn varying_materials_fail_clearly_until_supported() {
    let mut project = project("100");
    let pumped = project
        .create_material(MaterialInput {
            name: "pumped".into(),
            color: None,
            kind: MaterialKind::Normal(NormalMaterial {
                epsilon_r: "2 + sin($t)".into(),
                mu_r: "1".into(),
                sigma: "0".into(),
                sigma_m: "0".into(),
                electric_dispersion: Vec::new(),
                magnetic_dispersion: Vec::new(),
            }),
        })
        .unwrap();
    project
        .update_object(
            crate::data::object::ObjectId(0),
            crate::data::object::ObjectPatch {
                material: Some(pumped),
                ..Default::default()
            },
        )
        .unwrap();
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    let error = run_with(&mut project, StopCriterion::Duration { time: "1".into() }).unwrap_err();
    let JobError::Solver(SolverError::Failed(message)) = error else {
        panic!("a solver failure expected: {error}");
    };
    assert_eq!(
        message,
        "varying materials are not supported yet ('pumped' epsilon_r)"
    );
}
