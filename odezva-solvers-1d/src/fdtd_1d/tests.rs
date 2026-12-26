//! Checks against analytic solutions. Units: mm, GHz, ns.

use super::Fdtd1d;
use crate::{
    data::{
        capability::Capabilities,
        domain::{Boundary, DomainPatch, Face, Faces},
        element::{Circuit, Diode, DiodeBias, ElementInput, Topology},
        excitation::{ExcitationId, ExcitationInput, ExcitationKind, ExcitationPatch},
        geometry::{Point, Region},
        material::{MaterialId, MaterialInput, MaterialKind, NormalMaterial},
        object::{ObjectInput, Shape},
        output::{
            Band, Component, Conversion, MonitorField, Orders, OutputInput, OutputKind, ProbeField,
            Sampling,
        },
        project::Project,
        setup::{SetupInput, SolverSetup},
        signal::{SignalInput, SignalKind},
        units::{Interval, Units},
    },
    jobs::{
        Job, JobSpec,
        network::{NetworkParameters, convert},
        packed::Encoding,
        results::{ArrayData, Complex, Grid, OutputData, Results},
        solver::{JobError, RunContext, Solver, SolverError, run_job},
    },
    waveform::Waveform,
};
use std::{
    borrow::Cow,
    f64::consts::{FRAC_PI_2, PI},
};

const C_0: f64 = super::medium::C_0;
const VACUUM: MaterialId = MaterialId(0);

/// A project from 0 to `length` mm, 1–10 GHz, filled with vacuum.
fn project(length: &str) -> Project {
    project_in(length, "1", "10")
}

/// A project from 0 to `length` mm, `start`–`end` GHz, filled with vacuum.
fn project_in(length: &str, start: &str, end: &str) -> Project {
    let mut project = Project::new(
        "fdtd".into(),
        crate::data::domain::Dimension::One,
        Units::default(),
        Interval::new(start.into(), end.into()),
    )
    .unwrap();
    // Tests set the padding they rely on.
    project
        .update_domain(crate::data::domain::DomainPatch {
            padding: Some(crate::data::domain::Faces::all(
                crate::data::domain::Dimension::One,
                "0".to_owned(),
            )),
            ..Default::default()
        })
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
            boundaries: Some(Faces {
                y_min: None,
                y_max: None,
                x_min: None,
                x_max: None,
                z_min,
                z_max,
            }),
            ..Default::default()
        })
        .unwrap();
}

/// The direction of a test plane wave.
#[derive(Debug, Clone, Copy)]
enum Direction {
    PlusZ,
    MinusZ,
}

/// The direction of a test wave's or port's E.
#[derive(Debug, Clone, Copy)]
enum Polarization {
    X,
    Y,
}

impl Polarization {
    /// The polarization angle of a port mode.
    fn mode_angle(self) -> &'static str {
        match self {
            Polarization::X => "0",
            Polarization::Y => "90",
        }
    }
}

/// A plane wave of `amplitude` along ±z with E along +x or +y. Backwards,
/// θ̂ is −x and φ̂ is +y, so +x takes ψ = 180°.
fn wave_kind(
    direction: Direction,
    polarization: Polarization,
    amplitude: &str,
) -> ExcitationKind<String> {
    let (forward, psi) = match (direction, polarization) {
        (Direction::PlusZ, Polarization::X) => (true, "0"),
        (Direction::PlusZ, Polarization::Y) => (true, "90"),
        (Direction::MinusZ, Polarization::X) => (false, "180"),
        (Direction::MinusZ, Polarization::Y) => (false, "90"),
    };
    ExcitationKind::plane_wave_z(forward, psi, amplitude)
}

fn plane_wave(project: &mut Project, direction: Direction, polarization: Polarization) {
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "wave".into(),
            signal: None,
            kind: wave_kind(direction, polarization, "1"),
        })
        .unwrap();
}

fn probe(project: &mut Project, field: ProbeField, component: Component, position: &str) {
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: format!("{field:?}{component:?} at {position}"),
            kind: OutputKind::FieldProbe {
                field,
                component,
                position: Point::z(position.into()),
                band: None,
                conversion: None,
            },
        })
        .unwrap();
}

fn monitor(project: &mut Project, field: MonitorField, frequency: &str) {
    monitor_in(project, field, frequency, None);
}

fn monitor_in(
    project: &mut Project,
    field: MonitorField,
    frequency: &str,
    region: Option<Region<String>>,
) {
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: format!("{field:?} at {frequency} in {region:?}"),
            kind: OutputKind::FieldMonitor {
                field,
                at: Sampling::Frequency {
                    frequency: frequency.into(),
                },
                region,
                precision: Default::default(),
            },
        })
        .unwrap();
}

/// When a test run stops, as written in the setup.
enum StopCriterion {
    EnergyDecay {
        level_db: String,
    },
    /// Energy decay, or earlier once the signals are predicted to within
    /// `error_db`.
    Extrapolated {
        level_db: String,
        error_db: String,
    },
    Duration {
        time: String,
    },
    /// Energy decay to −60 dB, with a tone sweep of `tones` runs.
    ToneSweep {
        tones: String,
    },
}

fn run_with(
    project: &mut Project,
    stop: StopCriterion,
) -> Result<Results<crate::jobs::results::Array>, JobError> {
    run_meshed(project, "30", stop)
}

fn run_meshed(
    project: &mut Project,
    cells_per_wavelength: &str,
    stop: StopCriterion,
) -> Result<Results<crate::jobs::results::Array>, JobError> {
    let setup = SolverSetup::new("fdtd_1d")
        .with("cells_per_wavelength", cells_per_wavelength)
        .with("min_cell_size", "0.01");
    let setup = match stop {
        StopCriterion::EnergyDecay { level_db } => setup
            .with_choice("stop", "energy_decay")
            .with("level_db", &level_db),
        StopCriterion::Extrapolated { level_db, error_db } => setup
            .with_choice("stop", "energy_decay")
            .with("level_db", &level_db)
            .with_choice("extrapolate", "on")
            .with("extrapolation_db", &error_db),
        StopCriterion::Duration { time } => setup
            .with_choice("stop", "duration")
            .with("duration", &time),
        StopCriterion::ToneSweep { tones } => setup
            .with_choice("stop", "energy_decay")
            .with("level_db", "-60")
            .with_choice("excitation", "tone_sweep")
            .with("tones", &tones),
    };
    run_setup(project, setup)
}

fn run_setup(
    project: &mut Project,
    setup: SolverSetup<String>,
) -> Result<Results<crate::jobs::results::Array>, JobError> {
    let setup = project
        .create_setup(SetupInput {
            name: format!("td {}", project.revision()),
            setup,
        })
        .unwrap();
    let spec = JobSpec::new(project, setup, None).unwrap();
    let _ = Job::queued(&spec).unwrap();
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

// A packed monitor's values are unpacked and leaked, for a test's
// lifetime, so the helpers can lend them like plain ones.
fn real(data: &ArrayData) -> &[f64] {
    match data.real_values().expect("real values expected") {
        Cow::Borrowed(values) => values,
        Cow::Owned(values) => values.leak(),
    }
}

fn complex(data: &ArrayData) -> &[Complex] {
    match data.complex_values().expect("complex values expected") {
        Cow::Borrowed(values) => values,
        Cow::Owned(values) => values.leak(),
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
    let Grid::Rectilinear { z: Some(z), .. } = &snapshot.grid else {
        panic!("a grid along z expected");
    };
    (
        real(&z.data).to_vec(),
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
fn a_y_polarized_wave_traveling_down_has_its_own_fields() {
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
                preview_color: None,
                kind: MaterialKind::Normal(NormalMaterial {
                    epsilon_r: epsilon_r.to_string(),
                    mu_r: mu_r.to_string(),
                    sigma: sigma.to_string(),
                    sigma_m: sigma_m.to_string(),
                    electric_dispersion: Vec::new(),
                    magnetic_dispersion: Vec::new(),
                    loss_tangent: None,
                    magnetic_loss_tangent: None,
                    dispersion_table: None,
                    magnetic_dispersion_table: None,
                    anisotropy: None,
                    nonlinear: None,
                    ferrite: None,
                }),
            })
            .unwrap();
        // The slab wins over the vacuum objects around it, the later one
        // included, which goes behind it in the list.
        project
            .create_object(ObjectInput::new("slab", slab, Shape::interval("40", "50")))
            .unwrap();
        project
            .create_object(ObjectInput {
                index: Some(0),
                ..ObjectInput::new("over", VACUUM, Shape::interval("30", "60"))
            })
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
            setup: SolverSetup {
                excitations: None,
                ..SolverSetup::new("fdtd_1d")
                    .with("cells_per_wavelength", "20")
                    .with("min_cell_size", "0.01")
                    .with_choice("stop", "duration")
                    .with("duration", "1")
            },
        })
        .unwrap();
    let Err(crate::jobs::SubmitError::NotRunnable { issues }) = JobSpec::new(&project, setup, None)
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

/// A scalar snapshot's `(z, values)`.
fn scalar(results: &Results<crate::jobs::results::Array>, index: usize) -> (Vec<f64>, Vec<f64>) {
    let OutputData::ScalarSnapshot(snapshot) = &results.outputs[index].data else {
        panic!("scalar snapshot expected");
    };
    let Grid::Rectilinear { z: Some(z), .. } = &snapshot.grid else {
        panic!("a grid along z expected");
    };
    (real(&z.data).to_vec(), real(&snapshot.values.data).to_vec())
}

#[test]
fn a_wave_in_vacuum_holds_equal_electric_and_magnetic_energy() {
    let mut project = project("100");
    plane_wave(&mut project, Direction::PlusZ, Polarization::Y);
    monitor(&mut project, MonitorField::ElectricEnergyDensity, "5");
    monitor(&mut project, MonitorField::MagneticEnergyDensity, "5");
    let results = run(&mut project);
    // ¼ ε₀ |E|² and ¼ μ₀ |H|² for a 1 V/m wave.
    let quarter = super::medium::EPS_0 / 4.0;
    for index in 0..2 {
        for value in scalar(&results, index).1 {
            assert!((value / quarter - 1.0).abs() < 0.01, "{value}");
        }
    }
}

#[test]
fn the_loss_density_adds_up_to_what_a_slab_absorbs() {
    use crate::data::material::DispersionTerm;
    let mut project = project("100");
    let slab = material(
        &mut project,
        "slab",
        NormalMaterial {
            sigma: "0.05".into(),
            sigma_m: "1000".into(),
            electric_dispersion: vec![DispersionTerm::Debye {
                delta: "3".into(),
                relaxation_time: "0.02".into(),
            }],
            magnetic_dispersion: vec![DispersionTerm::Lorentz {
                delta: "0.5".into(),
                resonance_frequency: "8".into(),
                damping: "2".into(),
            }],
            ..normal("2")
        },
    );
    layers(
        &mut project,
        &[("slab", slab, "40", "60"), ("after", VACUUM, "60", "100")],
    );
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    energy_balance(&mut project);
    // The balance's frequency 444 of 1001 over 1–10 GHz.
    let k = 444;
    let frequency = 1.0 + 9.0 * k as f64 / 1000.0;
    monitor_in(
        &mut project,
        MonitorField::PowerLossDensity,
        &frequency.to_string(),
        Some(Region::z("40", "60")),
    );
    let results = run_meshed(
        &mut project,
        "60",
        StopCriterion::EnergyDecay {
            level_db: "-80".into(),
        },
    )
    .unwrap();
    let balance = fractions(&results);
    assert!((balance.frequencies[k] / 1e9 - frequency).abs() < 1e-9);
    let absorbed = balance.materials[0].1[k];
    assert!(absorbed > 0.05, "absorbs {absorbed}");
    let (z, density) = scalar(&results, 1);
    assert!((z[0] - 0.04).abs() < 1e-9 && (z[z.len() - 1] - 0.06).abs() < 1e-9);
    let total: f64 = z
        .windows(2)
        .zip(density.windows(2))
        .map(|(z, p)| (z[1] - z[0]) * (p[0] + p[1]) / 2.0)
        .sum();
    // Per incident ½ |E|² / η₀.
    let incident = 0.5 / (super::medium::MU_0 * C_0);
    let fraction = total / incident;
    assert!(
        (fraction / absorbed - 1.0).abs() < 0.02,
        "{fraction} against {absorbed}"
    );
}

#[test]
fn densities_over_time_are_half_e_d_and_the_conduction_loss() {
    let mut project = project("100");
    let glass = material(
        &mut project,
        "glass",
        NormalMaterial {
            sigma: "0.1".into(),
            ..normal("4")
        },
    );
    layers(
        &mut project,
        &[("glass", glass, "40", "60"), ("after", VACUUM, "60", "100")],
    );
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    for field in [
        MonitorField::E,
        MonitorField::ElectricEnergyDensity,
        MonitorField::PowerLossDensity,
    ] {
        project
            .create_output(OutputInput {
                placing: Default::default(),
                name: format!("{field:?}"),
                kind: OutputKind::FieldMonitor {
                    field,
                    at: Sampling::Times {
                        start: "0".into(),
                        end: Some("1".into()),
                        every: None,
                    },
                    region: Some(Region::z("45", "55")),
                    precision: Encoding::Double,
                },
            })
            .unwrap();
    }
    let results = run_with(&mut project, StopCriterion::Duration { time: "1".into() }).unwrap();
    let OutputData::FieldSeries(field) = &results.outputs[0].data else {
        panic!("a field series expected");
    };
    let scalar = |index: usize| {
        let OutputData::ScalarSeries(series) = &results.outputs[index].data else {
            panic!("a scalar series expected");
        };
        real(&series.values.data).to_vec()
    };
    let (e, w, p) = (real(&field.x.data), scalar(1), scalar(2));
    // The loss, at H's times half a step earlier, may fit one more
    // snapshot of its 20 points before the end.
    assert_eq!(e.len(), w.len());
    assert!(
        p.len() == w.len() || p.len() == w.len() + 20,
        "{} against {}",
        p.len(),
        w.len()
    );
    let eps = 4.0 * super::medium::EPS_0;
    assert!(w.iter().any(|&w| w > 0.0));
    for (e, w) in e.iter().zip(w) {
        assert!(
            (w - 0.5 * eps * e * e).abs() <= 1e-9 * eps,
            "{w} against {e}"
        );
    }
    // The loss is taken half a step earlier, at H's time, with E averaged
    // over the steps around it: over the pulse it sums to σE².
    let (lost, expected) = (
        p.iter().sum::<f64>(),
        e.iter().map(|e| 0.1 * e * e).sum::<f64>(),
    );
    assert!(
        (lost - expected).abs() <= 0.01 * expected,
        "{lost} against {expected}"
    );
}

#[test]
fn a_port_launches_one_watt_per_square_meter() {
    let mut project = project("100");
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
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
            placing: Default::default(),
            name: "wave".into(),
            signal: Some(burst),
            kind: wave_kind(Direction::PlusZ, Polarization::X, "2"),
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

fn material(project: &mut Project, name: &str, kind: NormalMaterial<String>) -> MaterialId {
    project
        .create_material(MaterialInput {
            name: name.into(),
            preview_color: None,
            kind: MaterialKind::Normal(kind),
        })
        .unwrap()
}

fn normal(epsilon_r: &str) -> NormalMaterial<String> {
    NormalMaterial {
        epsilon_r: epsilon_r.into(),
        mu_r: "1".into(),
        sigma: "0".into(),
        sigma_m: "0".into(),
        electric_dispersion: Vec::new(),
        magnetic_dispersion: Vec::new(),
        loss_tangent: None,
        magnetic_loss_tangent: None,
        dispersion_table: None,
        magnetic_dispersion_table: None,
        anisotropy: None,
        nonlinear: None,
        ferrite: None,
    }
}

/// Lays `(name, material, start, end)` objects (mm) over the project's
/// "space" object, which shrinks to the first one's start.
fn layers(project: &mut Project, layers: &[(&str, MaterialId, &str, &str)]) {
    project
        .update_object(
            crate::data::node::NodeId(0),
            crate::data::object::ObjectPatch {
                shape: Some(Shape::interval("0", layers[0].2)),
                ..Default::default()
            },
        )
        .unwrap();
    for &(name, material, start, end) in layers {
        project
            .create_object(ObjectInput::new(
                name,
                material,
                Shape::interval(start, end),
            ))
            .unwrap();
    }
}

/// The worst error of the E monitors at 3, 5 and 8 GHz outside 40–50 mm
/// against `expected(frequency, z)`, where that gives a value. The mesh is
/// finer than elsewhere: the slabs reach higher indices, and dispersion
/// adds phase error of its own.
fn slab_errors(
    project: &mut Project,
    expected: impl FnMut(f64, f64) -> Option<Complex>,
) -> [f64; 3] {
    slab_errors_along(project, Polarization::X, expected)
}

/// [`slab_errors`] for a wave along `polarization`.
fn slab_errors_along(
    project: &mut Project,
    polarization: Polarization,
    mut expected: impl FnMut(f64, f64) -> Option<Complex>,
) -> [f64; 3] {
    plane_wave(project, Direction::PlusZ, polarization);
    for frequency in ["3", "5", "8"] {
        monitor(project, MonitorField::E, frequency);
    }
    let stop = StopCriterion::EnergyDecay {
        level_db: "-60".into(),
    };
    let results = run_meshed(project, "45", stop).unwrap();
    [3e9, 5e9, 8e9]
        .into_iter()
        .enumerate()
        .map(|(index, frequency)| {
            let (positions, [ex, ey, _]) = snapshot(&results, index);
            let along = match polarization {
                Polarization::X => ex,
                Polarization::Y => ey,
            };
            positions
                .iter()
                .zip(&along)
                .filter(|(z, _)| !(40e-3..=50e-3).contains(*z))
                .filter_map(|(z, value)| Some((*value - expected(frequency, *z)?).abs()))
                .fold(0.0, f64::max)
        })
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
}

#[test]
fn dispersive_slabs_follow_their_permittivity_and_permeability() {
    use crate::data::material::DispersionTerm;
    let debye = DispersionTerm::Debye {
        delta: "3".into(),
        relaxation_time: "0.02".into(),
    };
    let lorentz = DispersionTerm::Lorentz {
        delta: "3".into(),
        resonance_frequency: "20".into(),
        damping: "2".into(),
    };
    let drude = DispersionTerm::Drude {
        plasma_frequency: "5".into(),
        collision_frequency: "2".into(),
    };
    // The analytic susceptibility of each, at ω (rad/s).
    let chi = |term: &DispersionTerm<String>, w: f64| -> Complex {
        let tau = 0.02e-9;
        let (w0, gamma) = (2.0 * PI * 20e9, 2.0 * PI * 2e9);
        let (wp, collision) = (2.0 * PI * 5e9, 2.0 * PI * 2e9);
        match term {
            DispersionTerm::Debye { .. } => Complex::new(3.0, 0.0) / Complex::new(1.0, w * tau),
            DispersionTerm::Lorentz { .. } => {
                Complex::new(3.0 * w0 * w0, 0.0) / Complex::new(w0 * w0 - w * w, w * gamma)
            }
            DispersionTerm::Drude { .. } => {
                Complex::ZERO - Complex::new(wp * wp, 0.0) / Complex::new(w * w, -w * collision)
            }
        }
    };
    for (name, electric, magnetic) in [
        ("debye", Some(&debye), None),
        ("lorentz", Some(&lorentz), None),
        ("drude", Some(&drude), None),
        ("magnetic lorentz", None, Some(&lorentz)),
    ] {
        let mut project = project("100");
        let slab = material(
            &mut project,
            name,
            NormalMaterial {
                epsilon_r: "2".into(),
                electric_dispersion: electric.cloned().into_iter().collect(),
                magnetic_dispersion: magnetic.cloned().into_iter().collect(),
                ..normal("2")
            },
        );
        layers(
            &mut project,
            &[("slab", slab, "40", "50"), ("behind", VACUUM, "50", "100")],
        );
        let errors = slab_errors(&mut project, |frequency, z| {
            let w = 2.0 * PI * frequency;
            let mut eps = Complex::new(2.0, 0.0);
            let mut mu = Complex::new(1.0, 0.0);
            if let Some(term) = electric {
                eps += chi(term, w);
            }
            if let Some(term) = magnetic {
                mu += chi(term, w);
            }
            Some(slab_field(frequency, eps, mu, 40e-3, 50e-3, z))
        });
        assert!(
            errors.iter().all(|error| *error < 0.01),
            "{name}: off by {errors:?} at 3, 5 and 8 GHz"
        );
    }
}

#[test]
fn a_loss_tangent_slab_follows_the_wideband_permittivity() {
    use crate::data::material::{LossTangent, loss_tangent};
    let mut project = project("100");
    let slab = material(
        &mut project,
        "laminate",
        NormalMaterial {
            loss_tangent: Some(LossTangent {
                tan_delta: "0.05".into(),
                frequency: "5".into(),
            }),
            ..normal("4.4")
        },
    );
    layers(
        &mut project,
        &[("slab", slab, "40", "50"), ("behind", VACUUM, "50", "100")],
    );
    let errors = slab_errors(&mut project, |frequency, z| {
        let eps = loss_tangent::exact(4.4, 0.05, 5e9, frequency).unwrap();
        Some(slab_field(
            frequency,
            eps,
            Complex::new(1.0, 0.0),
            40e-3,
            50e-3,
            z,
        ))
    });
    assert!(
        errors.iter().all(|error| *error < 0.01),
        "off by {errors:?} at 3, 5 and 8 GHz"
    );
}

#[test]
fn a_magnetic_loss_tangent_slab_follows_the_wideband_permeability() {
    use crate::data::material::{LossTangent, loss_tangent};
    let mut project = project("100");
    let slab = material(
        &mut project,
        "ferrite",
        NormalMaterial {
            mu_r: "3".into(),
            magnetic_loss_tangent: Some(LossTangent {
                tan_delta: "0.05".into(),
                frequency: "5".into(),
            }),
            ..normal("2")
        },
    );
    layers(
        &mut project,
        &[("slab", slab, "40", "50"), ("behind", VACUUM, "50", "100")],
    );
    let errors = slab_errors(&mut project, |frequency, z| {
        let mu = loss_tangent::exact(3.0, 0.05, 5e9, frequency).unwrap();
        Some(slab_field(
            frequency,
            Complex::new(2.0, 0.0),
            mu,
            40e-3,
            50e-3,
            z,
        ))
    });
    assert!(
        errors.iter().all(|error| *error < 0.01),
        "off by {errors:?} at 3, 5 and 8 GHz"
    );
}

/// A Debye relaxation and a lossy resonance over ε∞ = 2, at `frequency`
/// (Hz), and as a dispersion table from 0.5 to 15 GHz.
fn measured(frequency: f64) -> Complex {
    let w = 2.0 * PI * frequency;
    let (w0, gamma) = (2.0 * PI * 6e9, 2.0 * PI * 1e9);
    Complex::new(2.0, 0.0)
        + Complex::new(3.0, 0.0) / Complex::new(1.0, w * 0.02e-9)
        + Complex::new(w0 * w0, 0.0) / Complex::new(w0 * w0 - w * w, w * gamma)
}

fn measured_table() -> crate::data::material::DispersionTable {
    use crate::data::material::{DispersionTable, TablePoint};
    DispersionTable {
        points: (0..60)
            .map(|k| {
                let frequency = 0.5e9 * 30f64.powf(k as f64 / 59.0);
                let value = measured(frequency);
                TablePoint {
                    frequency,
                    real: value.re,
                    loss: -value.im,
                    weight: 1.0,
                }
            })
            .collect(),
        max_order: 6,
        error_limit: 1e-3,
    }
}

#[test]
fn dispersion_table_slabs_follow_their_data() {
    for magnetic in [false, true] {
        let mut project = project("100");
        let slab = material(
            &mut project,
            "measured",
            NormalMaterial {
                dispersion_table: (!magnetic).then(measured_table),
                magnetic_dispersion_table: magnetic.then(measured_table),
                ..normal("2")
            },
        );
        layers(
            &mut project,
            &[("slab", slab, "40", "50"), ("behind", VACUUM, "50", "100")],
        );
        let model = project.update_model();
        let material = model.materials.iter().find(|material| material.id == slab);
        let fit = material.and_then(|material| {
            if magnetic {
                material.magnetic_dispersion_table_fit.as_ref()
            } else {
                material.dispersion_table_fit.as_ref()
            }
        });
        assert_eq!(fit.unwrap().order, 3, "{fit:?}");
        let errors = slab_errors(&mut project, |frequency, z| {
            let (eps, mu) = if magnetic {
                (Complex::new(2.0, 0.0), measured(frequency))
            } else {
                (measured(frequency), Complex::new(1.0, 0.0))
            };
            Some(slab_field(frequency, eps, mu, 40e-3, 50e-3, z))
        });
        assert!(
            errors.iter().all(|error| *error < 0.01),
            "magnetic {magnetic}: off by {errors:?} at 3, 5 and 8 GHz"
        );
    }
}

#[test]
fn loss_tangents_need_their_own_capability() {
    use crate::data::material::LossTangent;
    let mut project = project("100");
    let slab = material(
        &mut project,
        "laminate",
        NormalMaterial {
            loss_tangent: Some(LossTangent {
                tan_delta: "0.02".into(),
                frequency: "5".into(),
            }),
            ..normal("4.4")
        },
    );
    layers(
        &mut project,
        &[("slab", slab, "40", "50"), ("behind", VACUUM, "50", "100")],
    );
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    let setup = project
        .create_setup(SetupInput {
            name: "td".into(),
            setup: SolverSetup::new("fdtd_1d"),
        })
        .unwrap();
    let model = project.update_model();
    let unsupported = |dispersion, loss_tangent| {
        let capabilities = Capabilities {
            dispersion,
            loss_tangent,
            ..Fdtd1d.info().capabilities
        };
        model
            .unsupported(setup, "solver", &capabilities)
            .unwrap()
            .into_iter()
            .map(|issue| (issue.field, issue.message))
            .collect::<Vec<_>>()
    };
    assert!(unsupported(true, true).is_empty());
    // A loss tangent is not general dispersion, and the other way round.
    assert!(unsupported(false, true).is_empty());
    assert_eq!(
        unsupported(true, false),
        [(
            Some("loss_tangent".to_owned()),
            "solver does not support loss tangents ('laminate')".to_owned()
        )]
    );
}

#[test]
fn the_general_update_agrees_with_the_classic_one_on_lossy_magnetic_slabs() {
    // `0 * $z` makes every property varying, so the slab runs through the
    // general update, conductivities included.
    let mut project = project("100");
    let slab = material(
        &mut project,
        "slab",
        NormalMaterial {
            epsilon_r: "2 + 0 * $z".into(),
            mu_r: "2 + 0 * $z".into(),
            sigma: "0.1 + 0 * $z".into(),
            sigma_m: "20000 + 0 * $z".into(),
            ..normal("1")
        },
    );
    layers(
        &mut project,
        &[("slab", slab, "40", "50"), ("behind", VACUUM, "50", "100")],
    );
    let errors = slab_errors(&mut project, |frequency, z| {
        let w = 2.0 * PI * frequency;
        let eps = Complex::new(2.0, -0.1 / (w * super::medium::EPS_0));
        let mu = Complex::new(2.0, -20_000.0 / (w * super::medium::MU_0));
        Some(slab_field(frequency, eps, mu, 40e-3, 50e-3, z))
    });
    assert!(
        errors.iter().all(|error| *error < 0.01),
        "off by {errors:?} at 3, 5 and 8 GHz"
    );
}

/// The field at `z` behind lossless non-magnetic `layers` of
/// `(ε_r, thickness)` (m) from `z1`, for a unit plane wave from z = 0; by
/// transfer matrices.
fn layered_transmission(frequency: f64, z1: f64, layers: &[(f64, f64)], z: f64) -> Complex {
    let k = 2.0 * PI * frequency / C_0;
    let eta_0 = super::medium::MU_0 * C_0;
    let j = Complex::new(0.0, 1.0);
    // E and H at the back for a unit transmitted wave, walked to the front.
    let (mut e, mut h) = (Complex::new(1.0, 0.0), Complex::new(1.0 / eta_0, 0.0));
    for &(eps, thickness) in layers.iter().rev() {
        let n = eps.sqrt();
        let eta = eta_0 / n;
        let (cos, sin) = ((k * n * thickness).cos(), (k * n * thickness).sin());
        (e, h) = (e * cos + j * h * (eta * sin), h * cos + j * e * (sin / eta));
    }
    let incident = (e + h * eta_0) * 0.5;
    let z2 = z1 + layers.iter().map(|(_, thickness)| thickness).sum::<f64>();
    Complex::cis(-k * z1) / incident * Complex::cis(-k * (z - z2))
}

#[test]
fn a_graded_slab_matches_the_transfer_matrix_solution() {
    let mut project = project("100");
    // ε_r rises from 1 to 4 across 40–50 mm.
    let ramp = material(&mut project, "ramp", normal("1 + 3 * ($z - 40) / 10"));
    layers(
        &mut project,
        &[("ramp", ramp, "40", "50"), ("behind", VACUUM, "50", "100")],
    );
    const SLICES: usize = 2000;
    let slices: Vec<(f64, f64)> = (0..SLICES)
        .map(|n| {
            (
                1.0 + 3.0 * (n as f64 + 0.5) / SLICES as f64,
                10e-3 / SLICES as f64,
            )
        })
        .collect();
    // Only the transmitted side: the function gives no reflection.
    let errors = slab_errors(&mut project, |frequency, z| {
        (z > 50e-3).then(|| layered_transmission(frequency, 40e-3, &slices, z))
    });
    assert!(
        errors.iter().all(|error| *error < 0.01),
        "off by {errors:?} at 3, 5 and 8 GHz"
    );
}

#[test]
fn a_sudden_permittivity_switch_splits_a_pulse_as_d_and_b_continuity_say() {
    // ε_r jumps from 1 to 4 at 2 ns, everywhere in 100–1900 mm, while the
    // pulse is inside. D and B are kept, so the pulse splits into
    // E_f = (ε₁/ε₂ + n₁/n₂)/2 = 0.375 and E_b = (ε₁/ε₂ − n₁/n₂)/2 = −0.125
    // of the incident E.
    let mut project = project("2000");
    let switched = material(
        &mut project,
        "switched",
        normal("2.5 + 1.5 * tanh(($t - 2) / 0.005)"),
    );
    layers(
        &mut project,
        &[
            ("switched", switched, "100", "1900"),
            ("exit", VACUUM, "1900", "2000"),
        ],
    );
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    probe(&mut project, ProbeField::E, Component::X, "200");
    probe(&mut project, ProbeField::E, Component::X, "800");
    let results = run_with(&mut project, StopCriterion::Duration { time: "4.8".into() }).unwrap();

    let peak = |index: usize, from: f64, to: f64| {
        let (start, step, values) = signal(&results, index);
        values
            .iter()
            .enumerate()
            .filter(|(n, _)| (from..to).contains(&(start + *n as f64 * step)))
            .map(|(_, value)| value.abs())
            .fold(0.0, f64::max)
    };
    let incident = peak(0, 0.0, 2e-9);
    assert!((incident - 1.0).abs() < 0.01, "incident peak {incident}");
    let backward = peak(0, 2.5e-9, 4.8e-9) / incident;
    let forward = peak(1, 2.5e-9, 4.8e-9) / incident;
    assert!((forward - 0.375).abs() < 0.01, "forward {forward}");
    assert!((backward - 0.125).abs() < 0.01, "backward {backward}");
}

#[test]
fn open_faces_need_a_constant_material() {
    let mut project = project("100");
    let water = material(
        &mut project,
        "water",
        NormalMaterial {
            electric_dispersion: vec![crate::data::material::DispersionTerm::Debye {
                delta: "74".into(),
                relaxation_time: "0.008".into(),
            }],
            ..normal("5")
        },
    );
    project
        .update_object(
            crate::data::node::NodeId(0),
            crate::data::object::ObjectPatch {
                material: Some(water),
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
        "material 'water' touches the open face z_min, which needs a constant, linear, \
         non-dispersive material; add padding of another background or an object"
    );
}

#[test]
fn probe_spectra_are_the_plane_wave_phasors() {
    let mut project = project("100");
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    probe(&mut project, ProbeField::E, Component::X, "80");
    probe(&mut project, ProbeField::H, Component::Y, "80");
    let results = run(&mut project);
    let eta_0 = super::medium::MU_0 * C_0;
    for (index, scale) in [(0, 1.0), (1, 1.0 / eta_0)] {
        let OutputData::TimeSignal(signal) = &results.outputs[index].data else {
            panic!("time signal expected");
        };
        let spectrum = signal.spectrum.as_ref().expect("a spectrum");
        let frequencies = real(&spectrum.frequencies.data);
        let values = complex(&spectrum.values.data);
        assert_eq!(frequencies.len(), 1001);
        assert_eq!((frequencies[0], frequencies[1000]), (1e9, 10e9));
        let worst = frequencies
            .iter()
            .zip(values)
            .map(|(f, value)| {
                let k = 2.0 * PI * f / C_0;
                (*value * (1.0 / scale) - Complex::cis(-k * 80e-3)).abs()
            })
            .fold(0.0, f64::max);
        assert!(worst < 0.01, "probe {index} is off by {worst}");
    }
}

/// An x-polarized port referred to `reference_impedance` (Ω), or to its own
/// line.
fn port(project: &mut Project, name: &str, face: Face, reference_impedance: Option<f64>) {
    polarized_port(project, name, face, Polarization::X, reference_impedance);
}

fn polarized_port(
    project: &mut Project,
    name: &str,
    face: Face,
    polarization: Polarization,
    reference_impedance: Option<f64>,
) {
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: name.into(),
            signal: None,
            kind: {
                let mut kind = ExcitationKind::port_with_angles(face, &[polarization.mode_angle()]);
                if let ExcitationKind::WaveguidePort {
                    reference_impedance: reference,
                    ..
                } = &mut kind
                {
                    *reference = reference_impedance.map(|value| value.to_string());
                }
                kind
            },
        })
        .unwrap();
}

fn s_parameters(project: &mut Project) {
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: "S".into(),
            kind: OutputKind::SParameters {
                ports: None,
                conversion: None,
            },
        })
        .unwrap();
}

/// `(frequencies, S[f][i][j])` of the run's S-matrix.
fn s_matrix(results: &Results<crate::jobs::results::Array>) -> (Vec<f64>, Vec<[[Complex; 2]; 2]>) {
    let OutputData::SMatrix(matrix) = &results
        .outputs
        .iter()
        .find(|output| matches!(output.data, OutputData::SMatrix(_)))
        .expect("an S-matrix")
        .data
    else {
        unreachable!()
    };
    assert_eq!(matrix.values.shape[1..], [2, 2]);
    let values = complex(&matrix.values.data);
    let frequencies = real(&matrix.frequencies.data).to_vec();
    let matrices = values
        .chunks(4)
        .map(|s| [[s[0], s[1]], [s[2], s[3]]])
        .collect();
    (frequencies, matrices)
}

#[test]
fn an_empty_line_is_a_line_between_its_reference_impedances() {
    let eta_0 = super::medium::MU_0 * C_0;
    // No reference impedance means the line's own, η₀.
    for given in [None, Some(eta_0), Some(50.0)] {
        let reference = given.unwrap_or(eta_0);
        let mut project = project("100");
        port(&mut project, "p1", Face::ZMin, given);
        port(&mut project, "p2", Face::ZMax, given);
        s_parameters(&mut project);
        let results = run(&mut project);
        let (frequencies, matrices) = s_matrix(&results);
        // A line of impedance η₀ and length L between references R:
        // S11 = Γ(1 − P²)/(1 − Γ²P²), S21 = P(1 − Γ²)/(1 − Γ²P²), with
        // Γ = (η₀ − R)/(η₀ + R) and P = e^{-jkL}. For R = η₀, a delay.
        let gamma = (eta_0 - reference) / (eta_0 + reference);
        let one = Complex::new(1.0, 0.0);
        let worst = frequencies
            .iter()
            .zip(&matrices)
            .map(|(f, s)| {
                let p = Complex::cis(-2.0 * PI * f * 0.1 / C_0);
                let denominator = one - p * p * (gamma * gamma);
                let s11 = (one - p * p) * gamma / denominator;
                let s21 = p * (1.0 - gamma * gamma) / denominator;
                [
                    (s[0][0] - s11).abs(),
                    (s[1][1] - s11).abs(),
                    (s[1][0] - s21).abs(),
                    (s[0][1] - s21).abs(),
                ]
                .into_iter()
                .fold(0.0, f64::max)
            })
            .fold(0.0, f64::max);
        assert!(worst < 0.01, "{given:?} Ω: off by {worst}");
        let OutputData::SMatrix(matrix) = &results.outputs[results.outputs.len() - 1].data else {
            panic!("an S-matrix last");
        };
        assert_eq!(matrix.reference_impedances, [reference; 2]);
    }
}

#[test]
fn s_parameters_do_not_depend_on_the_pulse() {
    let pulses = [
        None,
        Some(SignalKind::GaussianPulse {
            max_frequency: "12".into(),
        }),
        Some(SignalKind::Ricker { peak: "4.5".into() }),
        Some(SignalKind::ToneBurst {
            frequency: "5.5".into(),
            cycles: "1.5".into(),
        }),
    ];
    let mut reference: Option<Vec<[[Complex; 2]; 2]>> = None;
    for kind in pulses {
        let mut project = project("100");
        let slab = material(&mut project, "slab", normal("4"));
        layers(
            &mut project,
            &[("slab", slab, "40", "50"), ("behind", VACUUM, "50", "100")],
        );
        port(&mut project, "p1", Face::ZMin, None);
        port(&mut project, "p2", Face::ZMax, None);
        if let Some(kind) = kind.clone() {
            let signal = project
                .create_signal(SignalInput {
                    name: "pulse".into(),
                    kind,
                })
                .unwrap();
            for id in project
                .excitations()
                .into_iter()
                .map(|excitation| excitation.id)
            {
                project
                    .update_excitation(
                        id,
                        ExcitationPatch {
                            signal: Some(signal),
                            ..Default::default()
                        },
                    )
                    .unwrap();
            }
        }
        s_parameters(&mut project);
        let (_, matrices) = s_matrix(&run(&mut project));
        let Some(expected) = &reference else {
            reference = Some(matrices);
            continue;
        };
        let worst = matrices
            .iter()
            .zip(expected)
            .flat_map(|(s, e)| (0..4).map(move |k| (s[k / 2][k % 2] - e[k / 2][k % 2]).abs()))
            .fold(0.0, f64::max);
        assert!(worst < 0.02, "{kind:?}: off by {worst}");
    }
}

#[test]
fn a_slab_between_two_ports_has_the_analytic_s_parameters() {
    let mut project = project("100");
    let slab = material(&mut project, "slab", normal("4"));
    layers(
        &mut project,
        &[("slab", slab, "40", "50"), ("behind", VACUUM, "50", "100")],
    );
    port(&mut project, "p1", Face::ZMin, None);
    port(&mut project, "p2", Face::ZMax, None);
    s_parameters(&mut project);
    let stop = StopCriterion::EnergyDecay {
        level_db: "-60".into(),
    };
    let results = run_meshed(&mut project, "45", stop).unwrap();
    let (frequencies, matrices) = s_matrix(&results);
    let (eps, mu) = (Complex::new(4.0, 0.0), Complex::new(1.0, 0.0));
    let one = Complex::new(1.0, 0.0);
    let worst = frequencies
        .iter()
        .zip(&matrices)
        .filter(|(f, _)| **f <= 8e9)
        .map(|(&f, s)| {
            // Port 1 sees the slab at 40–50 mm, port 2 at 50–60 mm from its
            // side; both reference planes are the faces.
            let s11 = slab_field(f, eps, mu, 40e-3, 50e-3, 0.0) - one;
            let s22 = slab_field(f, eps, mu, 50e-3, 60e-3, 0.0) - one;
            let s21 = slab_field(f, eps, mu, 40e-3, 50e-3, 100e-3 + 1e-12);
            [
                (s[0][0] - s11).abs(),
                (s[1][1] - s22).abs(),
                (s[1][0] - s21).abs(),
                (s[0][1] - s21).abs(),
            ]
            .into_iter()
            .fold(0.0, f64::max)
        })
        .fold(0.0, f64::max);
    assert!(worst < 0.01, "off by {worst}");
}

#[test]
fn dual_polarized_ports_couple_only_within_a_polarization() {
    let mut project = project("100");
    let slab = material(&mut project, "slab", normal("4"));
    layers(
        &mut project,
        &[("slab", slab, "40", "50"), ("behind", VACUUM, "50", "100")],
    );
    // Ids 0–3 in this order.
    polarized_port(&mut project, "p1 x", Face::ZMin, Polarization::X, None);
    polarized_port(&mut project, "p1 y", Face::ZMin, Polarization::Y, None);
    polarized_port(&mut project, "p2 x", Face::ZMax, Polarization::X, None);
    polarized_port(&mut project, "p2 y", Face::ZMax, Polarization::Y, None);
    s_parameters(&mut project);
    let results = run(&mut project);
    let OutputData::SMatrix(matrix) = &results
        .outputs
        .iter()
        .find(|output| matches!(output.data, OutputData::SMatrix(_)))
        .expect("an S-matrix")
        .data
    else {
        unreachable!()
    };
    assert_eq!(matrix.values.shape[1..], [4, 4]);
    let values = complex(&matrix.values.data);
    let s = |f: usize, i: usize, j: usize| values[f * 16 + i * 4 + j];
    for f in 0..values.len() / 16 {
        for i in 0..4 {
            for j in 0..4 {
                if i % 2 != j % 2 {
                    assert_eq!(s(f, i, j).abs(), 0.0, "S{}{} at point {f}", i + 1, j + 1);
                } else {
                    // The y pair sees the same slab as the x pair.
                    let (x, y) = (s(f, i & !1, j & !1), s(f, i | 1, j | 1));
                    assert!((x - y).abs() < 1e-12, "S{}{} at point {f}", i + 1, j + 1);
                }
            }
        }
        assert!(s(f, 2, 0).abs() > 0.5, "the slab lets most through");
    }
}

#[test]
fn a_dual_mode_port_matches_two_single_mode_ports() {
    let build = |dual: bool| {
        let mut project = project("100");
        let slab = material(&mut project, "slab", normal("4"));
        layers(
            &mut project,
            &[("slab", slab, "40", "50"), ("behind", VACUUM, "50", "100")],
        );
        for (name, face) in [("p1", Face::ZMin), ("p2", Face::ZMax)] {
            if dual {
                project
                    .create_excitation(ExcitationInput {
                        placing: Default::default(),
                        name: name.into(),
                        signal: None,
                        kind: ExcitationKind::port_with_angles(face, &["0", "90"]),
                    })
                    .unwrap();
            } else {
                polarized_port(
                    &mut project,
                    &format!("{name} x"),
                    face,
                    Polarization::X,
                    None,
                );
                polarized_port(
                    &mut project,
                    &format!("{name} y"),
                    face,
                    Polarization::Y,
                    None,
                );
            }
        }
        s_parameters(&mut project);
        let results = run(&mut project);
        let matrix = results
            .outputs
            .into_iter()
            .find_map(|output| match output.data {
                OutputData::SMatrix(matrix) => Some(matrix),
                _ => None,
            })
            .expect("an S-matrix");
        (complex(&matrix.values.data).to_vec(), matrix.terminals)
    };
    let (dual, terminals) = build(true);
    let (single, _) = build(false);
    let summary: Vec<_> = terminals
        .iter()
        .map(|terminal| (terminal.excitation.0, terminal.mode))
        .collect();
    assert_eq!(summary, [(0, 0), (0, 1), (1, 0), (1, 1)]);
    assert_eq!(dual.len(), single.len());
    let worst = dual
        .iter()
        .zip(&single)
        .map(|(a, b)| (*a - *b).abs())
        .fold(0.0, f64::max);
    assert!(worst < 1e-12, "the matrices differ by {worst}");
}

#[test]
fn a_tilted_plane_wave_splits_between_x_and_y() {
    let mut project = project("100");
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "tilted".into(),
            signal: None,
            kind: ExcitationKind::plane_wave_z(true, "30", "1"),
        })
        .unwrap();
    probe(&mut project, ProbeField::E, Component::X, "50");
    probe(&mut project, ProbeField::E, Component::Y, "50");
    probe(&mut project, ProbeField::H, Component::X, "50");
    let results = run(&mut project);
    let peak = |index: usize| {
        let OutputData::TimeSignal(signal) = &results.outputs[index].data else {
            panic!("a time signal expected");
        };
        real(&signal.values.data)
            .iter()
            .copied()
            .fold(0.0, |peak: f64, value| {
                if value.abs() > peak.abs() {
                    value
                } else {
                    peak
                }
            })
    };
    let (ex, ey, hx) = (peak(0), peak(1), peak(2));
    let angle = 30f64.to_radians();
    assert!((ex - angle.cos()).abs() < 0.01, "Ex peaks at {ex}");
    assert!((ey - angle.sin()).abs() < 0.01, "Ey peaks at {ey}");
    // H = k̂ × E / η: Hx = −Ey / η for a wave along +z.
    let eta = 376.730_313;
    assert!(
        (hx + angle.sin() / eta).abs() < 0.01 / eta,
        "Hx peaks at {hx}"
    );
}

#[test]
fn s_parameters_need_every_port_excited() {
    let mut project = project("100");
    port(&mut project, "p1", Face::ZMin, None);
    port(&mut project, "p2", Face::ZMax, None);
    s_parameters(&mut project);
    let p1 = crate::data::excitation::ExcitationId(0);
    let setup = project
        .create_setup(SetupInput {
            name: "only p1".into(),
            setup: SolverSetup {
                excitations: Some(vec![p1]),
                ..SolverSetup::new("fdtd_1d")
                    .with("cells_per_wavelength", "20")
                    .with("min_cell_size", "0.01")
                    .with_choice("stop", "duration")
                    .with("duration", "1")
            },
        })
        .unwrap();
    let Err(crate::jobs::SubmitError::NotRunnable { issues }) = JobSpec::new(&project, setup, None)
    else {
        panic!("the setup should not run");
    };
    assert_eq!(
        issues[0].message,
        "S-parameters 'S' need port 'p2', which the setup does not excite"
    );
}

#[test]
fn progress_times_keep_four_significant_digits() {
    use super::significant;
    assert_eq!(significant(0.004_744_2, 4), "0.004744");
    assert_eq!(significant(12.345_6, 4), "12.35");
    assert_eq!(significant(1234.5, 4), "1234");
    assert_eq!(significant(0.0, 4), "0");
}

#[test]
fn a_monitor_region_keeps_the_nodes_inside_it() {
    let mut project = project("100");
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    monitor(&mut project, MonitorField::E, "5");
    monitor_in(
        &mut project,
        MonitorField::E,
        "5",
        Some(Region::z("20", "50")),
    );
    monitor_in(
        &mut project,
        MonitorField::E,
        "5",
        Some(Region::z("33.3", "33.3")),
    );
    let results = run(&mut project);
    let (all_z, [all_ex, ..]) = snapshot(&results, 0);
    let (z, [ex, ..]) = snapshot(&results, 1);
    assert!(z.iter().all(|z| (0.02 - 1e-12..=0.05 + 1e-12).contains(z)));
    assert_eq!(
        z.len(),
        all_z.iter().filter(|z| (0.02..=0.05).contains(*z)).count()
    );
    let offset = all_z.iter().position(|other| *other == z[0]).unwrap();
    assert_eq!(ex, all_ex[offset..offset + z.len()]);

    // A flat region between two nodes gives the nearest one.
    let (point, [value, ..]) = snapshot(&results, 2);
    let nearest = all_z
        .iter()
        .enumerate()
        .min_by(|a, b| (a.1 - 0.0333).abs().total_cmp(&(b.1 - 0.0333).abs()))
        .unwrap()
        .0;
    assert_eq!(
        (point, value),
        (vec![all_z[nearest]], vec![all_ex[nearest]])
    );
}

#[test]
fn diagnostics_tell_what_a_run_did() {
    // A slab between two ports whose ε_r rises from 1 to 2 at 1 ns, run
    // with every diagnostic.
    let mut project = project("100");
    let switched = material(
        &mut project,
        "switched",
        normal("1.5 + 0.5 * tanh(($t - 1) / 0.01)"),
    );
    layers(
        &mut project,
        &[
            ("switched", switched, "40", "60"),
            ("exit", VACUUM, "60", "100"),
        ],
    );
    port(&mut project, "p1", Face::ZMin, None);
    port(&mut project, "p2", Face::ZMax, None);
    s_parameters(&mut project);
    let mut setup = SolverSetup::new("fdtd_1d")
        .with("cells_per_wavelength", "20")
        .with("min_cell_size", "0.01")
        .with_choice("stop", "duration")
        .with("duration", "2")
        .with("materials_step", "0.5");
    for id in [
        "mesh",
        "materials",
        "materials_over_time",
        "energy",
        "port_signals",
        "excitation",
    ] {
        setup = setup.with_diagnostic(id);
    }
    let setup = project
        .create_setup(SetupInput {
            name: "all".into(),
            setup,
        })
        .unwrap();
    let spec = JobSpec::new(&project, setup, None).unwrap();
    let results = run_job(&spec, &Fdtd1d, &mut RunContext::detached()).unwrap();

    let ids: Vec<_> = results
        .diagnostics
        .iter()
        .map(|result| {
            (
                result.id.as_str(),
                result.terminal.map(|terminal| terminal.excitation.0),
            )
        })
        .collect();
    assert_eq!(
        ids,
        [
            ("mesh", None),
            ("materials", None),
            ("materials_over_time", None),
            ("energy", Some(0)),
            ("port_signals", Some(0)),
            ("excitation", Some(0)),
            ("energy", Some(1)),
            ("port_signals", Some(1)),
            ("excitation", Some(1)),
        ]
    );
    let array =
        |index: usize, name: &str| real(&results.diagnostics[index].arrays[name].array.data);
    let number = |index: usize, name: &str| match &results.diagnostics[index].values[name] {
        crate::jobs::results::DiagnosticValue::Number { value, .. } => *value,
        other => panic!("{name} is {other:?}"),
    };

    // The mesh keeps at least the cells per wavelength asked for.
    let fewest = number(0, "fewest_cells_per_wavelength");
    assert!(fewest >= 19.9, "fewest cells per wavelength {fewest}");
    let dt = number(0, "dt");

    // At t = 0 the slab is ε_r 1; the PML is lossy, the extent is not.
    let z = array(1, "z");
    let middle = z.iter().position(|&z| z >= 0.05).unwrap();
    assert!((array(1, "eps_r")[middle] - 1.0).abs() < 1e-6);
    let first = z.iter().position(|&z| z >= 0.0).unwrap();
    // Node 0 is the PEC behind the PML.
    assert_eq!(array(1, "pec")[0], 1.0);
    assert!(array(1, "sigma")[1..first].iter().all(|&sigma| sigma > 0.0));
    assert_eq!(array(1, "sigma")[middle], 0.0);

    // Sampled every 0.5 ns: ε_r reaches 2.
    let over_time = &results.diagnostics[2];
    let eps_r = &over_time.arrays["eps_r"].array;
    let samples = eps_r.shape[0];
    assert_eq!(samples, array(2, "time").len());
    assert!(samples >= 4, "{samples} samples");
    let last = real(&eps_r.data)[(samples - 1) * z.len() + middle];
    assert!((last - 2.0).abs() < 1e-6, "ε_r at the end {last}");

    // A duration run says so, with its energy sampled throughout.
    assert_eq!(
        results.diagnostics[3].values["stop"],
        crate::jobs::results::DiagnosticValue::Text("the duration".into())
    );
    assert!(number(3, "peak") > 0.0);
    assert!(*array(3, "time").last().unwrap() > 1.9e-9);

    // The port signals rebuild S21 of the first run, and the injected field
    // is the incident wave.
    let incident = array(4, "incident");
    let outgoing = array(4, "outgoing.e1m0");
    assert_eq!(incident, array(5, "incident"));
    let (frequencies, matrices) = s_matrix(&results);
    let dft = |values: &[f64], f: f64| {
        values
            .iter()
            .enumerate()
            .fold(Complex::ZERO, |sum, (n, &value)| {
                sum + Complex::cis(-2.0 * PI * f * n as f64 * dt) * value
            })
    };
    for index in [0, 500, 1000] {
        let f = frequencies[index];
        let s21 = dft(outgoing, f) / dft(incident, f);
        let error = (s21 - matrices[index][1][0]).abs();
        assert!(error < 1e-9, "S21 at {f} Hz off by {error}");
    }
}

#[test]
fn a_time_monitor_without_an_end_records_until_the_run_stops() {
    let mut project = project("100");
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    for (name, end) in [
        ("open", None),
        ("to 1.5 ns", Some("1.5")),
        ("to 0.5 ns", Some("0.5")),
    ] {
        project
            .create_output(OutputInput {
                placing: Default::default(),
                name: name.into(),
                kind: OutputKind::FieldMonitor {
                    field: MonitorField::E,
                    at: Sampling::Times {
                        start: "0.2".into(),
                        end: end.map(Into::into),
                        every: Some("20".into()),
                    },
                    region: None,
                    precision: Default::default(),
                },
            })
            .unwrap();
    }
    let results = run_with(&mut project, StopCriterion::Duration { time: "1.5".into() }).unwrap();
    let series = |index: usize| {
        let OutputData::FieldSeries(series) = &results.outputs[index].data else {
            panic!("a field series expected");
        };
        (
            real(&series.times.data).to_vec(),
            real(&series.x.data).to_vec(),
        )
    };
    let (open, open_x) = series(0);
    let (to_end, to_end_x) = series(1);
    let (short, _) = series(2);

    // Every 20 steps, evenly, up to the stop, the same as ending there,
    // and up to its end, the same as the open one to there.
    let step = open[1] - open[0];
    assert!(
        open.windows(2)
            .all(|pair| (pair[1] - pair[0] - step).abs() < 1e-15),
        "{open:?}"
    );
    assert!((open[0] - 0.2e-9).abs() < step / 2.0);
    assert!(1.5e-9 - open.last().unwrap() < step, "{open:?}");
    let to_half = open
        .iter()
        .filter(|&&time| time <= 0.5e-9 + step / 40.0)
        .count();
    assert_eq!(short, open[..to_half], "every {step}");
    assert_eq!((open, open_x), (to_end, to_end_x));
}

fn energy_balance(project: &mut Project) {
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: "balance".into(),
            kind: OutputKind::EnergyBalance {},
        })
        .unwrap();
}

/// The run's energy balance, as fractions of the incident power: per
/// frequency, the ports', faces' and materials' rows and the residual.
struct Fractions {
    frequencies: Vec<f64>,
    ports: Vec<Vec<f64>>,
    faces: Vec<(Face, Vec<f64>)>,
    materials: Vec<(String, Vec<f64>)>,
    residual: Vec<f64>,
    totals: crate::jobs::results::EnergyTotals,
}

fn fractions(results: &Results<crate::jobs::results::Array>) -> Fractions {
    let balance = results
        .outputs
        .iter()
        .find_map(|result| match &result.data {
            OutputData::EnergyBalance(balance) => Some(balance),
            _ => None,
        })
        .expect("an energy balance");
    let frequencies = real(&balance.frequencies.data).to_vec();
    let incident = real(&balance.incident.data);
    let count = frequencies.len();
    let rows = |array: &crate::jobs::results::Array| -> Vec<Vec<f64>> {
        real(&array.data)
            .chunks(count.max(1))
            .map(|row| row.iter().zip(incident).map(|(p, i)| p / i).collect())
            .collect()
    };
    Fractions {
        frequencies,
        ports: rows(&balance.ports),
        faces: balance
            .face_names
            .iter()
            .copied()
            .zip(rows(&balance.faces))
            .collect(),
        materials: balance
            .material_ids
            .iter()
            .map(|material| material.name.clone())
            .zip(rows(&balance.materials))
            .collect(),
        residual: rows(&balance.residual).remove(0),
        totals: balance.totals.clone().expect("time-domain totals"),
    }
}

#[test]
fn energy_balances_account_for_lossy_and_dispersive_slabs() {
    use crate::data::material::DispersionTerm;
    let debye = DispersionTerm::Debye {
        delta: "3".into(),
        relaxation_time: "0.02".into(),
    };
    let lorentz = DispersionTerm::Lorentz {
        delta: "3".into(),
        resonance_frequency: "20".into(),
        damping: "2".into(),
    };
    let tau = 0.02e-9;
    let (w0, gamma) = (2.0 * PI * 20e9, 2.0 * PI * 2e9);
    let lorentz_chi =
        move |w: f64| Complex::new(3.0 * w0 * w0, 0.0) / Complex::new(w0 * w0 - w * w, w * gamma);
    // (name, material, ε_r(ω), μ_r(ω))
    type Relative = Box<dyn Fn(f64) -> Complex>;
    let cases: Vec<(&str, NormalMaterial<String>, Relative, Relative)> = vec![
        (
            "conductive",
            NormalMaterial {
                sigma: "0.5".into(),
                ..normal("2")
            },
            Box::new(|w| Complex::new(2.0, -0.5 / (w * super::medium::EPS_0))),
            Box::new(|_| Complex::new(1.0, 0.0)),
        ),
        (
            "magnetic",
            NormalMaterial {
                mu_r: "2".into(),
                sigma_m: "20000".into(),
                ..normal("2")
            },
            Box::new(|_| Complex::new(2.0, 0.0)),
            Box::new(|w| Complex::new(2.0, -20_000.0 / (w * super::medium::MU_0))),
        ),
        (
            "varying",
            NormalMaterial {
                sigma: "0.5 + 0 * $z".into(),
                ..normal("2 + 0 * $z")
            },
            Box::new(|w| Complex::new(2.0, -0.5 / (w * super::medium::EPS_0))),
            Box::new(|_| Complex::new(1.0, 0.0)),
        ),
        (
            "debye",
            NormalMaterial {
                electric_dispersion: vec![debye],
                ..normal("2")
            },
            Box::new(move |w| {
                Complex::new(2.0, 0.0) + Complex::new(3.0, 0.0) / Complex::new(1.0, w * tau)
            }),
            Box::new(|_| Complex::new(1.0, 0.0)),
        ),
        (
            "table",
            NormalMaterial {
                dispersion_table: Some(measured_table()),
                ..normal("2")
            },
            Box::new(|w| measured(w / (2.0 * PI))),
            Box::new(|_| Complex::new(1.0, 0.0)),
        ),
        (
            "magnetic lorentz",
            NormalMaterial {
                magnetic_dispersion: vec![lorentz],
                ..normal("2")
            },
            Box::new(|_| Complex::new(2.0, 0.0)),
            Box::new(move |w| Complex::new(1.0, 0.0) + lorentz_chi(w)),
        ),
    ];
    for (name, kind, eps, mu) in cases {
        let mut project = project("100");
        let slab = material(&mut project, name, kind);
        layers(
            &mut project,
            &[("slab", slab, "40", "50"), ("behind", VACUUM, "50", "100")],
        );
        plane_wave(&mut project, Direction::PlusZ, Polarization::X);
        energy_balance(&mut project);
        let results = run_meshed(
            &mut project,
            "40",
            StopCriterion::EnergyDecay {
                level_db: "-60".into(),
            },
        )
        .unwrap();
        let balance = fractions(&results);
        assert!(balance.ports.is_empty());
        let faces: Vec<Face> = balance.faces.iter().map(|(face, _)| *face).collect();
        assert_eq!(faces, [Face::ZMin, Face::ZMax]);
        let names: Vec<&str> = balance
            .materials
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(names, [name], "only the slab absorbs");
        for (k, &frequency) in balance.frequencies.iter().enumerate().step_by(100) {
            let w = 2.0 * PI * frequency;
            let field = |z| slab_field(frequency, eps(w), mu(w), 40e-3, 50e-3, z);
            let reflected = (field(0.0) - Complex::new(1.0, 0.0)).abs().powi(2);
            let transmitted = field(100e-3).abs().powi(2);
            let absorbed = 1.0 - reflected - transmitted;
            let measured = [
                balance.faces[0].1[k],
                balance.faces[1].1[k],
                balance.materials[0].1[k],
            ];
            for (what, measured, expected) in [
                ("reflected", measured[0], reflected),
                ("transmitted", measured[1], transmitted),
                ("absorbed", measured[2], absorbed),
            ] {
                assert!(
                    (measured - expected).abs() < 0.01,
                    "{name} at {frequency} Hz: {what} {measured}, analytic {expected}"
                );
            }
            assert!(
                balance.residual[k].abs() < 0.01,
                "{name} at {frequency} Hz: residual {}",
                balance.residual[k]
            );
        }
        let totals = balance.totals;
        assert!(
            totals.residual.abs() < 0.01 * totals.injected,
            "{name}: {totals:?}"
        );
        assert!(totals.absorbed > 0.0, "{name}: {totals:?}");
    }
}

#[test]
fn energy_balances_of_port_runs_match_the_s_parameters() {
    let mut project = project("100");
    let slab = material(
        &mut project,
        "lossy",
        NormalMaterial {
            sigma: "0.3".into(),
            ..normal("3")
        },
    );
    layers(
        &mut project,
        &[("slab", slab, "40", "50"), ("behind", VACUUM, "50", "100")],
    );
    port(&mut project, "p1", Face::ZMin, None);
    port(&mut project, "p2", Face::ZMax, None);
    s_parameters(&mut project);
    energy_balance(&mut project);
    let results = run(&mut project);
    let (_, s) = s_matrix(&results);
    let balance = fractions(&results);
    assert!(balance.faces.is_empty(), "both faces are ports");
    for (k, s) in s.iter().enumerate().step_by(50) {
        let (s11, s21) = (s[0][0].abs().powi(2), s[1][0].abs().powi(2));
        assert!((balance.ports[0][k] - s11).abs() < 1e-9);
        assert!((balance.ports[1][k] - s21).abs() < 1e-9);
        let absorbed = balance.materials[0].1[k];
        assert!(
            (absorbed + s11 + s21 - 1.0).abs() < 0.01,
            "{absorbed} {s11} {s21}"
        );
    }
}

#[test]
fn a_time_varying_material_shows_its_work_in_the_totals() {
    // A lossless medium whose permittivity jumps from 1 to 4 while the
    // pulse is inside keeps D, so E and the field's energy drop: no
    // material absorbs, and the totals do not add up.
    let mut project = project("2000");
    let switched = material(
        &mut project,
        "switched",
        normal("2.5 + 1.5 * tanh(($t - 2) / 0.005)"),
    );
    layers(
        &mut project,
        &[
            ("switched", switched, "100", "1900"),
            ("exit", VACUUM, "1900", "2000"),
        ],
    );
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    energy_balance(&mut project);
    let results = run_with(&mut project, StopCriterion::Duration { time: "8".into() }).unwrap();
    let balance = fractions(&results);
    assert!(balance.materials.is_empty());
    let totals = balance.totals;
    assert_eq!(totals.absorbed, 0.0);
    // The pulse is inside at the switch, half its energy electric. ½D²/ε
    // falls to a quarter, so the modulation takes 3/8 of the energy, and
    // the totals add up with it.
    let taken = -totals.modulation / totals.injected;
    assert!((taken - 0.375).abs() < 0.01, "{totals:?}");
    assert!(totals.residual.abs() < 0.02 * totals.injected, "{totals:?}");
}

/// A conversion of orders −1 to 1 at 1 GHz.
fn first_orders() -> Option<Conversion<String>> {
    Some(Conversion {
        modulation_frequency: "1".into(),
        orders: Orders { min: -1, max: 1 },
    })
}

/// A 2 mm sheet at 50 mm with ε(t) = 1 + 0.4 cos 2π·1 GHz·t, and the
/// first-order sidebands it radiates for unit E at `frequency`, forward:
/// (ω ± ω_m) d Δε / (4c). The phase mismatch over the sheet, ω_m d / c, is
/// 0.04 rad, so the sheet is thin for them.
fn modulated_sheet(project: &mut Project) -> impl Fn(f64, i32) -> f64 + use<> {
    let sheet = material(project, "sheet", normal("1 + 0.4 * cos(2 * PI * $t)"));
    layers(
        project,
        &[
            ("sheet", sheet, "50", "52"),
            ("behind", VACUUM, "52", "100"),
        ],
    );
    |frequency, order| {
        let shifted = frequency + f64::from(order) * 1e9;
        2.0 * PI * shifted.abs() * 2e-3 * 0.4 / (4.0 * C_0)
    }
}

#[test]
fn a_modulated_sheet_radiates_the_first_order_sidebands_to_a_probe() {
    // A 4.8–5.2 GHz pulse is far narrower than the 1 GHz modulation, so
    // the orders do not overlap.
    let mut project = project_in("100", "4.8", "5.2");
    let expected = modulated_sheet(&mut project);
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: "behind".into(),
            kind: OutputKind::FieldProbe {
                field: ProbeField::E,
                component: Component::X,
                position: Point::z("80".into()),
                band: None,
                conversion: first_orders(),
            },
        })
        .unwrap();
    let model = project.update_model();
    assert!(model.warnings.is_empty(), "{:?}", model.warnings);
    let results = run(&mut project);

    let OutputData::TimeSignal(probe) = &results.outputs[0].data else {
        panic!("time signal expected");
    };
    let conversion = probe.conversion.as_ref().expect("a conversion");
    assert_eq!(real(&conversion.orders.data), [-1.0, 0.0, 1.0]);
    let frequencies = real(&conversion.frequencies.data);
    let values = complex(&conversion.values.data);
    assert_eq!(conversion.values.shape, [3, frequencies.len()]);
    let mut worst: f64 = 0.0;
    for (k, &f) in frequencies.iter().enumerate() {
        let at = |order: usize| values[order * frequencies.len() + k].abs();
        // Order 0 passes nearly untouched: its change is second order.
        assert!((at(1) - 1.0).abs() < 0.01, "|H₀| {} at {f}", at(1));
        for (row, order) in [(0, -1), (2, 1)] {
            worst = worst.max(at(row) / expected(f, order) - 1.0);
            worst = worst.max(1.0 - at(row) / expected(f, order));
        }
    }
    assert!(worst < 0.01, "off by {worst}");
}

#[test]
fn a_tone_sweep_separates_orders_a_wide_signal_would_overlap() {
    // 3–7 GHz is four times wider than the 1 GHz modulation: one pulse
    // would mix every order, but one tone per frequency keeps them apart.
    let mut project = project_in("100", "3", "7");
    let expected = modulated_sheet(&mut project);
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: "behind".into(),
            kind: OutputKind::FieldProbe {
                field: ProbeField::E,
                component: Component::X,
                position: Point::z("80".into()),
                band: None,
                conversion: first_orders(),
            },
        })
        .unwrap();
    let results = run_with(&mut project, StopCriterion::ToneSweep { tones: "5".into() }).unwrap();

    let OutputData::TimeSignal(probe) = &results.outputs[0].data else {
        panic!("time signal expected");
    };
    let conversion = probe.conversion.as_ref().expect("a conversion");
    let frequencies = real(&conversion.frequencies.data);
    assert_eq!(frequencies, [3e9, 4e9, 5e9, 6e9, 7e9]);
    let values = complex(&conversion.values.data);
    let mut worst: f64 = 0.0;
    for (k, &f) in frequencies.iter().enumerate() {
        let at = |order: usize| values[order * frequencies.len() + k].abs();
        assert!((at(1) - 1.0).abs() < 0.01, "|H₀| {} at {f}", at(1));
        for (row, order) in [(0, -1), (2, 1)] {
            worst = worst.max((at(row) / expected(f, order) - 1.0).abs());
        }
    }
    assert!(worst < 0.02, "off by {worst}");
    let spectrum = complex(&probe.spectrum.as_ref().unwrap().values.data);
    assert!(spectrum.iter().all(|h| (h.abs() - 1.0).abs() < 0.01));
}

#[test]
fn a_modulated_sheet_between_ports_has_the_conversion_matrix() {
    let mut project = project_in("100", "4.8", "5.2");
    let expected = modulated_sheet(&mut project);
    port(&mut project, "p1", Face::ZMin, None);
    port(&mut project, "p2", Face::ZMax, None);
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: "S".into(),
            kind: OutputKind::SParameters {
                ports: None,
                conversion: first_orders(),
            },
        })
        .unwrap();
    let results = run(&mut project);

    let OutputData::SMatrix(matrix) = &results.outputs[0].data else {
        panic!("an S-matrix expected");
    };
    let conversion = matrix.conversion.as_ref().expect("a conversion");
    let count = real(&matrix.frequencies.data).len();
    assert_eq!(conversion.values.shape, [3, count, 2, 2]);
    assert_eq!(matrix.wave_impedances.len(), 2);
    let values = complex(&conversion.values.data);
    let frequencies = real(&conversion.frequencies.data);
    // S_ij,n at values[((n · count + k) · 2 + i) · 2 + j].
    let at =
        |order: usize, k: usize, i: usize, j: usize| values[((order * count + k) * 2 + i) * 2 + j];
    let mut worst: f64 = 0.0;
    for (k, &f) in frequencies.iter().enumerate() {
        // Order 0 is the ordinary S-matrix, a match and a thru here.
        assert!((at(1, k, 1, 0).abs() - 1.0).abs() < 0.01);
        for (row, order) in [(0, -1), (2, 1)] {
            for (i, j) in [(1, 0), (0, 1)] {
                let ratio = at(row, k, i, j).abs() / expected(f, order);
                worst = worst.max((ratio - 1.0).abs());
            }
        }
    }
    assert!(worst < 0.01, "off by {worst}");
}

#[test]
fn varying_terms_that_keep_their_values_run_as_constant_ones() {
    use crate::data::material::DispersionTerm;
    let run = |varying: &str| {
        let mut project = project("100");
        let field = |value: &str| format!("{value}{varying}");
        let slab = material(
            &mut project,
            "slab",
            NormalMaterial {
                electric_dispersion: vec![
                    DispersionTerm::Debye {
                        delta: field("2"),
                        relaxation_time: field("0.05"),
                    },
                    DispersionTerm::Lorentz {
                        delta: field("1.5"),
                        resonance_frequency: field("6"),
                        damping: field("0.5"),
                    },
                ],
                magnetic_dispersion: vec![DispersionTerm::Drude {
                    plasma_frequency: field("2"),
                    collision_frequency: field("1"),
                }],
                ..normal("2")
            },
        );
        layers(
            &mut project,
            &[("slab", slab, "40", "60"), ("after", VACUUM, "60", "100")],
        );
        plane_wave(&mut project, Direction::PlusZ, Polarization::X);
        project
            .create_output(OutputInput {
                placing: Default::default(),
                name: "behind".into(),
                kind: OutputKind::FieldProbe {
                    field: ProbeField::E,
                    component: Component::X,
                    position: Point::z("80".into()),
                    band: None,
                    conversion: None,
                },
            })
            .unwrap();
        let results = run_with(&mut project, StopCriterion::Duration { time: "3".into() }).unwrap();
        signal(&results, 0).2
    };
    let (constant, varying) = (run(""), run(" + 0 * $t"));
    assert_eq!(constant.len(), varying.len());
    let peak = constant.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    assert!(peak > 0.1);
    for (a, b) in constant.iter().zip(&varying) {
        assert!((a - b).abs() < 1e-12 * peak, "{a} against {b}");
    }
}

#[test]
fn a_plasma_switched_on_around_a_wave_raises_its_frequency() {
    // Flash ionization: a plasma of f_p = 8 GHz appears at 4 ns while a
    // 5.5–6.5 GHz pulse is inside. The wave keeps its wavelength, so its
    // frequency rises to √(f² + f_p²), 10 GHz at 6 GHz.
    let mut project = project_in("3000", "5.5", "6.5");
    let plasma = material(
        &mut project,
        "plasma",
        NormalMaterial {
            electric_dispersion: vec![crate::data::material::DispersionTerm::Drude {
                plasma_frequency: "4 * (1 + tanh(($t - 4) / 0.005))".into(),
                collision_frequency: "0".into(),
            }],
            ..normal("1")
        },
    );
    layers(
        &mut project,
        &[
            ("plasma", plasma, "100", "2900"),
            ("exit", VACUUM, "2900", "3000"),
        ],
    );
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: "behind".into(),
            kind: OutputKind::FieldProbe {
                field: ProbeField::E,
                component: Component::X,
                position: Point::z("2950".into()),
                band: Some(Band {
                    start: "0".into(),
                    end: "12".into(),
                }),
                conversion: None,
            },
        })
        .unwrap();
    let results = run_with(&mut project, StopCriterion::Duration { time: "26".into() }).unwrap();

    let OutputData::TimeSignal(probe) = &results.outputs[0].data else {
        panic!("time signal expected");
    };
    let band = probe.band.as_ref().expect("a band spectrum");
    let frequencies = real(&band.frequencies.data);
    let (peak, _) =
        frequencies
            .iter()
            .zip(complex(&band.values.data))
            .fold((0.0, 0.0), |best, (&f, value)| {
                if value.abs() > best.1 {
                    (f, value.abs())
                } else {
                    best
                }
            });
    assert!((peak / 10e9 - 1.0).abs() < 0.02, "peak at {peak} Hz");
}

#[test]
fn a_plasma_switched_on_takes_its_energy_in_the_totals() {
    // A 4–8 GHz pulse is inside a 400 mm slab when its plasma appears:
    // the electrons born there keep part of the wave's energy, which counts
    // as the plasma's, and the totals add up with it.
    let mut project = project_in("600", "4", "8");
    let plasma = material(
        &mut project,
        "plasma",
        NormalMaterial {
            electric_dispersion: vec![crate::data::material::DispersionTerm::Drude {
                plasma_frequency: "4 * (1 + tanh(($t - 1.9) / 0.005))".into(),
                collision_frequency: "0".into(),
            }],
            ..normal("1")
        },
    );
    layers(
        &mut project,
        &[
            ("plasma", plasma, "100", "500"),
            ("exit", VACUUM, "500", "600"),
        ],
    );
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    energy_balance(&mut project);
    let setup = SolverSetup::new("fdtd_1d")
        .with("cells_per_wavelength", "30")
        .with("min_cell_size", "0.01")
        .with("frequency_points", "21")
        .with_choice("stop", "duration")
        .with("duration", "12");
    let results = run_setup(&mut project, setup).unwrap();
    let totals = fractions(&results).totals;
    assert_eq!(totals.modulation, 0.0);
    assert!(totals.absorbed > 0.01 * totals.injected, "{totals:?}");
    assert!(totals.residual.abs() < 0.02 * totals.injected, "{totals:?}");
}

#[test]
fn a_switched_slab_halves_the_frequency_of_what_it_lets_through() {
    // ε_r jumps from 1 to 4 at 4 ns while a 5.5–6.5 GHz pulse is inside.
    // The wave keeps its wavelength, so the forward pulse leaves at half
    // its frequency: its spectrum behind the slab peaks near 3 GHz.
    let mut project = project_in("3000", "5.5", "6.5");
    let switched = material(
        &mut project,
        "switched",
        normal("2.5 + 1.5 * tanh(($t - 4) / 0.005)"),
    );
    layers(
        &mut project,
        &[
            ("switched", switched, "100", "2900"),
            ("exit", VACUUM, "2900", "3000"),
        ],
    );
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: "behind".into(),
            kind: OutputKind::FieldProbe {
                field: ProbeField::E,
                component: Component::X,
                position: Point::z("2950".into()),
                band: Some(Band {
                    start: "0".into(),
                    end: "10".into(),
                }),
                conversion: None,
            },
        })
        .unwrap();
    energy_balance(&mut project);
    let results = run_with(&mut project, StopCriterion::Duration { time: "26".into() }).unwrap();

    let OutputData::TimeSignal(probe) = &results.outputs[0].data else {
        panic!("time signal expected");
    };
    let band = probe.band.as_ref().expect("a band spectrum");
    assert_eq!(band.values.unit, "V·s/m");
    let frequencies = real(&band.frequencies.data);
    assert_eq!((frequencies[0], *frequencies.last().unwrap()), (0.0, 10e9));
    let (peak, _) =
        frequencies
            .iter()
            .zip(complex(&band.values.data))
            .fold((0.0, 0.0), |best, (&f, value)| {
                if value.abs() > best.1 {
                    (f, value.abs())
                } else {
                    best
                }
            });
    assert!((peak / 3e9 - 1.0).abs() < 0.02, "peak at {peak} Hz");

    let totals = fractions(&results).totals;
    assert!(totals.modulation < 0.0, "{totals:?}");
    assert!(totals.residual.abs() < 0.02 * totals.injected, "{totals:?}");
}

fn element(project: &mut Project, name: &str, z: &str, circuit: Circuit<String>) {
    project
        .create_element(ElementInput {
            state: None,
            ports: Vec::new(),
            model: None,
            placing: Default::default(),
            name: name.into(),
            position: Point::z(z.into()),
            end: None,
            circuit,
        })
        .unwrap();
}

/// An RLC circuit of `r` Ω, `l` nH and `c` pF.
fn rlc(topology: Topology, r: Option<&str>, l: Option<&str>, c: Option<&str>) -> Circuit<String> {
    Circuit::Rlc {
        topology,
        resistance: r.map(Into::into),
        inductance: l.map(Into::into),
        capacitance: c.map(Into::into),
    }
}

/// The admittance per square of a circuit of `r` Ω, `l` H and `c` F at
/// `frequency`.
fn admittance(
    topology: Topology,
    r: Option<f64>,
    l: Option<f64>,
    c: Option<f64>,
    frequency: f64,
) -> Complex {
    let w = 2.0 * PI * frequency;
    let one = Complex::new(1.0, 0.0);
    match topology {
        Topology::Parallel => {
            r.map_or(Complex::ZERO, |r| Complex::new(1.0 / r, 0.0))
                + l.map_or(Complex::ZERO, |l| Complex::new(0.0, -1.0 / (w * l)))
                + c.map_or(Complex::ZERO, |c| Complex::new(0.0, w * c))
        }
        Topology::Series => {
            let z = Complex::new(r.unwrap_or(0.0), 0.0)
                + l.map_or(Complex::ZERO, |l| Complex::new(0.0, w * l))
                + c.map_or(Complex::ZERO, |c| Complex::new(0.0, -1.0 / (w * c)));
            one / z
        }
    }
}

#[test]
fn a_sheet_between_two_ports_has_the_analytic_s_parameters() {
    let eta_0 = super::medium::MU_0 * C_0;
    // (topology, Ω, nH, pF): a resistor, a capacitor, an inductor, a
    // parallel tank and a series resonator near 5 GHz.
    let cases = [
        (Topology::Parallel, Some(200.0), None, None),
        (Topology::Parallel, None, None, Some(0.05)),
        (Topology::Parallel, None, Some(10.0), None),
        (Topology::Parallel, Some(500.0), Some(20.0), Some(0.05)),
        (Topology::Series, Some(50.0), Some(10.0), Some(0.1)),
    ];
    for (topology, r, l, c) in cases {
        let mut project = project("100");
        let text = |value: Option<f64>| value.map(|value| value.to_string());
        let (rt, lt, ct) = (text(r), text(l), text(c));
        element(
            &mut project,
            "sheet",
            "50",
            rlc(topology, rt.as_deref(), lt.as_deref(), ct.as_deref()),
        );
        port(&mut project, "p1", Face::ZMin, None);
        port(&mut project, "p2", Face::ZMax, None);
        s_parameters(&mut project);
        let results = run(&mut project);
        let (frequencies, matrices) = s_matrix(&results);
        let worst = frequencies
            .iter()
            .zip(&matrices)
            .map(|(&f, s)| {
                let y =
                    admittance(topology, r, l.map(|l| l * 1e-9), c.map(|c| c * 1e-12), f) * eta_0;
                let two = Complex::new(2.0, 0.0);
                // 50 mm of line to the sheet from either port.
                let p = Complex::cis(-2.0 * PI * f * 0.05 / C_0);
                let s11 = Complex::ZERO - y / (two + y) * p * p;
                let s21 = two / (two + y) * p * p;
                [
                    (s[0][0] - s11).abs(),
                    (s[1][1] - s11).abs(),
                    (s[1][0] - s21).abs(),
                    (s[0][1] - s21).abs(),
                ]
                .into_iter()
                .fold(0.0, f64::max)
            })
            .fold(0.0, f64::max);
        assert!(
            worst < 0.01,
            "{topology:?} {r:?} Ω {l:?} nH {c:?} pF: off by {worst}"
        );
    }
}

#[test]
fn loads_graded_by_their_copy_act_as_the_loads_written_out() {
    use odezva_core::data::{
        anchors::Placing,
        copies::LatticeStep,
        node::{NodeInput, NodeKind},
    };
    // `+ 0 * $t` makes the values vary in time, so the run evaluates them
    // in its runtime, for each copy.
    let graded = {
        let mut project = project("100");
        let row = project
            .create_node(NodeInput::new(
                "row",
                NodeKind::Array {
                    cells: None,
                    steps: vec![LatticeStep {
                        count: "2".into(),
                        step: Point::z("20".into()),
                    }],
                },
            ))
            .unwrap();
        project
            .create_element(ElementInput {
                state: None,
                ports: Vec::new(),
                model: None,
                placing: Placing {
                    parent: Some(row.into()),
                    gap: false,
                    ..Placing::default()
                },
                name: "sheet".into(),
                position: Point::z("40".into()),
                end: None,
                circuit: rlc(
                    Topology::Parallel,
                    Some("200 + 100 * $i + 0 * $t"),
                    None,
                    None,
                ),
            })
            .unwrap();
        project
    };
    let mut written = project("100");
    element(
        &mut written,
        "first",
        "40",
        rlc(Topology::Parallel, Some("200 + 0 * $t"), None, None),
    );
    element(
        &mut written,
        "second",
        "60",
        rlc(Topology::Parallel, Some("300 + 0 * $t"), None, None),
    );
    let matrices = [graded, written].map(|mut project| {
        port(&mut project, "p1", Face::ZMin, None);
        port(&mut project, "p2", Face::ZMax, None);
        s_parameters(&mut project);
        s_matrix(&run(&mut project)).1
    });
    let worst = matrices[0]
        .iter()
        .zip(&matrices[1])
        .flat_map(|(a, b)| (0..2).flat_map(move |i| (0..2).map(move |j| (a[i][j] - b[i][j]).abs())))
        .fold(0.0, f64::max);
    assert!(worst < 1e-9, "off by {worst}");
    // And they differ from two equal loads: the grading is not lost.
    let mut equal = project("100");
    element(
        &mut equal,
        "first",
        "40",
        rlc(Topology::Parallel, Some("200 + 0 * $t"), None, None),
    );
    element(
        &mut equal,
        "second",
        "60",
        rlc(Topology::Parallel, Some("200 + 0 * $t"), None, None),
    );
    port(&mut equal, "p1", Face::ZMin, None);
    port(&mut equal, "p2", Face::ZMax, None);
    s_parameters(&mut equal);
    let same = s_matrix(&run(&mut equal)).1;
    let apart = matrices[1]
        .iter()
        .zip(&same)
        .map(|(a, b)| (a[0][0] - b[0][0]).abs())
        .fold(0.0, f64::max);
    assert!(apart > 1e-3, "{apart}");
}

#[test]
fn copied_ports_and_probes_act_as_the_ones_written_out() {
    use odezva_core::data::{
        anchors::Placing,
        copies::LatticeStep,
        excitation::Terminal,
        node::{ExcitationCopies, NodeInput, NodeKind},
    };
    let mut copied = project("100");
    let mut row = NodeInput::new(
        "row",
        NodeKind::Array {
            cells: None,
            steps: vec![LatticeStep {
                count: "2".into(),
                step: Point::z("20".into()),
            }],
        },
    );
    row.excitations = ExcitationCopies::Copy;
    let row = copied.create_node(row).unwrap();
    let inside = Placing {
        parent: Some(row.into()),
        gap: false,
        ..Placing::default()
    };
    let feed = copied
        .create_excitation(ExcitationInput {
            placing: inside.clone(),
            name: "feed".into(),
            signal: None,
            kind: ExcitationKind::discrete_port_z("40"),
        })
        .unwrap();
    copied
        .create_output(OutputInput {
            placing: inside,
            name: "p".into(),
            kind: OutputKind::FieldProbe {
                field: ProbeField::E,
                component: Component::X,
                position: Point::z("50".into()),
                band: None,
                conversion: None,
            },
        })
        .unwrap();
    s_parameters(&mut copied);
    let mut written = project("100");
    discrete_port(&mut written, "first", "40", None);
    discrete_port(&mut written, "second", "60", None);
    probe(&mut written, ProbeField::E, Component::X, "50");
    probe(&mut written, ProbeField::E, Component::X, "70");
    s_parameters(&mut written);
    let (copied, written) = (run(&mut copied), run(&mut written));

    let terminals = |results: &Results<crate::jobs::results::Array>| {
        results
            .outputs
            .iter()
            .find_map(|output| match &output.data {
                OutputData::SMatrix(matrix) => Some(matrix.terminals.clone()),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(
        terminals(&copied),
        [Terminal::of(feed, 0, 0), Terminal::of(feed, 1, 0)]
    );
    let (a, b) = (s_matrix(&copied).1, s_matrix(&written).1);
    let worst = a
        .iter()
        .zip(&b)
        .flat_map(|(a, b)| (0..2).flat_map(move |i| (0..2).map(move |j| (a[i][j] - b[i][j]).abs())))
        .fold(0.0, f64::max);
    assert!(worst < 1e-9, "off by {worst}");
    // Probe copy c in the run of port copy t is probe c in the run of
    // port t written out: there, the probe at 70 and the port with id 1.
    let probes = |results: &Results<crate::jobs::results::Array>| {
        let mut found: Vec<(u32, Option<usize>, Vec<f64>)> = results
            .outputs
            .iter()
            .enumerate()
            .filter(|(_, output)| matches!(output.data, OutputData::TimeSignal(_)))
            .map(|(index, output)| {
                let copy = output.copy + u32::from(output.name.ends_with("70"));
                let run = output
                    .terminal
                    .map(|terminal| terminal.copy as usize + terminal.excitation.0);
                (copy, run, signal(results, index).2)
            })
            .collect();
        found.sort_by_key(|(copy, run, _)| (*copy, *run));
        found
    };
    let (a, b) = (probes(&copied), probes(&written));
    assert_eq!(a.len(), 4);
    for ((copy, run, a), (_, _, b)) in a.iter().zip(&b) {
        let worst = a
            .iter()
            .zip(b)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max);
        assert!(worst < 1e-12, "probe {copy} in run {run:?}: off by {worst}");
    }
}

#[test]
fn a_touchstone_block_acts_as_the_circuit_it_was_measured_from() {
    use crate::data::touchstone_block::{BlockParameter, TouchstoneBlock};
    let eta_0 = super::medium::MU_0 * C_0;
    // (topology, Ω, H, F, as what): a lossy capacitor as S, a series
    // resonator as Z, a parallel tank as Y.
    let cases = [
        (
            Topology::Parallel,
            Some(200.0),
            None,
            Some(0.05e-12),
            BlockParameter::S,
        ),
        (
            Topology::Series,
            Some(50.0),
            Some(10e-9),
            Some(0.1e-12),
            BlockParameter::Z,
        ),
        (
            Topology::Parallel,
            Some(500.0),
            Some(20e-9),
            Some(0.05e-12),
            BlockParameter::Y,
        ),
    ];
    for (topology, r, l, c, parameter) in cases {
        let frequencies: Vec<f64> = (0..200)
            .map(|k| 0.1e9 * 300f64.powf(k as f64 / 199.0))
            .collect();
        let values = frequencies
            .iter()
            .map(|&f| {
                let y = admittance(topology, r, l, c, f);
                let one = Complex::new(1.0, 0.0);
                match parameter {
                    BlockParameter::Y => y,
                    BlockParameter::Z => one / y,
                    BlockParameter::S => {
                        let y = y * Complex::new(50.0, 0.0);
                        (one - y) / (one + y)
                    }
                }
            })
            .collect();
        let mut project = project("100");
        element(
            &mut project,
            "block",
            "50",
            Circuit::Touchstone(Box::new(TouchstoneBlock {
                parameter,
                reference_impedance: 50.0,
                ports: 1,
                frequencies,
                values,
                max_order: 10,
                error_limit: 1e-4,
                source: None,
                port_names: Vec::new(),
            })),
        );
        port(&mut project, "p1", Face::ZMin, None);
        port(&mut project, "p2", Face::ZMax, None);
        s_parameters(&mut project);
        project
            .create_output(OutputInput {
                placing: Default::default(),
                name: "balance".into(),
                kind: OutputKind::EnergyBalance {},
            })
            .unwrap();
        let order = project.update_model().elements[0]
            .block_fit
            .as_ref()
            .unwrap()
            .order;
        assert!(order <= 2, "{topology:?} as {parameter:?}: order {order}");
        let results = run(&mut project);
        let (frequencies, matrices) = s_matrix(&results);
        let worst = frequencies
            .iter()
            .zip(&matrices)
            .map(|(&f, s)| {
                let y = admittance(topology, r, l, c, f) * eta_0;
                let two = Complex::new(2.0, 0.0);
                let p = Complex::cis(-2.0 * PI * f * 0.05 / C_0);
                let s11 = Complex::ZERO - y / (two + y) * p * p;
                let s21 = two / (two + y) * p * p;
                [(s[0][0] - s11).abs(), (s[1][0] - s21).abs()]
                    .into_iter()
                    .fold(0.0, f64::max)
            })
            .fold(0.0, f64::max);
        assert!(
            worst < 0.01,
            "{topology:?} as {parameter:?}: off by {worst}"
        );
        // A block counts what C does not hold as heat, so its books close
        // once it has let go.
        for output in &results.outputs {
            if let OutputData::EnergyBalance(balance) = &output.data {
                let totals = balance.totals.as_ref().unwrap();
                assert!(
                    totals.residual.abs() < 5e-3 * totals.injected,
                    "{topology:?}: {totals:?}"
                );
            }
        }
    }
}

#[test]
fn a_salisbury_screen_absorbs_its_frequency() {
    // A sheet of η₀ a quarter wavelength at 5 GHz (15 mm) in front of an
    // electric wall.
    let eta_0 = super::medium::MU_0 * C_0;
    let mut project = project("100");
    boundaries(&mut project, Boundary::Open, Boundary::Electric);
    element(
        &mut project,
        "screen",
        "85",
        Circuit::resistor(&eta_0.to_string()),
    );
    port(&mut project, "p1", Face::ZMin, None);
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: "S".into(),
            kind: OutputKind::SParameters {
                ports: None,
                conversion: None,
            },
        })
        .unwrap();
    let results = run(&mut project);
    let OutputData::SMatrix(matrix) = &results.outputs[0].data else {
        panic!("an S-matrix expected");
    };
    let frequencies = real(&matrix.frequencies.data);
    let values = complex(&matrix.values.data);
    let one = Complex::new(1.0, 0.0);
    let mut worst: f64 = 0.0;
    let mut at_five = 1.0;
    for (&f, &s11) in frequencies.iter().zip(values) {
        let k = 2.0 * PI * f / C_0;
        // The shorted line behind is jη tan kd, in parallel with R = η.
        let short = Complex::new(0.0, eta_0 * (k * 15e-3).tan());
        let z = one / (one / short + Complex::new(1.0 / eta_0, 0.0));
        let eta = Complex::new(eta_0, 0.0);
        let expected = (z - eta) / (z + eta) * Complex::cis(-2.0 * k * 85e-3);
        // 200 mm of travel: above 8 GHz the mesh's dispersion shows.
        if f <= 8e9 {
            worst = worst.max((s11 - expected).abs());
        }
        if (f - 5e9).abs() < 5e6 {
            at_five = s11.abs();
        }
    }
    assert!(worst < 0.01, "off by {worst}");
    assert!(at_five < 0.01, "|S11| {at_five} at 5 GHz");
}

#[test]
fn a_resistive_sheet_absorbs_what_its_s_parameters_miss() {
    let mut project = project("100");
    element(&mut project, "sheet", "50", Circuit::resistor("150"));
    port(&mut project, "p1", Face::ZMin, None);
    port(&mut project, "p2", Face::ZMax, None);
    s_parameters(&mut project);
    energy_balance(&mut project);
    let results = run(&mut project);
    let (_, s) = s_matrix(&results);
    let balance = results
        .outputs
        .iter()
        .find_map(|result| match &result.data {
            OutputData::EnergyBalance(balance) => Some(balance),
            _ => None,
        })
        .expect("an energy balance");
    assert_eq!(balance.element_ids.len(), 1);
    assert_eq!(balance.element_ids[0].name, "sheet");
    let incident = real(&balance.incident.data);
    let absorbed = real(&balance.elements.as_ref().expect("element rows").data);
    for (k, s) in s.iter().enumerate().step_by(50) {
        let (s11, s21) = (s[0][0].abs().powi(2), s[1][0].abs().powi(2));
        let share = absorbed[k] / incident[k];
        assert!(
            (share + s11 + s21 - 1.0).abs() < 0.01,
            "{share} {s11} {s21}"
        );
    }
    let totals = balance.totals.clone().unwrap();
    assert!(totals.absorbed > 0.3 * totals.injected, "{totals:?}");
    assert!(
        totals.modulation.abs() < 1e-6 * totals.injected,
        "{totals:?}"
    );
    assert!(totals.residual.abs() < 0.01 * totals.injected, "{totals:?}");
}

#[test]
fn a_modulated_capacitance_matches_the_modulated_sheet() {
    // C(t) = ΔC (1 + cos 2π·1 GHz·t) with ΔC = ε₀ · 0.4 · 2 mm: the
    // sidebands of the 2 mm sheet of Δε = 0.4, through the static ΔC's
    // transmission at both frequencies.
    let eta_0 = super::medium::MU_0 * C_0;
    let eps_0 = 1.0 / (eta_0 * C_0);
    let delta = eps_0 * 0.4 * 2e-3;
    let mut project = project_in("100", "4.8", "5.2");
    let pf = delta * 1e12;
    element(
        &mut project,
        "varactor",
        "50",
        rlc(
            Topology::Parallel,
            None,
            None,
            Some(&format!("{pf} * (1 + cos(2 * PI * $t))")),
        ),
    );
    port(&mut project, "p1", Face::ZMin, None);
    port(&mut project, "p2", Face::ZMax, None);
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: "S".into(),
            kind: OutputKind::SParameters {
                ports: None,
                conversion: first_orders(),
            },
        })
        .unwrap();
    energy_balance(&mut project);
    let results = run(&mut project);

    let matrix = results
        .outputs
        .iter()
        .find_map(|result| match &result.data {
            OutputData::SMatrix(matrix) => Some(matrix),
            _ => None,
        })
        .expect("an S-matrix");
    let conversion = matrix.conversion.as_ref().expect("a conversion");
    let count = real(&matrix.frequencies.data).len();
    let values = complex(&conversion.values.data);
    let frequencies = real(&conversion.frequencies.data);
    let at =
        |order: usize, k: usize, i: usize, j: usize| values[((order * count + k) * 2 + i) * 2 + j];
    let transmission = |f: f64| {
        let two = Complex::new(2.0, 0.0);
        (two / (two + Complex::new(0.0, 2.0 * PI * f * delta * eta_0))).abs()
    };
    let mut worst: f64 = 0.0;
    for (k, &f) in frequencies.iter().enumerate() {
        for (row, order) in [(0, -1), (2, 1)] {
            let shifted = f + f64::from(order) * 1e9;
            let expected =
                2.0 * PI * shifted * eta_0 * delta / 4.0 * transmission(f) * transmission(shifted);
            let ratio = at(row, k, 1, 0).abs() / expected;
            worst = worst.max((ratio - 1.0).abs());
        }
    }
    assert!(worst < 0.01, "off by {worst}");

    // The modulation's work closes the totals.
    let totals = fractions(&results).totals;
    assert!(
        totals.modulation.abs() > 1e-5 * totals.injected,
        "{totals:?}"
    );
    assert!(totals.residual.abs() < 0.01 * totals.injected, "{totals:?}");
}

#[test]
fn elements_need_their_own_capability_and_a_constant_node() {
    let mut project = project("100");
    element(&mut project, "sheet", "50", Circuit::resistor("100"));
    port(&mut project, "p1", Face::ZMin, None);
    let setup = project
        .create_setup(SetupInput {
            name: "td".into(),
            setup: SolverSetup::new("fdtd_1d"),
        })
        .unwrap();
    let model = project.update_model().clone();
    let without = Capabilities {
        lumped_elements: false,
        diodes: false,
        ..Fdtd1d.info().capabilities
    };
    let issues = model.unsupported(setup, "fdtd_1d", &without).unwrap();
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert!(issues[0].message.contains("lumped elements ('sheet')"));
    assert!(
        model
            .unsupported(setup, "fdtd_1d", &Fdtd1d.info().capabilities)
            .unwrap()
            .is_empty()
    );

    // A diode needs a solver that takes diodes too.
    element(&mut project, "detector", "30", diode("0", "1", &[]));
    let model = project.update_model().clone();
    let rlc_only = Capabilities {
        diodes: false,
        ..Fdtd1d.info().capabilities
    };
    let issues = model.unsupported(setup, "fdtd_1d", &rlc_only).unwrap();
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert!(issues[0].message.contains("diodes ('detector')"));
    let detector = project
        .definition()
        .elements()
        .iter()
        .find(|(_, element)| element.name() == "detector")
        .map(|(id, _)| id)
        .unwrap();
    project.delete_element(detector).unwrap();

    // On the edge of a time-varying slab, the run fails and says why.
    let varying = material(&mut project, "varying", normal("2 + 0.1 * sin($t)"));
    layers(
        &mut project,
        &[
            ("slab", varying, "50", "60"),
            ("behind", VACUUM, "60", "100"),
        ],
    );
    let error = run_with(&mut project, StopCriterion::Duration { time: "1".into() }).unwrap_err();
    assert!(
        format!("{error:?}").contains("element 'sheet' sits on a node of a time-varying"),
        "{error:?}"
    );
}

#[test]
fn a_switched_capacitance_closes_the_totals_with_its_modulation() {
    // 0.01 pF to 0.5 pF within 10 ps while the pulse crosses it, beside a
    // resistor that drains what it holds afterward.
    let mut project = project("100");
    element(
        &mut project,
        "switch",
        "50",
        rlc(
            Topology::Parallel,
            Some("300"),
            None,
            Some("0.255 + 0.245 * tanh(($t - 0.6) / 0.005)"),
        ),
    );
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    energy_balance(&mut project);
    let results = run_with(&mut project, StopCriterion::Duration { time: "3".into() }).unwrap();
    let totals = fractions(&results).totals;
    assert!(
        totals.modulation.abs() > 0.01 * totals.injected,
        "{totals:?}"
    );
    assert!(totals.absorbed > 0.0, "{totals:?}");
    assert!(totals.residual.abs() < 0.01 * totals.injected, "{totals:?}");
}

fn discrete_port(project: &mut Project, name: &str, z: &str, impedance: Option<f64>) {
    let mut kind = ExcitationKind::discrete_port_z(z);
    if let ExcitationKind::DiscretePort {
        impedance: value, ..
    } = &mut kind
    {
        *value = impedance.map(|value| value.to_string());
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

/// `(frequencies, values, n)` of the run's S-matrix, `values[(k · n + i) · n + j]`.
fn s_values(results: &Results<crate::jobs::results::Array>) -> (Vec<f64>, Vec<Complex>, usize) {
    let matrix = results
        .outputs
        .iter()
        .find_map(|result| match &result.data {
            OutputData::SMatrix(matrix) => Some(matrix),
            _ => None,
        })
        .expect("an S-matrix");
    (
        real(&matrix.frequencies.data).to_vec(),
        complex(&matrix.values.data).to_vec(),
        matrix.values.shape[1],
    )
}

#[test]
fn a_discrete_port_in_a_line_sees_the_two_halves_in_parallel() {
    let eta_0 = super::medium::MU_0 * C_0;
    for resistance in [None, Some(eta_0 / 2.0), Some(300.0)] {
        let r = resistance.unwrap_or(50.0);
        let mut project = project("100");
        discrete_port(&mut project, "feed", "40", resistance);
        s_parameters(&mut project);
        energy_balance(&mut project);
        let results = run(&mut project);
        let (_, values, n) = s_values(&results);
        assert_eq!(n, 1);
        let expected = (eta_0 / 2.0 - r) / (eta_0 / 2.0 + r);
        let worst = values
            .iter()
            .map(|s| (*s - Complex::new(expected, 0.0)).abs())
            .fold(0.0, f64::max);
        assert!(worst < 0.005, "{r} Ω: off by {worst}");

        // What the port does not take back leaves through both faces.
        let balance = fractions(&results);
        assert_eq!(balance.faces.len(), 2);
        for k in (0..balance.frequencies.len()).step_by(100) {
            let out: f64 = balance.faces.iter().map(|(_, row)| row[k]).sum();
            let back = balance.ports[0][k];
            assert!((back - expected * expected).abs() < 0.005, "{back}");
            assert!((out + back - 1.0).abs() < 0.005, "{out} {back}");
        }
        let totals = balance.totals;
        assert!(
            totals.residual.abs() < 0.005 * totals.injected,
            "{totals:?}"
        );
    }
}

#[test]
fn a_discrete_ports_load_lets_s_be_referred_to_a_chip() {
    use crate::data::{
        element::{Circuit, Topology},
        excitation::PortLoad,
    };
    let eta_0 = super::medium::MU_0 * C_0;
    let mut project = project("100");
    let mut kind = ExcitationKind::discrete_port_z("40");
    if let ExcitationKind::DiscretePort { load, .. } = &mut kind {
        *load = Some(PortLoad {
            circuit: Circuit::Rlc {
                topology: Topology::Series,
                resistance: Some("15".into()),
                inductance: None,
                capacitance: Some("1.3".into()),
            },
        });
    }
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "chip".into(),
            signal: None,
            kind,
        })
        .unwrap();
    s_parameters(&mut project);
    let results = run(&mut project);
    let matrix = results
        .outputs
        .iter()
        .find_map(|result| match &result.data {
            OutputData::SMatrix(matrix) => Some(matrix),
            _ => None,
        })
        .expect("an S-matrix");
    let loads = complex(&matrix.load_impedances.as_ref().expect("loads").data);
    let (frequencies, values, _) = s_values(&results);
    // The run itself is referred to the port's 50 Ω; the chip's power
    // waves are (Z − L*)/(Z + L) with Z the line's η₀/2.
    let z = Complex::new(eta_0 / 2.0, 0.0);
    for k in (100..frequencies.len()).step_by(200) {
        let omega = std::f64::consts::TAU * frequencies[k];
        let load = Complex::new(15.0, -1.0 / (omega * 1.3e-12));
        assert!(
            (loads[k] - load).abs() < 1e-9 * load.abs(),
            "{:?}",
            loads[k]
        );
        let referred = crate::jobs::network::power_waves(&values[k..k + 1], &[50.0], &[load])[0];
        let expected = (z - load.conj()) / (z + load);
        assert!(
            (referred - expected).abs() < 0.01,
            "{referred:?} {expected:?}"
        );
    }
}

#[test]
fn two_discrete_ports_follow_their_nodal_equations() {
    // Sheets of R at 30 and 70 mm in an infinite line of η₀: with the line
    // between them as a two-port, Y = [[−j cot θ, j csc θ], [j csc θ,
    // −j cot θ]] / η₀, and the semi-infinite lines outside as η₀ each.
    let eta_0 = super::medium::MU_0 * C_0;
    let r = 100.0;
    let mut project = project("100");
    discrete_port(&mut project, "one", "30", Some(r));
    discrete_port(&mut project, "two", "70", Some(r));
    s_parameters(&mut project);
    let results = run(&mut project);
    let (frequencies, values, n) = s_values(&results);
    assert_eq!(n, 2);
    let one = Complex::new(1.0, 0.0);
    let j = Complex::new(0.0, 1.0);
    let mut worst: f64 = 0.0;
    for (k, &f) in frequencies.iter().enumerate() {
        let theta = 2.0 * PI * f * 40e-3 / C_0;
        let shunt = Complex::new(1.0 / r + 1.0 / eta_0, 0.0);
        let own = shunt - j * (theta.cos() / theta.sin() / eta_0);
        let mutual = j * (1.0 / theta.sin() / eta_0);
        // Drive port 1 with V_s = 1: own V1 + mutual V2 = 1/R,
        // mutual V1 + own V2 = 0.
        let det = own * own - mutual * mutual;
        let drive = Complex::new(1.0 / r, 0.0);
        let v1 = own * drive / det;
        let v2 = Complex::ZERO - mutual * drive / det;
        let s11 = v1 * 2.0 - one;
        let s21 = v2 * 2.0;
        let s = &values[k * 4..k * 4 + 4];
        for (got, want) in [(s[0], s11), (s[3], s11), (s[2], s21), (s[1], s21)] {
            worst = worst.max((got - want).abs());
        }
    }
    assert!(worst < 0.01, "off by {worst}");
}

#[test]
fn discrete_and_waveguide_ports_share_one_s_matrix() {
    let mut project = project("100");
    let slab = material(&mut project, "slab", normal("3"));
    layers(
        &mut project,
        &[("slab", slab, "60", "70"), ("behind", VACUUM, "70", "100")],
    );
    discrete_port(&mut project, "feed", "30", None);
    port(&mut project, "far", Face::ZMax, None);
    s_parameters(&mut project);
    energy_balance(&mut project);
    let results = run(&mut project);
    let (_, values, n) = s_values(&results);
    assert_eq!(n, 2);
    // Reciprocal, each port referred to its own impedance.
    let worst = values
        .chunks(4)
        .map(|s| (s[1] - s[2]).abs())
        .fold(0.0, f64::max);
    assert!(worst < 0.005, "S12 − S21 up to {worst}");
    // Lossless: what the feed sends in leaves through a port or the open
    // face behind it.
    let balance = fractions(&results);
    for k in (0..balance.frequencies.len()).step_by(100) {
        let ports: f64 = balance.ports.iter().map(|row| row[k]).sum();
        let faces: f64 = balance.faces.iter().map(|(_, row)| row[k]).sum();
        assert!((ports + faces - 1.0).abs() < 0.01, "{ports} {faces}");
    }
}

/// The run's energy balance, for the first result that has one.
fn balance_data(
    results: &Results<crate::jobs::results::Array>,
) -> &crate::jobs::results::EnergyBalance<crate::jobs::results::Array> {
    results
        .outputs
        .iter()
        .find_map(|result| match &result.data {
            OutputData::EnergyBalance(balance) => Some(balance),
            _ => None,
        })
        .expect("an energy balance")
}

#[test]
fn a_discrete_port_in_an_empty_line_radiates_all_it_accepts() {
    let eta_0 = super::medium::MU_0 * C_0;
    for r in [eta_0 / 2.0, 50.0] {
        let mut project = project("100");
        discrete_port(&mut project, "feed", "40", Some(r));
        energy_balance(&mut project);
        let results = run(&mut project);
        let balance = balance_data(&results);
        let radiation = real(&balance.radiation_efficiency.as_ref().unwrap().data);
        let total = real(&balance.total_efficiency.as_ref().unwrap().data);
        let gamma = (eta_0 / 2.0 - r) / (eta_0 / 2.0 + r);
        for k in 0..radiation.len() {
            assert!(
                (radiation[k] - 1.0).abs() < 0.005,
                "{r} Ω: {}",
                radiation[k]
            );
            let expected = 1.0 - gamma * gamma;
            assert!((total[k] - expected).abs() < 0.005, "{r} Ω: {}", total[k]);
        }
        let totals = balance.totals.as_ref().unwrap();
        let (radiation, total) = (
            totals.radiation_efficiency.unwrap(),
            totals.total_efficiency.unwrap(),
        );
        assert!((radiation - 1.0).abs() < 0.005, "{totals:?}");
        assert!((total - (1.0 - gamma * gamma)).abs() < 0.01, "{totals:?}");
    }
}

#[test]
fn a_lossy_slab_lowers_the_radiation_efficiency_by_what_it_absorbs() {
    // A waveguide port on z-min, a lossy slab, and an open face behind it:
    // what passes the slab is radiated, |t|², and the port accepts
    // 1 − |S11|².
    let mut project = project("100");
    let lossy = material(
        &mut project,
        "lossy",
        NormalMaterial {
            sigma: "0.3".into(),
            ..normal("3")
        },
    );
    layers(
        &mut project,
        &[("slab", lossy, "40", "50"), ("behind", VACUUM, "50", "100")],
    );
    port(&mut project, "p1", Face::ZMin, None);
    energy_balance(&mut project);
    let stop = StopCriterion::EnergyDecay {
        level_db: "-60".into(),
    };
    let results = run_meshed(&mut project, "45", stop).unwrap();
    let balance = balance_data(&results);
    let frequencies = real(&balance.frequencies.data);
    let radiation = real(&balance.radiation_efficiency.as_ref().unwrap().data);
    let total = real(&balance.total_efficiency.as_ref().unwrap().data);
    let eps = Complex::new(3.0, 0.0);
    let mu = Complex::new(1.0, 0.0);
    let one = Complex::new(1.0, 0.0);
    let mut worst: f64 = 0.0;
    for (k, &f) in frequencies.iter().enumerate().filter(|(_, f)| **f <= 8e9) {
        let w = 2.0 * PI * f;
        let lossy = eps - Complex::new(0.0, 0.3 / (w * super::medium::EPS_0));
        let reflected = (slab_field(f, lossy, mu, 40e-3, 50e-3, 0.0) - one)
            .abs()
            .powi(2);
        let passed = slab_field(f, lossy, mu, 40e-3, 50e-3, 100e-3).abs().powi(2);
        worst = worst
            .max((total[k] - passed).abs())
            .max((radiation[k] - passed / (1.0 - reflected)).abs());
        assert!(radiation[k] < 0.999, "{f}: {}", radiation[k]);
    }
    assert!(worst < 0.01, "off by {worst}");
}

#[test]
fn a_run_between_two_waveguide_ports_radiates_nothing() {
    let mut line = project("100");
    port(&mut line, "p1", Face::ZMin, None);
    port(&mut line, "p2", Face::ZMax, None);
    energy_balance(&mut line);
    let results = run(&mut line);
    let balance = balance_data(&results);
    assert!(
        real(&balance.radiation_efficiency.as_ref().unwrap().data)
            .iter()
            .all(|&value| value == 0.0)
    );
    let totals = balance.totals.as_ref().unwrap();
    assert_eq!(totals.total_efficiency, Some(0.0));

    // A plane wave is no port: it has no efficiencies.
    let mut lit = project("100");
    plane_wave(&mut lit, Direction::PlusZ, Polarization::X);
    energy_balance(&mut lit);
    let results = run(&mut lit);
    let balance = balance_data(&results);
    assert!(balance.radiation_efficiency.is_none());
    assert!(balance.totals.as_ref().unwrap().total_efficiency.is_none());
}

/// A diode sheet along `angle` degrees with a pitch of `pitch` mm and the
/// given SPICE parameters, in A, Ω, pF, V and ns, and T (K), GS (S) and CP
/// (pF); `IBIAS` or `VBIAS` bias it.
fn diode(angle: &str, pitch: &str, parameters: &[(&str, &str)]) -> Circuit<String> {
    let value = |name: &str| {
        parameters
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).to_owned())
    };
    Circuit::Diode(Box::new(Diode {
        angle: angle.into(),
        pitch: pitch.into(),
        saturation_current: value("IS"),
        emission_coefficient: value("N"),
        series_resistance: value("RS"),
        junction_capacitance: value("CJO"),
        junction_potential: value("VJ"),
        grading_coefficient: value("M"),
        depletion_coefficient: value("FC"),
        transit_time: value("TT"),
        breakdown_voltage: value("BV"),
        breakdown_current: value("IBV"),
        temperature: value("T"),
        shunt_conductance: value("GS"),
        parallel_capacitance: value("CP"),
        bias: value("IBIAS")
            .map(DiodeBias::Current)
            .or_else(|| value("VBIAS").map(DiodeBias::Voltage)),
    }))
}

#[test]
fn a_diode_sheet_at_rest_is_its_small_signal_circuit() {
    // A tiny pitch keeps the voltage far below nVt, so the sheet is CP in
    // parallel with RS in series with g₀ = IS/(N·Vt) + GS in parallel with
    // CJO + TT·IS/(N·Vt), per square.
    let eta_0 = super::medium::MU_0 * C_0;
    let k_q = 1.380_649e-23 / 1.602_176_634e-19;
    let spice = [
        ("IS", "5e-5"),
        ("N", "1.2"),
        ("RS", "40"),
        ("CJO", "0.04"),
        ("TT", "0.005"),
    ];
    let extended = [
        spice.as_slice(),
        &[("T", "350"), ("GS", "2e-3"), ("CP", "0.02")],
    ]
    .concat();
    let cases = [
        (spice.as_slice(), 300.15, 0.0, 0.0),
        (extended.as_slice(), 350.0, 2e-3, 0.02e-12),
    ];
    for (parameters, t, gs, cp) in cases {
        let (is, n, rs, cjo, tt) = (5e-5, 1.2, 40.0, 0.04e-12, 5e-12);
        let mut project = project("100");
        element(
            &mut project,
            "detector",
            "50",
            diode("0", "1e-6", parameters),
        );
        port(&mut project, "p1", Face::ZMin, None);
        port(&mut project, "p2", Face::ZMax, None);
        s_parameters(&mut project);
        let results = run(&mut project);
        let (frequencies, matrices) = s_matrix(&results);
        let gd = is / (n * k_q * t);
        let mut worst: f64 = 0.0;
        for (&f, s) in frequencies.iter().zip(&matrices) {
            let w = 2.0 * PI * f;
            let one = Complex::new(1.0, 0.0);
            let junction = one / Complex::new(gd + gs, w * (cjo + tt * gd));
            let y = (one / (junction + Complex::new(rs, 0.0)) + Complex::new(0.0, w * cp)) * eta_0;
            let two = Complex::new(2.0, 0.0);
            let p = Complex::cis(-2.0 * PI * f * 0.05 / C_0);
            let s11 = Complex::ZERO - y / (two + y) * p * p;
            let s21 = two / (two + y) * p * p;
            worst = worst.max((s[0][0] - s11).abs()).max((s[1][0] - s21).abs());
        }
        assert!(
            worst < 0.01,
            "T = {t} K, GS = {gs} S, CP = {cp} F: off by {worst}"
        );
    }
}

/// E along +x at `z` mm over time from a plane wave of `amplitude` V/m
/// through a sheet at 50 mm.
fn transmitted(circuit: Circuit<String>, amplitude: &str, z: &str) -> (f64, Vec<f64>) {
    let mut project = project("100");
    element(&mut project, "sheet", "50", circuit);
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "wave".into(),
            signal: None,
            kind: wave_kind(Direction::PlusZ, Polarization::X, amplitude),
        })
        .unwrap();
    probe(&mut project, ProbeField::E, Component::X, z);
    let results = run(&mut project);
    let (_, step, values) = signal(&results, 0);
    (step, values)
}

#[test]
fn a_driven_diode_sheet_follows_its_circuit_equation() {
    // A sheet in a line sees the incident wave as a source p·E_inc behind
    // η₀/2: with the incident field taken where the transmitted one is
    // probed, V_th = p·E_inc(t) drives the diode through η₀/2, and the
    // probe sees E_inc − η₀ I/(2p). The diode's own model is integrated
    // here with small RK4 steps.
    let eta_0 = super::medium::MU_0 * C_0;
    let pitch = 1e-3;
    let parameters = [
        ("IS", "1e-9"),
        ("N", "1.05"),
        ("RS", "10"),
        ("CJO", "0.05"),
        ("VJ", "0.7"),
        ("M", "0.4"),
        ("TT", "0.01"),
        ("BV", "3"),
        ("IBV", "1e-4"),
    ];
    let model = odezva_fdtd::diode::Diode {
        saturation_current: 1e-9,
        emission_coefficient: 1.05,
        series_resistance: 10.0,
        junction_capacitance: 0.05e-12,
        junction_potential: 0.7,
        grading_coefficient: 0.4,
        transit_time: 10e-12,
        breakdown_voltage: Some(3.0),
        breakdown_current: 1e-4,
        ..odezva_fdtd::diode::Diode::default()
    };
    // The incident field alone, on the same mesh: a sheet of 1 TΩ.
    let (dt, incident) = transmitted(
        rlc(Topology::Parallel, Some("1e12"), None, None),
        "8000",
        "70",
    );
    let (_, through) = transmitted(diode("0", "1", &parameters), "8000", "70");
    let r_total = eta_0 / 2.0 + model.series_resistance;
    let derivative = |v: f64, source: f64| {
        let (id, _) = model.current(v);
        let (_, c) = model.charge(v);
        ((source - v) / r_total - id) / c
    };
    let substeps = 20;
    let h = dt / substeps as f64;
    let mut v = 0.0;
    let mut worst: f64 = 0.0;
    let peak = incident.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    let mut reverse = false;
    let mut forward = false;
    let (mut low, mut high) = (0.0_f64, 0.0_f64);
    for n in 0..incident.len().min(through.len()) - 1 {
        let (a, b) = (pitch * incident[n], pitch * incident[n + 1]);
        let at = |k: f64| a + (b - a) * k / substeps as f64;
        // The probe's E at step n from the junction voltage there.
        let current = (pitch * incident[n] - v) / r_total;
        let expected = incident[n] - eta_0 * current / (2.0 * pitch);
        worst = worst.max((through[n] - expected).abs() / peak);
        reverse |= v < -2.5;
        forward |= v > 0.3;
        low = low.min(v);
        high = high.max(v);
        for k in 0..substeps {
            let k = k as f64;
            let k1 = derivative(v, at(k));
            let k2 = derivative(v + h * k1 / 2.0, at(k + 0.5));
            let k3 = derivative(v + h * k2 / 2.0, at(k + 0.5));
            let k4 = derivative(v + h * k3, at(k + 1.0));
            v += h * (k1 + 2.0 * k2 + 2.0 * k3 + k4) / 6.0;
        }
    }
    assert!(
        reverse && forward,
        "the drive should reach breakdown and forward bias: {low} to {high} V, off by {worst}"
    );
    assert!(worst < 0.02, "off by {worst} of the peak");
}

#[test]
fn a_cst_diode_sheet_follows_its_circuit_equation() {
    // CST's diode: R in series with an ideal junction, a blocking
    // conductance GS, and C across both, here at 350 K. The incident wave
    // drives it as V_th = p·E_inc behind η₀/2; the terminal voltage u then
    // follows CP du/dt = (V_th − u)/(η₀/2) − I(u), where I(u) = (u − v)/R
    // = Id(v) fixes the junction voltage v, and the probe sees E = u/p.
    let eta_0 = super::medium::MU_0 * C_0;
    let pitch = 1e-3;
    let parameters = [
        ("IS", "1e-9"),
        ("RS", "10"),
        ("T", "350"),
        ("GS", "1e-4"),
        ("CP", "0.05"),
    ];
    let model = odezva_fdtd::diode::Diode {
        saturation_current: 1e-9,
        series_resistance: 10.0,
        temperature: 350.0,
        shunt_conductance: 1e-4,
        ..odezva_fdtd::diode::Diode::default()
    };
    let cp = 0.05e-12;
    let (dt, incident) = transmitted(
        rlc(Topology::Parallel, Some("1e12"), None, None),
        "8000",
        "70",
    );
    let (_, through) = transmitted(diode("0", "1", &parameters), "8000", "70");
    let branch = |u: f64| {
        // (u − v)/R − Id(v) falls with v: bisect for its root.
        let (mut lo, mut hi) = (-1e3, 1e3);
        for _ in 0..200 {
            let v = (lo + hi) / 2.0;
            if (u - v) / model.series_resistance > model.current(v).0 {
                lo = v;
            } else {
                hi = v;
            }
        }
        let v = (lo + hi) / 2.0;
        ((u - v) / model.series_resistance, v)
    };
    let derivative = |u: f64, source: f64| ((source - u) / (eta_0 / 2.0) - branch(u).0) / cp;
    let substeps = 20;
    let h = dt / substeps as f64;
    let mut u = 0.0;
    let mut worst: f64 = 0.0;
    let peak = incident.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    let (mut low, mut high) = (0.0_f64, 0.0_f64);
    for n in 0..incident.len().min(through.len()) - 1 {
        let (a, b) = (pitch * incident[n], pitch * incident[n + 1]);
        let at = |k: f64| a + (b - a) * k / substeps as f64;
        worst = worst.max((through[n] - u / pitch).abs() / peak);
        let v = branch(u).1;
        low = low.min(v);
        high = high.max(v);
        for k in 0..substeps {
            let k = k as f64;
            let k1 = derivative(u, at(k));
            let k2 = derivative(u + h * k1 / 2.0, at(k + 0.5));
            let k3 = derivative(u + h * k2 / 2.0, at(k + 0.5));
            let k4 = derivative(u + h * k3, at(k + 1.0));
            u += h * (k1 + 2.0 * k2 + 2.0 * k3 + k4) / 6.0;
        }
    }
    assert!(
        low < -2.0 && high > 0.3,
        "the drive should block and conduct: {low} to {high} V, off by {worst}"
    );
    assert!(worst < 0.02, "off by {worst} of the peak");
}

#[test]
fn a_diode_sheet_closes_its_energy_books() {
    let mut project = project("100");
    element(
        &mut project,
        "rectifier",
        "50",
        diode(
            "180",
            "1",
            &[
                ("IS", "1e-9"),
                ("RS", "5"),
                ("CJO", "0.05"),
                ("BV", "3"),
                ("TT", "0.01"),
                ("T", "320"),
                ("GS", "1e-4"),
                ("CP", "0.03"),
            ],
        ),
    );
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "wave".into(),
            signal: None,
            kind: wave_kind(Direction::PlusZ, Polarization::X, "4000"),
        })
        .unwrap();
    energy_balance(&mut project);
    let results = run(&mut project);
    let OutputData::EnergyBalance(balance) = &results.outputs[0].data else {
        panic!("an energy balance expected");
    };
    let totals = balance.totals.as_ref().unwrap();
    assert!(totals.absorbed > 0.01 * totals.injected, "{totals:?}");
    assert!(
        totals.modulation.abs() < 1e-3 * totals.injected,
        "a diode gives no energy: {totals:?}"
    );
    assert!(totals.residual.abs() < 1e-3 * totals.injected, "{totals:?}");

    // A modulated CP gives the field energy, and the books still close.
    let mut pumped = self::project("100");
    element(
        &mut pumped,
        "pumped",
        "50",
        diode(
            "0",
            "1",
            &[
                ("IS", "1e-9"),
                ("RS", "5"),
                ("CP", "0.5 * (1 + 0.8 * sin(18.85 * $t))"),
            ],
        ),
    );
    pumped
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "wave".into(),
            signal: None,
            kind: wave_kind(Direction::PlusZ, Polarization::X, "4000"),
        })
        .unwrap();
    energy_balance(&mut pumped);
    let results = run_with(&mut pumped, StopCriterion::Duration { time: "2".into() }).unwrap();
    let OutputData::EnergyBalance(balance) = &results.outputs[0].data else {
        panic!("an energy balance expected");
    };
    let totals = balance.totals.as_ref().unwrap();
    assert!(
        totals.modulation.abs() > 1e-3 * totals.injected,
        "{totals:?}"
    );
    assert!(totals.residual.abs() < 1e-3 * totals.injected, "{totals:?}");
}

#[test]
fn a_diode_across_the_field_is_not_there_and_one_at_an_angle_is_refused() {
    let across = diode("90", "1", &[("IS", "1e-6"), ("CJO", "0.1")]);
    let (_, through) = transmitted(across, "4000", "70");
    let (_, empty) = transmitted(
        rlc(Topology::Parallel, Some("1e12"), None, None),
        "4000",
        "70",
    );
    let worst = through
        .iter()
        .zip(&empty)
        .fold(0.0_f64, |m, (a, b)| m.max((a - b).abs()));
    assert!(worst < 1e-6, "{worst}");

    let mut project = project("100");
    element(&mut project, "tilted", "50", diode("30", "1", &[]));
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    let error = run_with(
        &mut project,
        StopCriterion::EnergyDecay {
            level_db: "-60".into(),
        },
    )
    .unwrap_err();
    assert!(format!("{error:?}").contains("30.0°"), "{error:?}");
}

#[test]
fn a_biased_diode_is_its_small_signal_circuit_at_the_bias_point() {
    // Between two waveguide ports, a diode sheet biased to a current or a
    // voltage is its small-signal admittance per square at that operating
    // point: RS in series with g ∥ C there. A 10 µm pitch keeps the ports'
    // waves small enough that the diode's mixing products stay below the
    // tolerance at the band's edges.
    let eta_0 = super::medium::MU_0 * C_0;
    let model = odezva_fdtd::diode::Diode {
        saturation_current: 1e-9,
        series_resistance: 20.0,
        junction_capacitance: 0.04e-12,
        transit_time: 2e-12,
        breakdown_voltage: Some(5.0),
        ..odezva_fdtd::diode::Diode::default()
    };
    let biases = [
        ("VBIAS", "-3", DiodeBias::Voltage(-3.0)),
        ("IBIAS", "2e-5", DiodeBias::Current(2e-5)),
        ("IBIAS", "2e-4", DiodeBias::Current(2e-4)),
        ("IBIAS", "-1e-6", DiodeBias::Current(-1e-6)),
    ];
    for (key, text, bias) in biases {
        let mut project = project("100");
        port(&mut project, "p1", Face::ZMin, None);
        port(&mut project, "p2", Face::ZMax, None);
        element(
            &mut project,
            "varactor",
            "50",
            diode(
                "0",
                "0.01",
                &[
                    ("IS", "1e-9"),
                    ("RS", "20"),
                    ("CJO", "0.04"),
                    ("TT", "0.002"),
                    ("BV", "5"),
                    (key, text),
                ],
            ),
        );
        s_parameters(&mut project);
        let results = run(&mut project);
        let at = model.operating_point(bias).unwrap();
        let (_, g) = model.current(at);
        let (_, c) = model.charge(at);
        let (frequencies, matrices) = s_matrix(&results);
        let mut worst: f64 = 0.0;
        for (&f, s) in frequencies.iter().zip(&matrices) {
            let w = 2.0 * PI * f;
            let one = Complex::new(1.0, 0.0);
            let y = one / (Complex::new(20.0, 0.0) + one / Complex::new(g, w * c)) * eta_0;
            let two = Complex::new(2.0, 0.0);
            let p = Complex::cis(-2.0 * PI * f * 0.05 / C_0);
            let s11 = Complex::ZERO - y / (two + y) * p * p;
            let s21 = two / (two + y) * p * p;
            worst = worst.max((s[0][0] - s11).abs()).max((s[1][0] - s21).abs());
        }
        assert!(worst < 0.01, "{bias:?}, junction at {at} V: off by {worst}");
    }
}

#[test]
fn a_biased_diode_closes_its_books_and_needs_constant_parameters() {
    let mut project = project("100");
    element(
        &mut project,
        "detector",
        "50",
        diode(
            "0",
            "1",
            &[
                ("IS", "1e-9"),
                ("CJO", "0.05"),
                ("RS", "10"),
                ("IBIAS", "5e-5"),
            ],
        ),
    );
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "wave".into(),
            signal: None,
            kind: wave_kind(Direction::PlusZ, Polarization::X, "2000"),
        })
        .unwrap();
    energy_balance(&mut project);
    let results = run(&mut project);
    let OutputData::EnergyBalance(balance) = &results.outputs[0].data else {
        panic!("an energy balance expected");
    };
    let totals = balance.totals.as_ref().unwrap();
    assert!(totals.absorbed > 0.0, "{totals:?}");
    assert!(
        totals.modulation.abs() < 1e-3 * totals.injected,
        "{totals:?}"
    );
    assert!(totals.residual.abs() < 1e-3 * totals.injected, "{totals:?}");

    // A time-varying parameter would move the operating point.
    let mut project = project_with_switching_diode();
    let error = run_with(&mut project, StopCriterion::Duration { time: "1".into() }).unwrap_err();
    assert!(
        format!("{error:?}").contains("a biased diode's parameters must be constant"),
        "{error:?}"
    );
}

fn project_with_switching_diode() -> Project {
    let mut project = project("100");
    element(
        &mut project,
        "switching",
        "50",
        diode(
            "0",
            "1",
            &[("IS", "1e-9 * (1 + 0.5 * sin($t))"), ("VBIAS", "0.3")],
        ),
    );
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    project
}

fn source(project: &mut Project, name: &str, kind: ExcitationKind<String>) -> ExcitationId {
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: name.into(),
            signal: None,
            kind,
        })
        .unwrap()
}

/// A run of `excitations` only, to a decay of 60 dB.
fn run_only(
    project: &mut Project,
    excitations: Vec<ExcitationId>,
) -> Result<Results<crate::jobs::results::Array>, JobError> {
    let setup = project
        .create_setup(SetupInput {
            name: format!("only {}", project.revision()),
            setup: SolverSetup {
                excitations: Some(excitations),
                ..SolverSetup::new("fdtd_1d")
                    .with("cells_per_wavelength", "30")
                    .with("min_cell_size", "0.01")
                    .with_choice("stop", "energy_decay")
                    .with("level_db", "-60")
            },
        })
        .unwrap();
    let spec = JobSpec::new(project, setup, None).unwrap();
    let _ = Job::queued(&spec).unwrap();
    run_job(&spec, &Fdtd1d, &mut RunContext::detached())
}

/// The worst difference between probe `index` and `peak` times the
/// project's Gaussian delayed by `delay`, over the peak.
fn off_by(
    results: &Results<crate::jobs::results::Array>,
    index: usize,
    peak: f64,
    delay: f64,
) -> f64 {
    let mut expected = gaussian();
    let (start, step, values) = signal(results, index);
    values
        .iter()
        .enumerate()
        .map(|(n, value)| (value - peak * expected(start + n as f64 * step - delay)).abs())
        .fold(0.0, f64::max)
        / peak
}

#[test]
fn ideal_sources_drive_both_halves_of_the_line() {
    // A sheet of sources at 40 mm, pitch 1 mm. A voltage source of 1 V
    // holds E = V/p there; a current source of 1 mA drives J = −I/p into
    // the two halves in parallel, so E = (I/p) η₀/2. Both waves leave
    // along ±z, and all they deliver leaves through the faces.
    let eta_0 = super::medium::MU_0 * C_0;
    for (kind, peak) in [
        (ExcitationKind::voltage_source_z("40", "1", "1"), 1e3),
        (
            ExcitationKind::current_source_z("40", "0.001", "1"),
            eta_0 / 2.0,
        ),
    ] {
        let mut project = project("100");
        source(&mut project, "source", kind);
        probe(&mut project, ProbeField::E, Component::X, "10");
        probe(&mut project, ProbeField::E, Component::X, "80");
        energy_balance(&mut project);
        let results = run(&mut project);
        for (index, distance) in [(0, 30e-3), (1, 40e-3)] {
            let error = off_by(&results, index, peak, distance / C_0);
            assert!(
                error < 0.01,
                "{peak}: E {distance} m away is off by {error}"
            );
        }

        // The faces read E²/η₀ while the source's V I is the grid's own
        // power: they part with the mesh's dispersion, 0.56 % at 10 GHz
        // and 0.24 % at twice the density.
        let balance = fractions(&results);
        assert!(balance.ports.is_empty());
        for k in (0..balance.frequencies.len()).step_by(50) {
            let out: f64 = balance.faces.iter().map(|(_, row)| row[k]).sum();
            assert!((out - 1.0).abs() < 0.01, "{peak}: {out}");
        }
        // Per unit signal: V/p = peak delivers peak² · 2/η₀ / 2.
        let incident = real(&balance_data(&results).incident.data)[0];
        let expected = peak * peak / eta_0;
        assert!(
            (incident / expected - 1.0).abs() < 0.005,
            "{incident} {expected}"
        );
        let totals = balance.totals;
        assert!(totals.injected > 0.0, "{totals:?}");
        assert!(
            totals.residual.abs() < 0.005 * totals.injected,
            "{totals:?}"
        );
        assert!(totals.radiation_efficiency.is_none());
    }
}

#[test]
fn an_idle_voltage_source_shorts_its_polarization_and_a_current_source_is_open() {
    // A plane wave along x meets a source sheet at 50 mm that does not
    // drive: a voltage source along x reflects it all, one along y and a
    // current source let it pass.
    let cases = [
        (ExcitationKind::voltage_source_z("50", "1", "1"), None, 0.0),
        (
            ExcitationKind::voltage_source_z("50", "1", "1"),
            Some("90"),
            1.0,
        ),
        (ExcitationKind::current_source_z("50", "1", "1"), None, 1.0),
    ];
    for (mut kind, angle, transmitted) in cases {
        if let (
            ExcitationKind::VoltageSource { polarization, .. }
            | ExcitationKind::CurrentSource { polarization, .. },
            Some(angle),
        ) = (&mut kind, angle)
        {
            polarization.angle = angle.into();
        }
        let mut project = project("100");
        let wave = source(
            &mut project,
            "wave",
            wave_kind(Direction::PlusZ, Polarization::X, "1"),
        );
        source(&mut project, "source", kind);
        probe(&mut project, ProbeField::E, Component::X, "80");
        let results = run_only(&mut project, vec![wave]).unwrap();
        let (_, _, values) = signal(&results, 0);
        let peak = values
            .iter()
            .fold(0.0, |peak: f64, value| peak.max(value.abs()));
        assert!((peak - transmitted).abs() < 0.01, "{angle:?}: {peak}");
    }
}

#[test]
fn a_source_at_an_angle_to_the_run_fails_it() {
    let mut project = project("100");
    let wave = source(
        &mut project,
        "wave",
        wave_kind(Direction::PlusZ, Polarization::X, "1"),
    );
    let mut kind = ExcitationKind::voltage_source_z("50", "1", "1");
    if let ExcitationKind::VoltageSource { polarization, .. } = &mut kind {
        polarization.angle = "30".into();
    }
    source(&mut project, "tilted", kind);
    let error = run_only(&mut project, vec![wave]).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("voltage source 'tilted' is at 30.0°"),
        "{error}"
    );
}

#[test]
fn a_voltage_source_drives_a_resistor_beside_it() {
    // A voltage source at 40 mm holds its node; a resistor sheet of η₀/2
    // at 60 mm absorbs half of what reaches it and reflects (η₀/2 ∥ η₀
    // against η₀) a third back, which the source reflects again. The books
    // close, and the absorber's row is what the resistor took.
    let eta_0 = super::medium::MU_0 * C_0;
    let mut project = project("100");
    source(
        &mut project,
        "source",
        ExcitationKind::voltage_source_z("40", "1", "1"),
    );
    element(
        &mut project,
        "screen",
        "60",
        Circuit::resistor(&(eta_0 / 2.0).to_string()),
    );
    energy_balance(&mut project);
    let results = run(&mut project);
    let balance = balance_data(&results);
    let elements = real(&balance.elements.as_ref().unwrap().data);
    assert!(elements.iter().all(|&value| value > 0.0));
    let residual = real(&balance.residual.data);
    let incident = real(&balance.incident.data);
    for (residual, incident) in residual.iter().zip(incident) {
        assert!(residual.abs() < 0.01 * incident, "{residual} {incident}");
    }
    let totals = balance.totals.as_ref().unwrap();
    assert!(
        totals.residual.abs() < 0.005 * totals.injected,
        "{totals:?}"
    );
}

/// A run of `setup`'s settings for the test mesh, with `drives` together.
fn run_together(
    project: &mut Project,
    drives: &[(ExcitationId, usize, &str, &str)],
) -> Result<Results<crate::jobs::results::Array>, JobError> {
    let setup = project
        .create_setup(SetupInput {
            name: format!("together {}", project.revision()),
            setup: SolverSetup::new("fdtd_1d")
                .with("cells_per_wavelength", "30")
                .with("min_cell_size", "0.01")
                .with_choice("stop", "energy_decay")
                .with("level_db", "-80")
                .with_drives(drives),
        })
        .unwrap();
    let spec = JobSpec::new(project, setup, None).unwrap();
    let _ = Job::queued(&spec).unwrap();
    run_job(&spec, &Fdtd1d, &mut RunContext::detached())
}

#[test]
fn a_simultaneous_run_gives_no_s_parameters() {
    let (p1, p2) = (ExcitationId(0), ExcitationId(1));
    let mut project = two_ports_around_a_slab(Polarization::X);
    s_parameters(&mut project);
    let results = run_together(&mut project, &[(p1, 0, "1", "0"), (p2, 0, "1", "0")]).unwrap();
    assert!(
        !results
            .outputs
            .iter()
            .any(|result| matches!(result.data, OutputData::SMatrix(_)))
    );
    probe_spectrum(&results, None);
}

#[test]
fn a_drives_phase_shifts_it_as_the_delay_it_stands_for() {
    // 90° at 5 GHz is a quarter of 0.2 ns, and −270° the same turn.
    let (p1, p2) = (ExcitationId(0), ExcitationId(1));
    let mut project = two_ports_around_a_slab(Polarization::X);
    let delayed = run_together(&mut project, &[(p1, 0, "1", "0"), (p2, 0, "1", "0.05")]).unwrap();
    let (_, expected) = probe_spectrum(&delayed, None);
    for phase in ["90", "-270"] {
        let mut setup = SolverSetup::new("fdtd_1d")
            .with("cells_per_wavelength", "30")
            .with("min_cell_size", "0.01")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-80")
            .with_drives(&[(p1, 0, "1", "0"), (p2, 0, "1", "0")]);
        let simultaneous = setup.simultaneous.as_mut().unwrap();
        simultaneous.drives[1].phase = Some(phase.into());
        simultaneous.phase_frequency = Some("5".into());
        let id = project
            .create_setup(SetupInput {
                name: format!("phase {phase}"),
                setup,
            })
            .unwrap();
        let spec = JobSpec::new(&project, id, None).unwrap();
        let _ = Job::queued(&spec).unwrap();
        let results = run_job(&spec, &Fdtd1d, &mut RunContext::detached()).unwrap();
        let (_, phased) = probe_spectrum(&results, None);
        let peak = expected.iter().map(|value| value.abs()).fold(0.0, f64::max);
        let worst = expected
            .iter()
            .zip(&phased)
            .map(|(a, b)| (*a - *b).abs())
            .fold(0.0, f64::max);
        assert!(worst < 1e-9 * peak, "{phase}°: off by {worst} of {peak}");
    }
}

/// The spectrum of the probe result for `terminal`.
fn probe_spectrum(
    results: &Results<crate::jobs::results::Array>,
    terminal: Option<crate::data::excitation::Terminal>,
) -> (Vec<f64>, Vec<Complex>) {
    let signal = results
        .outputs
        .iter()
        .filter(|result| result.terminal == terminal)
        .find_map(|result| match &result.data {
            OutputData::TimeSignal(signal) => signal.spectrum.as_ref(),
            _ => None,
        })
        .expect("a probe spectrum");
    (
        real(&signal.frequencies.data).to_vec(),
        complex(&signal.values.data).to_vec(),
    )
}

/// Two waveguide ports around a slab, and a probe inside it.
fn two_ports_around_a_slab(second: Polarization) -> Project {
    let mut project = project("100");
    let slab = material(&mut project, "slab", normal("3"));
    layers(
        &mut project,
        &[("slab", slab, "40", "60"), ("behind", VACUUM, "60", "100")],
    );
    port(&mut project, "p1", Face::ZMin, None);
    polarized_port(&mut project, "p2", Face::ZMax, second, None);
    probe(&mut project, ProbeField::E, Component::X, "50");
    project
}

/// The spectra of every probe, in the order they were made.
fn probe_spectra(results: &Results<crate::jobs::results::Array>) -> Vec<(Vec<f64>, Vec<Complex>)> {
    results
        .outputs
        .iter()
        .filter_map(|result| match &result.data {
            OutputData::TimeSignal(signal) => signal.spectrum.as_ref(),
            _ => None,
        })
        .map(|spectrum| {
            (
                real(&spectrum.frequencies.data).to_vec(),
                complex(&spectrum.values.data).to_vec(),
            )
        })
        .collect()
}

#[test]
fn a_circular_wave_has_its_minor_axis_a_quarter_period_late_at_its_reference() {
    let mut project = project("100");
    let mut kind = wave_kind(Direction::PlusZ, Polarization::X, "1");
    if let ExcitationKind::PlaneWave {
        ellipticity,
        reference_frequency,
        ..
    } = &mut kind
    {
        *ellipticity = Some("1".into());
        *reference_frequency = Some("5".into());
    }
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "wave".into(),
            signal: None,
            kind,
        })
        .unwrap();
    probe(&mut project, ProbeField::E, Component::X, "50");
    probe(&mut project, ProbeField::E, Component::Y, "50");
    energy_balance(&mut project);
    let results = run(&mut project);
    let spectra = probe_spectra(&results);
    let (frequencies, x) = &spectra[0];
    let (_, y) = &spectra[1];
    // Right-handed about +z: y lags x by 90° · f / f_ref.
    for (k, &frequency) in frequencies.iter().enumerate() {
        if !(1e9..=10e9).contains(&frequency) {
            continue;
        }
        let ratio = y[k] / x[k];
        let phase = -FRAC_PI_2 * frequency / 5e9;
        let expected = Complex::new(phase.cos(), phase.sin());
        assert!(
            (ratio - expected).abs() < 0.01,
            "at {frequency} Hz: {ratio:?} for {expected:?}"
        );
    }
    // Both axes bring power in, and it all leaves through the far face.
    let balance = fractions(&results);
    for (k, &frequency) in balance.frequencies.iter().enumerate() {
        if !(1e9..=10e9).contains(&frequency) {
            continue;
        }
        let out: f64 = balance.faces.iter().map(|(_, row)| row[k]).sum();
        assert!((out - 1.0).abs() < 0.01, "at {frequency} Hz: {out}");
    }
    assert_eq!(balance.faces.len(), 2, "one row per face");
}

/// The x and y probe spectra behind a slab of `kind` in vacuum, lit by a
/// wave at `psi` degrees.
fn behind_a_slab(kind: NormalMaterial<String>, psi: &str) -> (Vec<Complex>, Vec<Complex>) {
    let mut project = project("100");
    let slab = material(&mut project, "slab", kind);
    layers(
        &mut project,
        &[("slab", slab, "40", "60"), ("behind", VACUUM, "60", "100")],
    );
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "wave".into(),
            signal: None,
            kind: ExcitationKind::plane_wave_z(true, psi, "1"),
        })
        .unwrap();
    probe(&mut project, ProbeField::E, Component::X, "80");
    probe(&mut project, ProbeField::E, Component::Y, "80");
    // One duration for all, so runs at any angle compare.
    let results = run_with(&mut project, StopCriterion::Duration { time: "5".into() }).unwrap();
    let spectra = probe_spectra(&results);
    (spectra[0].1.clone(), spectra[1].1.clone())
}

fn worst_gap(a: &[Complex], b: &[Complex]) -> f64 {
    let peak = b.iter().map(|value| value.abs()).fold(0.0, f64::max);
    a.iter()
        .zip(b)
        .map(|(a, b)| (*a - *b).abs())
        .fold(0.0, f64::max)
        / peak
}

#[test]
fn each_axis_of_an_anisotropic_slab_sees_its_own_values() {
    use crate::data::material::{Anisotropy, AxisProperties};
    let axis = |epsilon_r: Option<&str>, mu_r: Option<&str>, sigma: Option<&str>| AxisProperties {
        epsilon_r: epsilon_r.map(Into::into),
        mu_r: mu_r.map(Into::into),
        sigma: sigma.map(Into::into),
        sigma_m: None,
    };
    // E along x sees ε_xx, σ_xx and μ_yy; E along y sees ε_yy, σ_yy and
    // μ_xx.
    let crystal = NormalMaterial {
        anisotropy: Some(Anisotropy {
            x: axis(Some("4"), Some("1.5"), None),
            y: axis(None, Some("2"), Some("0.05")),
            z: axis(Some("9"), None, None),
        }),
        ..normal("2")
    };
    for (polarization, eps, mu) in [
        (Polarization::X, Complex::new(4.0, 0.0), 2.0),
        // ε_r − jσ/(ωε₀) at the frequency, below.
        (Polarization::Y, Complex::new(2.0, 0.0), 1.5),
    ] {
        let mut project = project("100");
        let slab = material(&mut project, "crystal", crystal.clone());
        layers(
            &mut project,
            &[("slab", slab, "40", "50"), ("behind", VACUUM, "50", "100")],
        );
        let lossy = matches!(polarization, Polarization::Y);
        let errors = slab_errors_along(&mut project, polarization, |frequency, z| {
            let loss = if lossy {
                0.05 / (2.0 * PI * frequency * super::medium::EPS_0)
            } else {
                0.0
            };
            let eps = eps - Complex::new(0.0, loss);
            Some(slab_field(
                frequency,
                eps,
                Complex::new(mu, 0.0),
                40e-3,
                50e-3,
                z,
            ))
        });
        assert!(
            errors.iter().all(|error| *error < 0.01),
            "{polarization:?}: off by {errors:?} at 3, 5 and 8 GHz"
        );
    }

    // At 45° the two axes superpose exactly.
    let (along_x, _) = behind_a_slab(crystal.clone(), "0");
    let (_, along_y) = behind_a_slab(crystal.clone(), "90");
    let (x, y) = behind_a_slab(crystal, "45");
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let scaled =
        |values: &[Complex]| -> Vec<Complex> { values.iter().map(|value| *value * half).collect() };
    assert!(worst_gap(&x, &scaled(&along_x)) < 1e-9);
    assert!(worst_gap(&y, &scaled(&along_y)) < 1e-9);
}

#[test]
fn an_anisotropic_slab_at_45_degrees_balances_its_two_axes() {
    use crate::data::material::{Anisotropy, AxisProperties};
    let axis = |epsilon_r: Option<&str>, sigma: Option<&str>| AxisProperties {
        epsilon_r: epsilon_r.map(Into::into),
        mu_r: None,
        sigma: sigma.map(Into::into),
        sigma_m: None,
    };
    let mut project = project("100");
    let slab = material(
        &mut project,
        "crystal",
        NormalMaterial {
            anisotropy: Some(Anisotropy {
                x: axis(None, Some("0.5")),
                y: axis(Some("4"), None),
                z: axis(None, None),
            }),
            ..normal("2")
        },
    );
    layers(
        &mut project,
        &[("slab", slab, "40", "50"), ("behind", VACUUM, "50", "100")],
    );
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "wave".into(),
            signal: None,
            kind: ExcitationKind::plane_wave_z(true, "45", "1"),
        })
        .unwrap();
    energy_balance(&mut project);
    let results = run_meshed(
        &mut project,
        "40",
        StopCriterion::EnergyDecay {
            level_db: "-60".into(),
        },
    )
    .unwrap();
    let balance = fractions(&results);
    let faces: Vec<Face> = balance.faces.iter().map(|(face, _)| *face).collect();
    assert_eq!(faces, [Face::ZMin, Face::ZMax], "one row per face");
    for (k, &frequency) in balance.frequencies.iter().enumerate().step_by(100) {
        let w = 2.0 * PI * frequency;
        let one = Complex::new(1.0, 0.0);
        // Half the power along each axis.
        let mut expected = [0.0; 3];
        for eps in [
            Complex::new(2.0, -0.5 / (w * super::medium::EPS_0)),
            Complex::new(4.0, 0.0),
        ] {
            let field = |z| slab_field(frequency, eps, one, 40e-3, 50e-3, z);
            let reflected = (field(0.0) - one).abs().powi(2);
            let transmitted = field(100e-3).abs().powi(2);
            for (sum, value) in
                expected
                    .iter_mut()
                    .zip([reflected, transmitted, 1.0 - reflected - transmitted])
            {
                *sum += value / 2.0;
            }
        }
        let measured = [
            balance.faces[0].1[k],
            balance.faces[1].1[k],
            balance.materials[0].1[k],
        ];
        for (what, measured, expected) in ["reflected", "transmitted", "absorbed"]
            .into_iter()
            .zip(measured)
            .zip(expected)
            .map(|((what, measured), expected)| (what, measured, expected))
        {
            assert!(
                (measured - expected).abs() < 0.01,
                "at {frequency} Hz: {what} {measured}, analytic {expected}"
            );
        }
        assert!(balance.residual[k].abs() < 0.01);
    }
}

#[test]
fn an_anisotropic_material_at_an_open_face_is_refused() {
    use crate::data::material::{Anisotropy, AxisProperties};
    let mut project = project("100");
    let crystal = material(
        &mut project,
        "crystal",
        NormalMaterial {
            anisotropy: Some(Anisotropy {
                x: AxisProperties {
                    epsilon_r: Some("3".into()),
                    mu_r: None,
                    sigma: None,
                    sigma_m: None,
                },
                y: AxisProperties {
                    epsilon_r: None,
                    mu_r: None,
                    sigma: None,
                    sigma_m: None,
                },
                z: AxisProperties {
                    epsilon_r: None,
                    mu_r: None,
                    sigma: None,
                    sigma_m: None,
                },
            }),
            ..normal("2")
        },
    );
    project
        .update_object(
            crate::data::node::NodeId(0),
            crate::data::object::ObjectPatch {
                material: Some(crystal),
                ..Default::default()
            },
        )
        .unwrap();
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    let error = run_with(&mut project, StopCriterion::Duration { time: "1".into() }).unwrap_err();
    let JobError::Solver(SolverError::Failed(message)) = error else {
        panic!("a solver failure expected: {error}");
    };
    assert!(
        message.starts_with("material 'crystal' is anisotropic"),
        "{message}"
    );
}

#[test]
fn drives_together_superpose_in_a_linear_structure() {
    use crate::data::excitation::Terminal;
    let (p1, p2) = (ExcitationId(0), ExcitationId(1));
    let mut project = two_ports_around_a_slab(Polarization::X);
    energy_balance(&mut project);
    let alone = run_with(
        &mut project,
        StopCriterion::EnergyDecay {
            level_db: "-80".into(),
        },
    )
    .unwrap();
    let (frequencies, one) = probe_spectrum(&alone, Some(Terminal::new(p1, 0)));
    let (_, two) = probe_spectrum(&alone, Some(Terminal::new(p2, 0)));

    // p2 at half the amplitude and 0.2 ns later.
    let together = run_together(&mut project, &[(p1, 0, "1", "0"), (p2, 0, "0.5", "0.2")]).unwrap();
    let (_, both) = probe_spectrum(&together, None);
    let peak = both.iter().map(|value| value.abs()).fold(0.0, f64::max);
    let worst = frequencies
        .iter()
        .zip(one.iter().zip(&two))
        .zip(&both)
        .map(|((&f, (&one, &two)), &both)| {
            let shift = Complex::cis(-2.0 * PI * f * 0.2e-9);
            (both - one - two * shift * 0.5).abs()
        })
        .fold(0.0, f64::max);
    assert!(worst < 1e-3 * peak, "off by {worst} of {peak}");

    // Each port brings in ½|a|², so ½ (1 + 0.25) W/m², and the lossless
    // structure gives it all to the ports and faces.
    let balance = balance_data(&together);
    for &incident in real(&balance.incident.data) {
        assert!((incident - 0.625).abs() < 1e-3, "{incident}");
    }
    let residual = real(&balance.residual.data);
    let worst = residual.iter().map(|value| value.abs()).fold(0.0, f64::max);
    assert!(worst < 0.01 * 0.625, "residual up to {worst}");
    let totals = balance.totals.as_ref().unwrap();
    assert!(
        totals.residual.abs() < 0.005 * totals.injected,
        "{totals:?}"
    );
    assert!(totals.total_efficiency.is_some(), "{totals:?}");
    // Results of the whole run, and no S-matrix.
    assert!(
        together
            .outputs
            .iter()
            .all(|result| result.terminal.is_none())
    );
    assert!(
        !together
            .outputs
            .iter()
            .any(|result| matches!(result.data, OutputData::SMatrix(_)))
    );
}

#[test]
fn drives_together_at_crossed_polarizations_superpose() {
    let (p1, p2) = (ExcitationId(0), ExcitationId(1));
    // Crossed ports drive the two axes: the x probe sees p1 alone, and the
    // balance closes over both.
    let mut project = two_ports_around_a_slab(Polarization::Y);
    energy_balance(&mut project);
    let crossed = run_together(&mut project, &[(p1, 0, "1", "0"), (p2, 0, "1", "0")]).unwrap();
    let alone = run_together(&mut project, &[(p1, 0, "1", "0")]).unwrap();
    let (_, crossed_x) = probe_spectrum(&crossed, None);
    let (_, alone_x) = probe_spectrum(&alone, None);
    let worst = crossed_x
        .iter()
        .zip(&alone_x)
        .map(|(a, b)| (*a - *b).abs())
        .fold(0.0, f64::max);
    let peak = alone_x.iter().map(|value| value.abs()).fold(0.0, f64::max);
    assert!(worst < 1e-9 * peak, "off by {worst} of {peak}");
    let totals = fractions(&crossed).totals;
    assert!(totals.residual.abs() < 0.01 * totals.injected, "{totals:?}");

    // A mode at 180° drives like one at 0° of the opposite amplitude.
    let spectrum = |angle: &str, amplitude: &str| {
        let mut project = two_ports_around_a_slab(Polarization::X);
        let mut kind = ExcitationKind::port_with_angles(Face::ZMax, &[angle]);
        if let ExcitationKind::WaveguidePort { modes, .. } = &mut kind {
            project
                .update_excitation(
                    p2,
                    ExcitationPatch {
                        kind: Some(ExcitationKind::WaveguidePort {
                            direction: None,
                            region: None,
                            face: Face::ZMax,
                            modes: modes.clone(),
                            reference_impedance: None,
                            reference_plane: None,
                        }),
                        ..Default::default()
                    },
                )
                .unwrap();
        }
        let results =
            run_together(&mut project, &[(p1, 0, "1", "0"), (p2, 0, amplitude, "0")]).unwrap();
        probe_spectrum(&results, None).1
    };
    let flipped = spectrum("180", "1");
    let negative = spectrum("0", "-1");
    let worst = flipped
        .iter()
        .zip(&negative)
        .map(|(a, b)| (*a - *b).abs())
        .fold(0.0, f64::max);
    assert!(worst < 1e-9, "off by {worst}");
}

#[test]
fn a_diode_driven_together_is_not_the_sum_of_its_runs() {
    use crate::data::excitation::Terminal;
    // Two strong waves meet at a diode sheet: together they drive it
    // further into conduction than either alone, so the field is not the
    // sum of the two runs, as it is without the diode.
    let together_against_sum = |with_diode: bool| {
        let mut project = project("100");
        if with_diode {
            element(&mut project, "diode", "50", diode("0", "1", &[]));
        }
        let forward = source(
            &mut project,
            "forward",
            wave_kind(Direction::PlusZ, Polarization::X, "600"),
        );
        let backward = source(
            &mut project,
            "backward",
            wave_kind(Direction::MinusZ, Polarization::X, "600"),
        );
        probe(&mut project, ProbeField::E, Component::X, "50");
        let alone = run(&mut project);
        let (_, one) = probe_spectrum(&alone, Some(Terminal::new(forward, 0)));
        let (_, two) = probe_spectrum(&alone, Some(Terminal::new(backward, 0)));
        let together = run_together(
            &mut project,
            &[(forward, 0, "1", "0"), (backward, 0, "1", "0")],
        )
        .unwrap();
        let (_, both) = probe_spectrum(&together, None);
        let peak = both.iter().map(|value| value.abs()).fold(0.0, f64::max);
        let worst = one
            .iter()
            .zip(&two)
            .zip(&both)
            .map(|((&one, &two), &both)| (both - one - two).abs())
            .fold(0.0, f64::max);
        worst / peak
    };
    let linear = together_against_sum(false);
    let nonlinear = together_against_sum(true);
    assert!(linear < 1e-3, "{linear}");
    assert!(nonlinear > 0.05, "{nonlinear}");
}

#[test]
fn ideal_sources_driven_together_close_the_balance() {
    // A voltage source and a current source in an empty line: each
    // delivers into the line and into the other, and what both deliver
    // leaves through the faces.
    let mut project = project("100");
    let voltage = source(
        &mut project,
        "voltage",
        ExcitationKind::voltage_source_z("30", "1", "1"),
    );
    let current = source(
        &mut project,
        "current",
        ExcitationKind::current_source_z("70", "0.005", "1"),
    );
    energy_balance(&mut project);
    let results = run_together(
        &mut project,
        &[(voltage, 0, "1", "0"), (current, 0, "1", "0.1")],
    )
    .unwrap();
    let balance = balance_data(&results);
    let incident = real(&balance.incident.data);
    let residual = real(&balance.residual.data);
    for (residual, incident) in residual.iter().zip(incident) {
        assert!(residual.abs() < 0.01 * incident, "{residual} {incident}");
    }
    let totals = balance.totals.as_ref().unwrap();
    assert!(
        totals.residual.abs() < 0.005 * totals.injected,
        "{totals:?}"
    );
}

/// The active S-parameters of a joint run.
fn active_data(
    results: &Results<crate::jobs::results::Array>,
) -> &crate::jobs::results::ActiveSParameters<crate::jobs::results::Array> {
    results
        .outputs
        .iter()
        .find_map(|result| match &result.data {
            OutputData::ActiveSParameters(active) => Some(active),
            _ => None,
        })
        .expect("active S-parameters")
}

#[test]
fn active_s_parameters_combine_the_s_matrix() {
    use crate::data::excitation::Terminal;
    let (p1, p2) = (ExcitationId(0), ExcitationId(1));
    let mut project = two_ports_around_a_slab(Polarization::X);
    s_parameters(&mut project);
    let alone = run_with(
        &mut project,
        StopCriterion::EnergyDecay {
            level_db: "-80".into(),
        },
    )
    .unwrap();
    let OutputData::SMatrix(matrix) = &alone
        .outputs
        .iter()
        .find(|output| matches!(output.data, OutputData::SMatrix(_)))
        .unwrap()
        .data
    else {
        unreachable!()
    };
    let s = complex(&matrix.values.data);
    let frequencies = real(&matrix.frequencies.data);

    // p2 at −0.5, 0.2 ns later: a₂/a₁ = −0.5 e^(−jωτ).
    let together =
        run_together(&mut project, &[(p1, 0, "1", "0"), (p2, 0, "-0.5", "0.2")]).unwrap();
    let active = active_data(&together);
    assert_eq!(
        active.terminals,
        [Terminal::new(p1, 0), Terminal::new(p2, 0)]
    );
    let values = complex(&active.values.data);
    let impedances = complex(&active.impedances.data);
    let one = Complex::new(1.0, 0.0);
    let mut worst: f64 = 0.0;
    for (k, &f) in frequencies.iter().enumerate() {
        let a = [one, Complex::cis(-2.0 * PI * f * 0.2e-9) * -0.5];
        let at = |i: usize, j: usize| s[(k * 2 + i) * 2 + j];
        for i in 0..2 {
            let expected = (at(i, 0) * a[0] + at(i, 1) * a[1]) / a[i];
            worst = worst.max((values[k * 2 + i] - expected).abs());
            // Z = Z_ref (1 + S) / (1 − S), the line's own impedance here.
            let z = Complex::new(active.reference_impedances[i], 0.0);
            let from_z = (impedances[k * 2 + i] - z) / (impedances[k * 2 + i] + z);
            assert!((from_z - values[k * 2 + i]).abs() < 1e-9, "{k} {i}");
        }
    }
    assert!(worst < 2e-3, "off by {worst}");
}

#[test]
fn active_s_parameters_follow_the_reference_impedance() {
    use crate::data::excitation::Terminal;
    let (p1, p2) = (ExcitationId(0), ExcitationId(1));
    let together = |reference: Option<f64>| {
        let mut project = project("100");
        let slab = material(&mut project, "slab", normal("3"));
        layers(
            &mut project,
            &[("slab", slab, "40", "60"), ("behind", VACUUM, "60", "100")],
        );
        port(&mut project, "p1", Face::ZMin, reference);
        port(&mut project, "p2", Face::ZMax, None);
        s_parameters(&mut project);
        let results =
            run_together(&mut project, &[(p1, 0, "1", "0"), (p2, 0, "1", "0.1")]).unwrap();
        let active = active_data(&results).clone();
        assert_eq!(active.terminals[0], Terminal::new(p1, 0));
        active
    };
    let own = together(None);
    let fifty = together(Some(50.0));
    assert_eq!(fifty.reference_impedances[0], 50.0);
    // The impedance p1 sees does not depend on what S is referred to.
    let (z_own, z_fifty) = (
        complex(&own.impedances.data),
        complex(&fifty.impedances.data),
    );
    let values = complex(&fifty.values.data);
    let r = Complex::new(50.0, 0.0);
    for k in (0..z_own.len()).step_by(2) {
        assert!((z_own[k] - z_fifty[k]).abs() < 1e-6 * z_own[k].abs(), "{k}");
        let expected = (z_fifty[k] - r) / (z_fifty[k] + r);
        assert!((values[k] - expected).abs() < 1e-9, "{k}");
    }
}

#[test]
fn f_parameters_are_the_port_waves_over_the_reference_signal() {
    use crate::data::excitation::Terminal;
    let (p1, p2) = (ExcitationId(0), ExcitationId(1));
    let mut project = two_ports_around_a_slab(Polarization::X);
    s_parameters(&mut project);
    let alone = run_with(
        &mut project,
        StopCriterion::EnergyDecay {
            level_db: "-80".into(),
        },
    )
    .unwrap();
    let OutputData::SMatrix(matrix) = &alone
        .outputs
        .iter()
        .find(|output| matches!(output.data, OutputData::SMatrix(_)))
        .unwrap()
        .data
    else {
        unreachable!()
    };
    let s = complex(&matrix.values.data);
    let frequencies = real(&matrix.frequencies.data);
    let at = |k: usize, i: usize, j: usize| s[(k * 2 + i) * 2 + j];
    let one = Complex::new(1.0, 0.0);

    // p1 alone, at amplitude 2: p2 is listed but not driven.
    let results = run_together(&mut project, &[(p1, 0, "2", "0")]).unwrap();
    let ports = active_data(&results);
    assert_eq!(
        ports.terminals,
        [Terminal::new(p1, 0), Terminal::new(p2, 0)]
    );
    assert_eq!(ports.driven, [0]);
    let (incident, outgoing) = (complex(&ports.incident.data), complex(&ports.outgoing.data));
    let values = complex(&ports.values.data);
    let mut worst: f64 = 0.0;
    for k in 0..frequencies.len() {
        worst = worst
            .max((incident[k * 2] - one * 2.0).abs())
            .max(incident[k * 2 + 1].abs())
            .max((outgoing[k * 2] - at(k, 0, 0) * 2.0).abs())
            .max((outgoing[k * 2 + 1] - at(k, 1, 0) * 2.0).abs())
            .max((values[k] - at(k, 0, 0)).abs());
    }
    assert!(worst < 4e-3, "off by {worst}");

    // Both, p2 at −0.5 and 0.2 ns later: b = S a.
    let results = run_together(&mut project, &[(p1, 0, "1", "0"), (p2, 0, "-0.5", "0.2")]).unwrap();
    let ports = active_data(&results);
    assert_eq!(ports.driven, [0, 1]);
    let (incident, outgoing) = (complex(&ports.incident.data), complex(&ports.outgoing.data));
    let mut worst: f64 = 0.0;
    for (k, &f) in frequencies.iter().enumerate() {
        let a = [one, Complex::cis(-2.0 * PI * f * 0.2e-9) * -0.5];
        for i in 0..2 {
            worst = worst
                .max((incident[k * 2 + i] - a[i]).abs())
                .max((outgoing[k * 2 + i] - (at(k, i, 0) * a[0] + at(k, i, 1) * a[1])).abs());
        }
    }
    assert!(worst < 2e-3, "off by {worst}");
}

/// A run of every terminal alone, with the spec it ran.
fn run_alone(project: &mut Project) -> (JobSpec, Results<crate::jobs::results::Array>) {
    let setup = project
        .create_setup(SetupInput {
            name: format!("alone {}", project.revision()),
            setup: SolverSetup::new("fdtd_1d")
                .with("cells_per_wavelength", "30")
                .with("min_cell_size", "0.01")
                .with_choice("stop", "energy_decay")
                .with("level_db", "-80"),
        })
        .unwrap();
    let spec = JobSpec::new(project, setup, None).unwrap();
    let results = run_job(&spec, &Fdtd1d, &mut RunContext::detached()).unwrap();
    (spec, results)
}

fn combination(drives: &[(ExcitationId, &str, &str)]) -> crate::jobs::Combination {
    crate::jobs::Combination {
        source: crate::jobs::JobId::random(),
        drives: drives
            .iter()
            .map(
                |&(excitation, amplitude, delay)| crate::data::setup::Drive {
                    excitation,
                    copy: None,
                    mode: 0,
                    amplitude: Some(amplitude.into()),
                    delay: Some(delay.into()),
                    phase: None,
                },
            )
            .collect(),
        reference_signal: None,
        phase_frequency: None,
    }
}

#[test]
fn combining_runs_matches_solving_them_together() {
    use crate::jobs::combine::combine;
    let (p1, p2) = (ExcitationId(0), ExcitationId(1));
    let mut project = two_ports_around_a_slab(Polarization::X);
    // p2 on a pulse of its own, so the spectra need the signals' ratio.
    let ricker = project
        .create_signal(SignalInput {
            name: "ricker".into(),
            kind: SignalKind::Ricker { peak: "4.5".into() },
        })
        .unwrap();
    project
        .update_excitation(
            p2,
            ExcitationPatch {
                signal: Some(ricker),
                ..Default::default()
            },
        )
        .unwrap();
    // Both ways of de-embedding must agree too.
    reference_plane(&mut project, p1, Face::ZMin, "-25");
    s_parameters(&mut project);
    port_signals(&mut project, Some(("0", "12")));
    monitor(&mut project, MonitorField::E, "5");
    monitor(&mut project, MonitorField::PowerFlow, "5");
    energy_balance(&mut project);
    let (spec, alone) = run_alone(&mut project);
    let drives = [(p1, "1", "0"), (p2, "-0.5", "0.2")];
    let combined = combine(
        &spec,
        &combination(&drives),
        alone,
        &mut RunContext::detached(),
    )
    .unwrap();
    let together =
        run_together(&mut project, &[(p1, 0, "1", "0"), (p2, 0, "-0.5", "0.2")]).unwrap();

    let close = |what: &str, a: &[Complex], b: &[Complex], tolerance: f64| {
        let peak = b.iter().map(|value| value.abs()).fold(0.0, f64::max);
        let worst = a
            .iter()
            .zip(b)
            .map(|(a, b)| (*a - *b).abs())
            .fold(0.0, f64::max);
        assert_eq!(a.len(), b.len(), "{what}");
        assert!(worst < tolerance * peak, "{what}: off by {worst} of {peak}");
    };
    let (_, combined_probe) = probe_spectrum(&combined, None);
    let (_, joint_probe) = probe_spectrum(&together, None);
    close("probe spectrum", &combined_probe, &joint_probe, 2e-3);

    let series = |results: &Results<crate::jobs::results::Array>| {
        results
            .outputs
            .iter()
            .find_map(|result| match &result.data {
                OutputData::TimeSignal(signal) => Some(real(&signal.values.data).to_vec()),
                _ => None,
            })
            .unwrap()
    };
    let (a, b) = (series(&combined), series(&together));
    let peak = b.iter().map(|value| value.abs()).fold(0.0, f64::max);
    let worst = a
        .iter()
        .zip(&b)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f64::max);
    assert!(worst < 0.02 * peak, "probe series off by {worst} of {peak}");

    let snapshot = |results: &Results<crate::jobs::results::Array>| {
        results
            .outputs
            .iter()
            .find_map(|result| match &result.data {
                OutputData::FieldSnapshot(snapshot) if snapshot.x.unit == "V/m" => {
                    Some(complex(&snapshot.x.data).to_vec())
                }
                _ => None,
            })
            .unwrap()
    };
    close(
        "E monitor",
        &snapshot(&combined),
        &snapshot(&together),
        2e-3,
    );

    let (c, t) = (active_data(&combined), active_data(&together));
    assert_eq!(c.terminals, t.terminals);
    assert_eq!(c.driven, t.driven);
    close(
        "incident F",
        complex(&c.incident.data),
        complex(&t.incident.data),
        2e-3,
    );
    close(
        "outgoing F",
        complex(&c.outgoing.data),
        complex(&t.outgoing.data),
        3e-3,
    );

    let (c, t) = (port_data(&combined, None), port_data(&together, None));
    close(
        "absolute outgoing",
        complex(&c.outgoing_spectrum.data),
        complex(&t.outgoing_spectrum.data),
        3e-3,
    );
    close(
        "absolute incident",
        complex(&c.incident_spectrum.data),
        complex(&t.incident_spectrum.data),
        3e-3,
    );

    // Power flow and the balance are quadratic; they are left out, saying so.
    assert_eq!(combined.warnings.len(), 2, "{:?}", combined.warnings);
    assert!(combined.warnings.iter().any(|w| w.contains("quadratic")));
    assert!(
        combined
            .outputs
            .iter()
            .all(|result| result.terminal.is_none())
    );
}

#[test]
fn only_linear_runs_of_solved_terminals_combine() {
    let (p1, p2) = (ExcitationId(0), ExcitationId(1));
    let mut project = two_ports_around_a_slab(Polarization::X);
    let setup = project
        .create_setup(SetupInput {
            name: "p1 only".into(),
            setup: SolverSetup {
                excitations: Some(vec![p1]),
                ..SolverSetup::new("fdtd_1d")
            },
        })
        .unwrap();
    let spec = JobSpec::new(&project, setup, None).unwrap();
    let issues = |spec: &JobSpec, drives: &[(ExcitationId, &str, &str)]| match spec
        .combination_model(&combination(drives))
    {
        Ok(_) => Vec::new(),
        Err(crate::jobs::SubmitError::NotRunnable { issues }) => issues
            .into_iter()
            .map(|issue| (issue.field.unwrap_or_default(), issue.message))
            .collect(),
        Err(error) => panic!("{error}"),
    };
    assert!(issues(&spec, &[(p1, "2", "0.1")]).is_empty());
    let found = issues(&spec, &[(p1, "1", "-1"), (p2, "1", "0")]);
    assert_eq!(found[0].0, "drives[0].delay", "{found:?}");
    assert_eq!(found[1].0, "drives[1]", "{found:?}");
    assert!(found[1].1.contains("did not solve"), "{found:?}");

    // A diode makes the structure nonlinear.
    element(&mut project, "diode", "50", diode("0", "1", &[]));
    let setup = project
        .create_setup(SetupInput {
            name: "with diode".into(),
            setup: SolverSetup::new("fdtd_1d"),
        })
        .unwrap();
    let spec = JobSpec::new(&project, setup, None).unwrap();
    let found = issues(&spec, &[(p1, "1", "0")]);
    assert!(
        found
            .iter()
            .any(|(_, message)| message.contains("is a diode")),
        "{found:?}"
    );
}

/// Makes `port` an x-polarized port on `face` with its reference plane
/// `distance` mm out from the face.
fn reference_plane(project: &mut Project, port: ExcitationId, face: Face, distance: &str) {
    let mut kind = ExcitationKind::port_with_angles(face, &[Polarization::X.mode_angle()]);
    if let ExcitationKind::WaveguidePort {
        reference_plane, ..
    } = &mut kind
    {
        *reference_plane = Some(distance.into());
    }
    project
        .update_excitation(
            port,
            ExcitationPatch {
                kind: Some(kind),
                ..Default::default()
            },
        )
        .unwrap();
}

/// A 20 mm slab `before` mm after the first port and `after` mm before
/// the second, in vacuum.
fn slab_between_ports(before: f64, after: f64) -> Project {
    let end = before + 20.0 + after;
    let mut project = project(&end.to_string());
    let slab = material(&mut project, "slab", normal("3"));
    layers(
        &mut project,
        &[
            (
                "slab",
                slab,
                &before.to_string(),
                &(before + 20.0).to_string(),
            ),
            (
                "behind",
                VACUUM,
                &(before + 20.0).to_string(),
                &end.to_string(),
            ),
        ],
    );
    port(&mut project, "p1", Face::ZMin, None);
    port(&mut project, "p2", Face::ZMax, None);
    s_parameters(&mut project);
    project
}

#[test]
fn reference_planes_move_the_s_parameters_along_the_lines() {
    let (p1, p2) = (ExcitationId(0), ExcitationId(1));
    let stop = || StopCriterion::EnergyDecay {
        level_db: "-80".into(),
    };
    let s_of = |project: &mut Project| s_matrix(&run_meshed(project, "60", stop()).unwrap());
    let worst = |a: &[[[Complex; 2]; 2]], b: &[[[Complex; 2]; 2]]| {
        a.iter()
            .zip(b)
            .flat_map(|(a, b)| (0..4).map(move |n| (a[n / 2][n % 2] - b[n / 2][n % 2]).abs()))
            .fold(0.0, f64::max)
    };

    // 40 mm and 30 mm of line moved inward leave 10 mm on either side.
    let mut long = slab_between_ports(40.0, 30.0);
    let (frequencies, plain) = s_of(&mut long);
    reference_plane(&mut long, p1, Face::ZMin, "-30");
    reference_plane(&mut long, p2, Face::ZMax, "-20");
    let (_, inward) = s_of(&mut long);
    let mut short = slab_between_ports(10.0, 10.0);
    let (_, near) = s_of(&mut short);
    let error = worst(&inward, &near);
    assert!(error < 2e-3, "inward planes off by {error}");

    // Moving the short one's planes out gives the long one back.
    reference_plane(&mut short, p1, Face::ZMin, "30");
    reference_plane(&mut short, p2, Face::ZMax, "20");
    let (_, outward) = s_of(&mut short);
    let error = worst(&outward, &plain);
    assert!(error < 2e-3, "outward planes off by {error}");

    // Only the phases turn: each |Sᵢⱼ| stays, and S₂₁ = S₁₂ still.
    for ((s, t), f) in inward.iter().zip(&plain).zip(&frequencies) {
        for n in 0..4 {
            let (a, b) = (s[n / 2][n % 2], t[n / 2][n % 2]);
            assert!((a.abs() - b.abs()).abs() < 1e-12, "|S| changed at {f} Hz");
        }
        assert!((s[1][0] - s[0][1]).abs() < 1e-3, "{f} Hz");
    }
}

#[test]
fn a_resistive_sheet_between_reference_planes_has_its_resistance_as_z() {
    // A 200 Ω sheet halfway along 100 mm, both reference planes moved onto
    // it: the Z-matrix of a shunt resistance is R in every entry, and Y is
    // singular.
    let (p1, p2) = (ExcitationId(0), ExcitationId(1));
    let mut project = project("100");
    element(
        &mut project,
        "sheet",
        "50",
        rlc(Topology::Parallel, Some("200"), None, None),
    );
    port(&mut project, "p1", Face::ZMin, None);
    port(&mut project, "p2", Face::ZMax, None);
    reference_plane(&mut project, p1, Face::ZMin, "-50");
    reference_plane(&mut project, p2, Face::ZMax, "-50");
    s_parameters(&mut project);
    let results = run_meshed(
        &mut project,
        "60",
        StopCriterion::EnergyDecay {
            level_db: "-80".into(),
        },
    )
    .unwrap();
    let OutputData::SMatrix(matrix) = &results
        .outputs
        .iter()
        .find(|output| matches!(output.data, OutputData::SMatrix(_)))
        .expect("an S-matrix")
        .data
    else {
        unreachable!()
    };
    let z = convert(
        complex(&matrix.values.data),
        &matrix.reference_impedances,
        NetworkParameters::Z,
        None,
    );
    let worst = z
        .iter()
        .map(|z| (*z - Complex::new(200.0, 0.0)).abs() / 200.0)
        .fold(0.0, f64::max);
    assert!(worst < 2e-3, "Z off by {:.3} %", 100.0 * worst);
}

/// Port signals of every port over `band` (GHz), or the frequencies of
/// interest.
fn port_signals(project: &mut Project, band: Option<(&str, &str)>) {
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: "port signals".into(),
            kind: OutputKind::PortSignals {
                ports: None,
                band: band.map(|(start, end)| Band {
                    start: start.into(),
                    end: end.into(),
                }),
            },
        })
        .unwrap();
}

/// The port signals result of the run of `terminal`, or of the joint run.
fn port_data(
    results: &Results<crate::jobs::results::Array>,
    terminal: Option<crate::data::excitation::Terminal>,
) -> &crate::jobs::results::PortSignals<crate::jobs::results::Array> {
    results
        .outputs
        .iter()
        .find_map(|result| match &result.data {
            OutputData::PortSignals(data) if result.terminal == terminal => Some(data),
            _ => None,
        })
        .expect("port signals")
}

/// Column `i` of a `[rows, n]` array.
fn column<T: Copy>(values: &[T], n: usize, i: usize) -> Vec<T> {
    values.iter().skip(i).step_by(n).copied().collect()
}

#[test]
fn port_signals_follow_a_wave_down_an_empty_line() {
    use crate::data::excitation::Terminal;
    let mut project = project("100");
    port(&mut project, "p1", Face::ZMin, None);
    port(&mut project, "p2", Face::ZMax, None);
    port_signals(&mut project, None);
    let results = run_meshed(
        &mut project,
        "60",
        StopCriterion::EnergyDecay {
            level_db: "-80".into(),
        },
    )
    .unwrap();
    let data = port_data(&results, Some(Terminal::new(ExcitationId(0), 0)));
    assert_eq!(data.incident.unit, "√(W/m²)");
    assert_eq!(data.incident_spectrum.unit, "√(W/m²)·s");
    let (a, b) = (real(&data.incident.data), real(&data.outgoing.data));
    let (a1, a2, b1, b2) = (
        column(a, 2, 0),
        column(a, 2, 1),
        column(b, 2, 0),
        column(b, 2, 1),
    );
    let peak = a1.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    // A unit wave: 1 √(W/m²) at the signal's peak.
    assert!((peak - 1.0).abs() < 1e-3, "peak {peak}");
    assert!(a2.iter().all(|&value| value == 0.0));
    assert!(b1.iter().all(|value| value.abs() < 1e-3 * peak));
    let top = |values: &[f64]| {
        let (index, value) = values
            .iter()
            .enumerate()
            .fold((0, 0.0_f64), |best, (n, &x)| {
                if x.abs() > best.1.abs() { (n, x) } else { best }
            });
        (index as f64 * data.step, value)
    };
    let ((t1, p1), (t2, p2)) = (top(&a1), top(&b2));
    assert!(
        ((t2 - t1) * C_0 / 0.1 - 1.0).abs() < 0.01,
        "delay {}",
        t2 - t1
    );
    assert!((p2 / p1 - 1.0).abs() < 0.01, "{p2} after {p1}");

    // B₂ = A₁ e^{−j2πfL/c}, absolute.
    let frequencies = real(&data.frequencies.data);
    let (sa, sb) = (
        complex(&data.incident_spectrum.data),
        complex(&data.outgoing_spectrum.data),
    );
    let largest = column(sa, 2, 0).iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    for (k, &f) in frequencies.iter().enumerate() {
        let expected = sa[2 * k] * Complex::cis(-2.0 * PI * f * 0.1 / C_0);
        let error = (sb[2 * k + 1] - expected).abs() / largest;
        assert!(error < 0.02, "{f} Hz: off by {error}");
    }
}

#[test]
fn the_energy_spectra_hold_each_wave_s_energy() {
    use crate::data::excitation::Terminal;
    let mut project = project("100");
    let slab = material(&mut project, "slab", normal("4"));
    layers(
        &mut project,
        &[("slab", slab, "40", "60"), ("after", VACUUM, "60", "100")],
    );
    port(&mut project, "p1", Face::ZMin, None);
    port(&mut project, "p2", Face::ZMax, None);
    // The 1–10 GHz pulse has nothing left above 20 GHz.
    port_signals(&mut project, Some(("0", "20")));
    let results = run_meshed(
        &mut project,
        "60",
        StopCriterion::EnergyDecay {
            level_db: "-80".into(),
        },
    )
    .unwrap();
    let data = port_data(&results, Some(Terminal::new(ExcitationId(0), 0)));
    let frequencies = real(&data.frequencies.data);
    let df = frequencies[1] - frequencies[0];
    let densities = [
        (&data.incident, data.incident_energy.as_ref().unwrap()),
        (&data.outgoing, data.outgoing_energy.as_ref().unwrap()),
    ];
    for (waves, density) in densities {
        assert_eq!(density.unit, "J/(m²·Hz)");
        let density = real(&density.data);
        for i in 0..2 {
            let in_time: f64 = column(real(&waves.data), 2, i)
                .iter()
                .map(|x| x * x * data.step)
                .sum();
            let spectrum = column(density, 2, i);
            // The trapezoid rule over the band.
            let in_frequency = spectrum.iter().sum::<f64>() * df
                - (spectrum[0] + spectrum[spectrum.len() - 1]) * df / 2.0;
            assert!(
                (in_frequency - in_time).abs() <= 0.01 * in_time,
                "{in_frequency} against {in_time}"
            );
        }
    }
}

#[test]
fn port_signals_against_a_reference_impedance_give_the_port_voltage() {
    let mut project = project("100");
    let slab = material(&mut project, "slab", normal("4"));
    layers(
        &mut project,
        &[("slab", slab, "40", "60"), ("behind", VACUUM, "60", "100")],
    );
    port(&mut project, "p1", Face::ZMin, Some(50.0));
    port(&mut project, "p2", Face::ZMax, None);
    port_signals(&mut project, Some(("1", "10")));
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: "at p1".into(),
            kind: OutputKind::FieldProbe {
                field: ProbeField::E,
                component: Component::X,
                position: Point::z("0".into()),
                band: Some(Band {
                    start: "1".into(),
                    end: "10".into(),
                }),
                conversion: None,
            },
        })
        .unwrap();
    let results = run(&mut project);
    let terminal = crate::data::excitation::Terminal::new(ExcitationId(0), 0);
    let data = port_data(&results, Some(terminal));
    assert_eq!(data.reference_impedances[0], 50.0);
    let probe = results
        .outputs
        .iter()
        .find_map(|result| match &result.data {
            OutputData::TimeSignal(signal) if result.terminal == Some(terminal) => {
                signal.band.as_ref()
            }
            _ => None,
        })
        .unwrap();
    // V = √R (a + b), as E in 1D.
    let (a, b) = (
        complex(&data.incident_spectrum.data),
        complex(&data.outgoing_spectrum.data),
    );
    let e = complex(&probe.values.data);
    let peak = e.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    let worst = e
        .iter()
        .enumerate()
        .map(|(k, &e)| ((a[2 * k] + b[2 * k]) * 50f64.sqrt() - e).abs())
        .fold(0.0, f64::max);
    assert!(worst < 2e-3 * peak, "V off by {worst} of {peak}");
    // Against 50 Ω the 377 Ω line itself reflects (η − R)/(η + R) ≈ 77 %
    // of the wave, more than the slab does.
    let largest = |values: Vec<f64>| values.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    let a1 = largest(column(real(&data.incident.data), 2, 0));
    let b1 = largest(column(real(&data.outgoing.data), 2, 0));
    assert!(b1 > 0.6 * a1, "b₁ {b1} against a₁ {a1}");
}

/// Port 1's TDR profile with a Gaussian pulse from 0 to 10 GHz on every
/// excitation: `(times relative to the step's half height (s), Z (Ω))`.
fn tdr(project: &mut Project) -> (Vec<f64>, Vec<f64>) {
    let pulse = project
        .create_signal(SignalInput {
            name: "step".into(),
            kind: SignalKind::GaussianPulse {
                max_frequency: "10".into(),
            },
        })
        .unwrap();
    for id in project.excitations().into_iter().map(|e| e.id) {
        project
            .update_excitation(
                id,
                ExcitationPatch {
                    signal: Some(pulse),
                    ..Default::default()
                },
            )
            .unwrap();
    }
    port_signals(project, None);
    let results = run_meshed(
        project,
        "40",
        StopCriterion::EnergyDecay {
            level_db: "-60".into(),
        },
    )
    .unwrap();
    let data = port_data(
        &results,
        Some(crate::data::excitation::Terminal::new(ExcitationId(0), 0)),
    );
    let n = data.terminals.len();
    let profile = column(
        real(&data.tdr_impedance.as_ref().expect("a profile").data),
        n,
        0,
    );
    let a = column(real(&data.incident.data), n, 0);
    let total: f64 = a.iter().sum();
    let mut sum = 0.0;
    let half = a
        .iter()
        .position(|&value| {
            sum += value;
            sum >= total / 2.0
        })
        .unwrap();
    let times = (0..profile.len())
        .map(|t| (t as f64 - half as f64) * data.step)
        .collect();
    (times, profile)
}

/// The profile at `time` (ns after the step's half height).
fn tdr_at(profile: &(Vec<f64>, Vec<f64>), time: f64) -> f64 {
    let index = profile
        .0
        .iter()
        .position(|&t| t >= time * 1e-9)
        .unwrap_or_else(|| {
            panic!(
                "{time} ns is after the run's end, {:e} s",
                profile.0.last().unwrap()
            )
        });
    profile.1[index]
}

#[test]
fn tdr_shows_a_slab_as_a_lower_impedance_for_its_round_trip() {
    // ε_r = 4 from 50 to 100 mm of a 200 mm line: η₀/2 from the round trip
    // to its front face (0.33 ns) to the one to its back face (1 ns).
    let eta_0 = super::medium::MU_0 * C_0;
    let mut project = project("200");
    let slab = material(&mut project, "slab", normal("4"));
    layers(
        &mut project,
        &[
            ("slab", slab, "50", "100"),
            ("behind", VACUUM, "100", "200"),
        ],
    );
    port(&mut project, "p1", Face::ZMin, None);
    port(&mut project, "p2", Face::ZMax, None);
    let profile = tdr(&mut project);
    // Late, the reflections inside the slab are still dying out.
    let cases = [
        (0.15, eta_0, 1e-4),
        (0.65, eta_0 / 2.0, 1e-4),
        (2.0, eta_0, 0.02),
    ];
    for (time, expected, tolerance) in cases {
        let z = tdr_at(&profile, time);
        assert!(
            (z / expected - 1.0).abs() < tolerance,
            "{z} Ω at {time} ns, not {expected}"
        );
    }
}

#[test]
fn tdr_settles_at_a_sheet_in_parallel_with_the_line_behind_it() {
    let eta_0 = super::medium::MU_0 * C_0;
    let mut project = project("200");
    element(
        &mut project,
        "sheet",
        "50",
        rlc(Topology::Parallel, Some("200"), None, None),
    );
    port(&mut project, "p1", Face::ZMin, None);
    port(&mut project, "p2", Face::ZMax, None);
    let profile = tdr(&mut project);
    // The round trip to the sheet takes 0.33 ns.
    let expected = 200.0 * eta_0 / (200.0 + eta_0);
    assert!((tdr_at(&profile, 0.15) / eta_0 - 1.0).abs() < 1e-4);
    let z = tdr_at(&profile, 0.6);
    assert!((z / expected - 1.0).abs() < 1e-4, "{z} Ω, not {expected}");
}

#[test]
fn tdr_shows_the_line_whatever_the_reference_impedance() {
    let eta_0 = super::medium::MU_0 * C_0;
    let mut project = project("200");
    port(&mut project, "p1", Face::ZMin, Some(50.0));
    port(&mut project, "p2", Face::ZMax, None);
    let profile = tdr(&mut project);
    for time in [0.1, 0.3, 0.6] {
        let z = tdr_at(&profile, time);
        assert!((z / eta_0 - 1.0).abs() < 1e-4, "{z} Ω at {time} ns");
    }
}

#[test]
fn a_pulse_without_dc_has_no_tdr() {
    let mut project = project("100");
    port(&mut project, "p1", Face::ZMin, None);
    port(&mut project, "p2", Face::ZMax, None);
    port_signals(&mut project, None);
    let results = run(&mut project);
    let data = port_data(
        &results,
        Some(crate::data::excitation::Terminal::new(ExcitationId(0), 0)),
    );
    assert!(data.tdr_impedance.is_none());
}

#[test]
fn a_fabry_perot_slab_rings_at_its_modes_with_their_q() {
    // ε_r = 100 (n = 10), 10 mm thick: fₘ = m c / (2 n d) ≈ m · 1.5 GHz,
    // and every mode decays as the round trip's r² = ((n − 1)/(n + 1))²:
    // α = −c ln(r²) / (2 n d).
    let (n, d): (f64, f64) = (10.0, 0.01);
    let mut project = project("60");
    let slab = material(&mut project, "slab", normal("100"));
    layers(
        &mut project,
        &[("slab", slab, "25", "35"), ("behind", VACUUM, "35", "60")],
    );
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    probe(&mut project, ProbeField::E, Component::X, "27");
    let results = run_meshed(
        &mut project,
        "60",
        StopCriterion::EnergyDecay {
            level_db: "-80".into(),
        },
    )
    .unwrap();
    let OutputData::TimeSignal(signal) = &results.outputs[0].data else {
        panic!("a time signal");
    };
    let fit = crate::jobs::resonances::fit_time_signal(
        real(&signal.values.data),
        signal.start,
        signal.step,
        crate::jobs::resonances::Span {
            start: 1e9,
            end: 10e9,
        },
        2e-9,
    )
    .unwrap();
    let r = (n - 1.0) / (n + 1.0);
    let alpha = -C_0 * (r * r).ln() / (2.0 * n * d);
    assert!(fit.residual.unwrap() < 1e-3, "residual {:?}", fit.residual);
    // Six modes from 1 to 10 GHz, and nothing else.
    assert_eq!(fit.resonances.len(), 6, "{:#?}", fit.resonances);
    for (m, mode) in (1..).zip(&fit.resonances) {
        let f = m as f64 * C_0 / (2.0 * n * d);
        let q = PI * f / alpha;
        // The mesh's dispersion lowers the higher modes a little.
        assert!(
            (mode.frequency / f - 1.0).abs() < 1e-4,
            "{mode:?} not {f} Hz"
        );
        assert!((mode.q / q - 1.0).abs() < 1e-4, "{mode:?} not Q {q}");
    }
}

/// A Fabry–Pérot slab of ε_r = 100 between two ports, with a probe in it.
fn ringing_slab() -> Project {
    let mut project = project("60");
    let slab = material(&mut project, "slab", normal("100"));
    layers(
        &mut project,
        &[("slab", slab, "25", "35"), ("behind", VACUUM, "35", "60")],
    );
    port(&mut project, "p1", Face::ZMin, None);
    port(&mut project, "p2", Face::ZMax, None);
    probe(&mut project, ProbeField::E, Component::X, "27");
    s_parameters(&mut project);
    project
}

fn extrapolated(project: &mut Project) -> Results<crate::jobs::results::Array> {
    super::CHECK_SHARE.with(|share| share.set(f64::INFINITY));
    run_meshed(
        project,
        "60",
        StopCriterion::Extrapolated {
            level_db: "-100".into(),
            error_db: "-60".into(),
        },
    )
    .unwrap()
}

/// The first probe's time signal.
fn probe_signal(
    results: &Results<crate::jobs::results::Array>,
) -> &crate::jobs::results::TimeSignal<crate::jobs::results::Array> {
    results
        .outputs
        .iter()
        .find_map(|result| match &result.data {
            OutputData::TimeSignal(signal) => Some(signal),
            _ => None,
        })
        .expect("a probe")
}

#[test]
fn extrapolation_stops_a_ringing_run_early_with_the_same_spectra() {
    let full = run_meshed(
        &mut ringing_slab(),
        "60",
        StopCriterion::EnergyDecay {
            level_db: "-100".into(),
        },
    )
    .unwrap();
    let short = extrapolated(&mut ringing_slab());
    assert!(short.warnings.is_empty(), "{:?}", short.warnings);
    let (full_probe, short_probe) = (probe_signal(&full), probe_signal(&short));
    let (long, brief) = (full_probe.values.shape[0], short_probe.values.shape[0]);
    assert!(brief * 3 < long, "stopped after {brief} of {long} samples");

    let ((frequencies, expected), (_, found)) = (s_matrix(&full), s_matrix(&short));
    let worst = expected
        .iter()
        .zip(&found)
        .flat_map(|(a, b)| (0..2).flat_map(move |i| (0..2).map(move |j| (a[i][j] - b[i][j]).abs())))
        .fold(0.0, f64::max);
    assert!(
        worst < 1e-4,
        "S off by {worst} over {} frequencies",
        frequencies.len()
    );

    let spectrum = |signal: &crate::jobs::results::TimeSignal<crate::jobs::results::Array>| {
        complex(&signal.spectrum.as_ref().unwrap().values.data).to_vec()
    };
    let (a, b) = (spectrum(full_probe), spectrum(short_probe));
    let largest = a.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    let off = a
        .iter()
        .zip(&b)
        .map(|(x, y)| (*x - *y).abs())
        .fold(0.0, f64::max);
    assert!(
        off < 1e-4 * largest,
        "probe spectrum off by {off} of {largest}"
    );
}

#[test]
fn checks_cost_at_most_their_share_so_a_short_run_goes_on() {
    let stop = || StopCriterion::Extrapolated {
        level_db: "-100".into(),
        error_db: "-60".into(),
    };
    let checked = run_meshed(&mut ringing_slab(), "60", stop()).unwrap();
    let full = run_meshed(
        &mut ringing_slab(),
        "60",
        StopCriterion::EnergyDecay {
            level_db: "-100".into(),
        },
    )
    .unwrap();
    let length = |results| probe_signal(results).values.shape[0];
    assert_eq!(length(&checked), length(&full));
}

#[test]
fn time_varying_structures_and_field_monitors_are_named_in_warnings() {
    let mut monitored = ringing_slab();
    monitor(&mut monitored, MonitorField::E, "5");
    let results = extrapolated(&mut monitored);
    assert!(
        results
            .warnings
            .iter()
            .any(|w| w.contains("fields are not extrapolated")),
        "{:?}",
        results.warnings
    );

    let mut project = project("60");
    let slab = material(&mut project, "slab", normal("100"));
    let varying = material(
        &mut project,
        "varying",
        normal("1.5 + 0.5 * tanh(($t - 1) / 0.01)"),
    );
    layers(
        &mut project,
        &[
            ("slab", slab, "25", "35"),
            ("between", VACUUM, "35", "50"),
            ("varying", varying, "50", "55"),
            ("behind", VACUUM, "55", "60"),
        ],
    );
    port(&mut project, "p1", Face::ZMin, None);
    port(&mut project, "p2", Face::ZMax, None);
    let results = extrapolated(&mut project);
    assert!(
        results
            .warnings
            .iter()
            .any(|w| w.contains("not extrapolated")),
        "{:?}",
        results.warnings
    );
}

#[test]
fn a_diode_shows_harmonics_only_in_the_absolute_spectra() {
    let harmonics = |circuit: Circuit<String>| {
        let mut project = project("100");
        element(&mut project, "sheet", "50", circuit);
        port(&mut project, "p1", Face::ZMin, None);
        port(&mut project, "p2", Face::ZMax, None);
        let burst = project
            .create_signal(SignalInput {
                name: "burst".into(),
                kind: SignalKind::ToneBurst {
                    frequency: "3".into(),
                    cycles: "12".into(),
                },
            })
            .unwrap();
        for id in [ExcitationId(0), ExcitationId(1)] {
            project
                .update_excitation(
                    id,
                    ExcitationPatch {
                        signal: Some(burst),
                        ..Default::default()
                    },
                )
                .unwrap();
        }
        port_signals(&mut project, Some(("0", "12")));
        let results = run(&mut project);
        let data = port_data(
            &results,
            Some(crate::data::excitation::Terminal::new(ExcitationId(0), 0)),
        );
        let frequencies = real(&data.frequencies.data);
        let b2 = column(complex(&data.outgoing_spectrum.data), 2, 1);
        let at = |f: f64| {
            let k = frequencies
                .iter()
                .position(|&x| (x - f).abs() < 1e6)
                .unwrap();
            b2[k].abs()
        };
        (at(0.0) / at(3e9), at(6e9) / at(3e9))
    };
    let (dc, second) = harmonics(rlc(Topology::Parallel, Some("200"), None, None));
    let (diode_dc, diode_second) = harmonics(diode(
        "0",
        "50",
        &[("IS", "1e-9"), ("N", "1.05"), ("CJO", "0.05")],
    ));
    assert!(diode_dc > 20.0 * dc, "DC: {diode_dc} against {dc}");
    assert!(
        diode_second > 20.0 * second,
        "2f: {diode_second} against {second}"
    );
}

fn lossy_metal(project: &mut Project, name: &str, sigma: &str, mu_r: &str) -> MaterialId {
    project
        .create_material(MaterialInput {
            name: name.into(),
            preview_color: None,
            kind: MaterialKind::LossyMetal(crate::data::material::lossy_metal::LossyMetal {
                sigma: sigma.into(),
                mu_r: mu_r.into(),
            }),
        })
        .unwrap()
}

#[test]
fn a_lossy_metal_reflects_and_absorbs_by_its_surface_impedance() {
    use crate::data::material::lossy_metal::surface_impedance;
    for (sigma, mu_r) in [(1e3, 1.0), (1e4, 50.0)] {
        let mut project = project("100");
        let metal = lossy_metal(&mut project, "metal", &sigma.to_string(), &mu_r.to_string());
        layers(&mut project, &[("metal", metal, "40", "100")]);
        plane_wave(&mut project, Direction::PlusZ, Polarization::X);
        energy_balance(&mut project);
        let results = run_meshed(
            &mut project,
            "40",
            StopCriterion::EnergyDecay {
                level_db: "-60".into(),
            },
        )
        .unwrap();
        let balance = fractions(&results);
        let names: Vec<&str> = balance
            .materials
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(names, ["metal"], "the metal absorbs");
        let eta = (super::medium::MU_0 / super::medium::EPS_0).sqrt();
        for (k, &frequency) in balance.frequencies.iter().enumerate().step_by(100) {
            let z = surface_impedance(sigma, mu_r, frequency);
            let gamma = (z - Complex::new(eta, 0.0)) / (z + Complex::new(eta, 0.0));
            let reflected = gamma.abs().powi(2);
            let absorbed = balance.materials[0].1[k];
            assert!(
                (balance.faces[0].1[k] - reflected).abs() < 0.005,
                "σ {sigma} at {frequency} Hz: reflected {}, analytic {reflected}",
                balance.faces[0].1[k]
            );
            assert!(
                (absorbed - (1.0 - reflected)).abs() < 0.005,
                "σ {sigma} at {frequency} Hz: absorbed {absorbed}, analytic {}",
                1.0 - reflected
            );
            assert!(balance.residual[k].abs() < 0.005);
        }
        let totals = balance.totals;
        assert!(totals.residual.abs() < 0.01 * totals.injected, "{totals:?}");
        assert!(totals.absorbed > 0.0, "{totals:?}");
        assert_eq!(totals.modulation, 0.0, "a metal modulates nothing");
    }
}

/// The probe's E behind a 50 mm slab with ε_r = 1 and the given
/// susceptibilities, lit by a 3 GHz tone burst; and the run's totals.
fn behind_a_nonlinear_slab(
    chi2: Option<&str>,
    chi3: Option<&str>,
) -> (f64, Vec<f64>, crate::jobs::results::EnergyTotals) {
    use crate::data::material::Nonlinear;
    let mut project = project_in("100", "1", "12");
    let slab = material(
        &mut project,
        "nonlinear",
        NormalMaterial {
            nonlinear: (chi2.is_some() || chi3.is_some()).then(|| Nonlinear {
                chi2: chi2.map(Into::into),
                chi3: chi3.map(Into::into),
            }),
            ..normal("1")
        },
    );
    layers(
        &mut project,
        &[("slab", slab, "20", "70"), ("behind", VACUUM, "70", "100")],
    );
    let burst = project
        .create_signal(SignalInput {
            name: "burst".into(),
            kind: SignalKind::ToneBurst {
                frequency: "3".into(),
                cycles: "10".into(),
            },
        })
        .unwrap();
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "wave".into(),
            signal: Some(burst),
            kind: wave_kind(Direction::PlusZ, Polarization::X, "1"),
        })
        .unwrap();
    probe(&mut project, ProbeField::E, Component::X, "90");
    energy_balance(&mut project);
    let results = run_meshed(
        &mut project,
        "40",
        StopCriterion::Duration { time: "6".into() },
    )
    .unwrap();
    let (_, step, values) = signal(&results, 0);
    (step, values, fractions(&results).totals)
}

#[test]
fn nonlinear_slabs_generate_harmonics_as_the_weak_field_solution_says() {
    let (step, linear, _) = behind_a_nonlinear_slab(None, None);
    // Phase matched in ε_r = 1, a weak nonlinearity adds
    // −(L/2c) d/dt (χ⁽²⁾E² + χ⁽³⁾E³) of the passing wave.
    for (chi2, chi3) in [(Some("1e-3"), None), (None, Some("1e-3"))] {
        let (_, nonlinear, totals) = behind_a_nonlinear_slab(chi2, chi3);
        let (two, three) = (
            chi2.map_or(0.0, |value| value.parse().unwrap()),
            chi3.map_or(0.0, |value| value.parse::<f64>().unwrap()),
        );
        let polarization = |e: f64| two * e * e + three * e * e * e;
        let scale = -50e-3 / (2.0 * C_0);
        let expected: Vec<f64> = (1..linear.len() - 1)
            .map(|n| {
                scale * (polarization(linear[n + 1]) - polarization(linear[n - 1])) / (2.0 * step)
            })
            .collect();
        let generated: Vec<f64> = (1..linear.len() - 1)
            .map(|n| nonlinear[n] - linear[n])
            .collect();
        let peak = expected
            .iter()
            .fold(0.0f64, |peak, value| peak.max(value.abs()));
        let error = generated
            .iter()
            .zip(&expected)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max)
            / peak;
        assert!(peak > 1e-3, "{peak}");
        assert!(
            error < 0.01,
            "χ2 {chi2:?} χ3 {chi3:?}: off by {error} of {peak}"
        );
        // Lossless: what came in left, or is still held.
        assert!(totals.residual.abs() < 1e-3 * totals.injected, "{totals:?}");
        assert_eq!(totals.absorbed, 0.0, "{totals:?}");
    }
}

#[test]
fn a_strong_field_that_breaks_the_time_step_is_refused() {
    let mut project = project("100");
    let slab = material(
        &mut project,
        "nonlinear",
        NormalMaterial {
            nonlinear: Some(crate::data::material::Nonlinear {
                chi2: None,
                chi3: Some("-1".into()),
            }),
            ..normal("1")
        },
    );
    layers(
        &mut project,
        &[("slab", slab, "20", "70"), ("behind", VACUUM, "70", "100")],
    );
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    let error = run_with(&mut project, StopCriterion::Duration { time: "1".into() }).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("incremental relative permittivity"),
        "{error}"
    );
}

#[test]
fn a_thin_current_density_drives_like_a_current_source() {
    // 1 mm of J = −1000 A/m² at 40 mm carries K = −1 A/m, as a current
    // source of 1 mA at a pitch of 1 mm: E = (I/p) η₀/2 both ways.
    let eta_0 = super::medium::MU_0 * C_0;
    let mut project = project("100");
    source(
        &mut project,
        "density",
        ExcitationKind::current_density_z("39.5", "40.5", "-1000"),
    );
    probe(&mut project, ProbeField::E, Component::X, "10");
    probe(&mut project, ProbeField::E, Component::X, "80");
    energy_balance(&mut project);
    let results = run(&mut project);
    for (index, distance) in [(0, 30e-3), (1, 40e-3)] {
        let error = off_by(&results, index, eta_0 / 2.0, distance / C_0);
        assert!(error < 0.01, "E {distance} m away is off by {error}");
    }
    let totals = fractions(&results).totals;
    assert!(totals.injected > 0.0, "{totals:?}");
    assert!(
        totals.residual.abs() < 0.005 * totals.injected,
        "{totals:?}"
    );
}

#[test]
fn a_current_density_radiates_the_sum_of_its_slices() {
    // J(z) over 20–50 mm, uniform or rising along z: each slice dz sends
    // −(η₀/2) J dz s(t − |z_p − z|/c) both ways.
    let eta_0 = super::medium::MU_0 * C_0;
    for (density, profile) in [
        ("1000", (|_: f64| 1000.0) as fn(f64) -> f64),
        ("2000 * ($z - 20) / 30", |z: f64| {
            2000.0 * (z * 1e3 - 20.0) / 30.0
        }),
    ] {
        let mut project = project("100");
        source(
            &mut project,
            "density",
            ExcitationKind::current_density_z("20", "50", density),
        );
        probe(&mut project, ProbeField::E, Component::X, "10");
        probe(&mut project, ProbeField::E, Component::X, "80");
        energy_balance(&mut project);
        let results = run(&mut project);
        for (index, z_p) in [(0, 10e-3), (1, 80e-3)] {
            let (start, step, values) = signal(&results, index);
            let mut pulse = gaussian();
            let slices = 600;
            let dz = 30e-3 / slices as f64;
            let expected = |t: f64, pulse: &mut dyn FnMut(f64) -> f64| {
                (0..slices)
                    .map(|k| {
                        let z = 20e-3 + (k as f64 + 0.5) * dz;
                        -eta_0 / 2.0 * profile(z) * dz * pulse(t - (z_p - z).abs() / C_0)
                    })
                    .sum::<f64>()
            };
            let peak = values
                .iter()
                .fold(0.0, |peak: f64, value| peak.max(value.abs()));
            let error = values
                .iter()
                .enumerate()
                .map(|(n, value)| (value - expected(start + n as f64 * step, &mut pulse)).abs())
                .fold(0.0, f64::max)
                / peak;
            assert!(error < 0.01, "{density} at {z_p}: off by {error} of {peak}");
        }
        // At 10 GHz the region is a wavelength long and radiates little:
        // the rows are measured against the most it delivers.
        let data = balance_data(&results);
        let incident = real(&data.incident.data);
        let most = incident
            .iter()
            .fold(0.0, |most: f64, &value| most.max(value));
        for residual in real(&data.residual.data) {
            assert!(
                residual.abs() < 0.01 * most,
                "{density}: {residual} of {most}"
            );
        }
        let totals = fractions(&results).totals;
        assert!(
            totals.residual.abs() < 0.005 * totals.injected,
            "{density}: {totals:?}"
        );
    }
}

#[test]
fn a_current_density_in_a_lossy_dispersive_slab_balances() {
    // Inside a Debye slab the impressed current enters the general update;
    // what it delivers leaves through the faces or is absorbed.
    use crate::data::material::DispersionTerm;
    let mut project = project("100");
    let slab = material(
        &mut project,
        "slab",
        NormalMaterial {
            sigma: "0.05".into(),
            electric_dispersion: vec![DispersionTerm::Debye {
                delta: "3".into(),
                relaxation_time: "0.02".into(),
            }],
            ..normal("2")
        },
    );
    layers(
        &mut project,
        &[("slab", slab, "30", "70"), ("after", VACUUM, "70", "100")],
    );
    source(
        &mut project,
        "density",
        ExcitationKind::current_density_z("45", "55", "1000"),
    );
    energy_balance(&mut project);
    let results = run(&mut project);
    let balance = fractions(&results);
    let absorbed: f64 = balance.materials.iter().map(|(_, row)| row[0]).sum();
    assert!(absorbed > 0.0, "{absorbed}");
    let totals = balance.totals;
    assert!(
        totals.residual.abs() < 0.005 * totals.injected,
        "{totals:?}"
    );
}

/// Ex, Ey, Hx and Hy recorded by probes `first..first + 4` of `results`,
/// H moved onto E's times, as a field source takes them.
fn recorded_field(
    results: &Results<crate::jobs::results::Array>,
    first: usize,
) -> crate::data::excitation::FieldData {
    let (start, step, ex) = signal(results, first);
    let ey = signal(results, first + 1).2;
    let on_e_times = |index: usize| {
        let (h_start, h_step, values) = signal(results, index);
        let mut waveform = Waveform::Samples {
            start: h_start,
            step: h_step,
            values,
        };
        (0..ex.len())
            .map(|n| waveform.value(start + n as f64 * step).unwrap())
            .collect::<Vec<_>>()
    };
    let (hx, hy) = (on_e_times(first + 2), on_e_times(first + 3));
    crate::data::excitation::FieldData {
        start,
        step,
        e: ex.iter().zip(&ey).map(|(&x, &y)| [x, y]).collect(),
        h: hx.iter().zip(&hy).map(|(&x, &y)| [x, y]).collect(),
    }
}

fn field_source_z(
    z: &str,
    forward: bool,
    data: crate::data::excitation::FieldData,
) -> ExcitationKind<String> {
    ExcitationKind::FieldSource {
        position: crate::data::geometry::Point::z(z.to_owned()),
        direction: crate::data::excitation::Direction {
            theta: if forward { "0" } else { "180" }.to_owned(),
            phi: "0".to_owned(),
        },
        data,
    }
}

#[test]
fn a_field_source_replays_the_wave_it_recorded() {
    // A wave through a slab, recorded behind it at 70 mm, then imported
    // at 70 mm into an empty line: at 90 mm it is the same, along both
    // polarizations. Launched the other way, the recorded fields carry no
    // wave, so none leaves.
    for angle in ["0", "30"] {
        let mut recording = project("100");
        let slab = material(&mut recording, "slab", normal("4"));
        layers(
            &mut recording,
            &[("slab", slab, "20", "50"), ("after", VACUUM, "50", "100")],
        );
        source(
            &mut recording,
            "wave",
            ExcitationKind::plane_wave_z(true, angle, "1"),
        );
        for (field, component) in [
            (ProbeField::E, Component::X),
            (ProbeField::E, Component::Y),
            (ProbeField::H, Component::X),
            (ProbeField::H, Component::Y),
        ] {
            probe(&mut recording, field, component, "70");
        }
        probe(&mut recording, ProbeField::E, Component::X, "90");
        probe(&mut recording, ProbeField::E, Component::Y, "90");
        let recorded = run(&mut recording);
        let data = recorded_field(&recorded, 0);

        for forward in [true, false] {
            let mut replay = project("100");
            source(
                &mut replay,
                "imported",
                field_source_z("70", forward, data.clone()),
            );
            probe(&mut replay, ProbeField::E, Component::X, "90");
            probe(&mut replay, ProbeField::E, Component::Y, "90");
            probe(&mut replay, ProbeField::E, Component::X, "10");
            energy_balance(&mut replay);
            let replayed = run(&mut replay);
            let (start, step, reference_x) = signal(&recorded, 4);
            let (_, _, reference_y) = signal(&recorded, 5);
            // The replay's mesh, and so its step, is its own.
            let at_reference = |index: usize| {
                let (own_start, own_step, values) = signal(&replayed, index);
                let end = own_start + own_step * (values.len() - 1) as f64;
                let mut waveform = Waveform::Samples {
                    start: own_start,
                    step: own_step,
                    values,
                };
                (0..reference_x.len())
                    .map(|n| start + n as f64 * step)
                    .take_while(|&t| t <= end)
                    .map(|t| waveform.value(t).unwrap())
                    .collect::<Vec<_>>()
            };
            let peak = reference_x
                .iter()
                .chain(&reference_y)
                .fold(0.0, |peak: f64, value| peak.max(value.abs()));
            for (index, reference) in [(0, &reference_x), (1, &reference_y)] {
                let values = at_reference(index);
                let error = values
                    .iter()
                    .zip(reference.iter())
                    .map(|(value, reference)| {
                        if forward { value - reference } else { *value }.abs()
                    })
                    .fold(0.0, f64::max)
                    / peak;
                assert!(error < 0.01, "{angle}° forward {forward}: off by {error}");
            }
            let behind = signal(&replayed, 2).2;
            let leak = behind
                .iter()
                .fold(0.0, |most: f64, value| most.max(value.abs()));
            assert!(
                leak < 0.01 * peak,
                "{angle}° forward {forward}: {leak} behind"
            );
            if forward {
                let totals = fractions(&replayed).totals;
                assert!(
                    totals.residual.abs() < 0.005 * totals.injected,
                    "{angle}°: {totals:?}"
                );
            }
        }
    }
}

#[test]
fn field_data_is_checked() {
    let mut project = project("100");
    let data = crate::data::excitation::FieldData {
        start: 0.0,
        step: 1e-12,
        e: vec![[0.0, 0.0]; 3],
        h: vec![[0.0, 0.0]; 2],
    };
    let error = project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "short".into(),
            signal: None,
            kind: field_source_z("50", true, data),
        })
        .unwrap_err();
    assert!(
        error.to_string().contains("3 samples of E but 2 of H"),
        "{error}"
    );
}

/// A circuit along `angle` degrees with a pitch of `pitch` mm, its
/// components as JSON.
fn netlist(angle: &str, pitch: &str, components: serde_json::Value) -> Circuit<String> {
    Circuit::Netlist(Box::new(
        serde_json::from_value(serde_json::json!({
            "angle": angle, "pitch": pitch, "components": components
        }))
        .unwrap(),
    ))
}

#[test]
fn circuits_act_as_the_networks_they_describe() {
    let eta_0 = super::medium::MU_0 * C_0;
    let j = |x: f64| Complex::new(0.0, x);
    let w = |f: f64| 2.0 * PI * f;
    type Admittance = Box<dyn Fn(f64) -> Complex>;
    let cases: Vec<(&str, serde_json::Value, Admittance)> = vec![
        (
            "series RLC",
            serde_json::json!([
                { "type": "resistor", "name": "R", "nodes": ["1", "2"], "value": "50" },
                { "type": "inductor", "name": "L", "nodes": ["2", "3"], "value": "10" },
                { "type": "capacitor", "name": "C", "nodes": ["3", "0"], "value": "0.1" }
            ]),
            Box::new(|f| admittance(Topology::Series, Some(50.0), Some(10e-9), Some(0.1e-12), f)),
        ),
        (
            "transformer",
            serde_json::json!([
                { "type": "inductor", "name": "L1", "nodes": ["1", "0"], "value": "10" },
                { "type": "inductor", "name": "L2", "nodes": ["2", "0"], "value": "10" },
                { "type": "coupling", "name": "K", "inductors": ["L1", "L2"], "value": "0.5" },
                { "type": "resistor", "name": "R", "nodes": ["2", "0"], "value": "50" }
            ]),
            Box::new(move |f| {
                let (l, m) = (10e-9, 5e-9);
                let z = j(w(f) * l)
                    + Complex::new((w(f) * m).powi(2), 0.0) / Complex::new(50.0, w(f) * l);
                Complex::new(1.0, 0.0) / z
            }),
        ),
        (
            "VCCS",
            serde_json::json!([
                { "type": "vccs", "name": "G", "nodes": ["1", "0"], "controls": ["1", "0"],
                  "value": "0.005" }
            ]),
            Box::new(|_| Complex::new(0.005, 0.0)),
        ),
        (
            "CCCS",
            serde_json::json!([
                { "type": "voltage_source", "name": "V", "nodes": ["1", "3"], "value": "0" },
                { "type": "resistor", "name": "R", "nodes": ["3", "0"], "value": "100" },
                { "type": "cccs", "name": "F", "nodes": ["1", "0"], "control": "V", "value": "1" }
            ]),
            Box::new(|_| Complex::new(0.02, 0.0)),
        ),
        (
            "VCVS",
            serde_json::json!([
                { "type": "resistor", "name": "R", "nodes": ["1", "2"], "value": "100" },
                { "type": "vcvs", "name": "E", "nodes": ["2", "0"], "controls": ["1", "0"],
                  "value": "0.5" }
            ]),
            Box::new(|_| Complex::new(0.005, 0.0)),
        ),
        (
            "CCVS",
            serde_json::json!([
                { "type": "voltage_source", "name": "V", "nodes": ["1", "3"], "value": "0" },
                { "type": "ccvs", "name": "H", "nodes": ["3", "0"], "control": "V", "value": "100" }
            ]),
            Box::new(|_| Complex::new(0.01, 0.0)),
        ),
    ];
    for (what, components, y) in cases {
        let mut project = project("100");
        element(&mut project, "circuit", "50", netlist("0", "1", components));
        port(&mut project, "p1", Face::ZMin, None);
        port(&mut project, "p2", Face::ZMax, None);
        s_parameters(&mut project);
        energy_balance(&mut project);
        let results = run(&mut project);
        let (frequencies, matrices) = s_matrix(&results);
        let worst = frequencies
            .iter()
            .zip(&matrices)
            .map(|(&f, s)| {
                let y = y(f) * eta_0;
                let two = Complex::new(2.0, 0.0);
                let p = Complex::cis(-2.0 * PI * f * 0.05 / C_0);
                let s11 = Complex::ZERO - y / (two + y) * p * p;
                let s21 = two / (two + y) * p * p;
                [(s[0][0] - s11).abs(), (s[1][0] - s21).abs()]
                    .into_iter()
                    .fold(0.0, f64::max)
            })
            .fold(0.0, f64::max);
        assert!(worst < 0.01, "{what}: off by {worst}");
        for output in &results.outputs {
            if let OutputData::EnergyBalance(balance) = &output.data {
                let totals = balance.totals.as_ref().unwrap();
                assert!(
                    totals.residual.abs() < 5e-3 * totals.injected,
                    "{what}: {totals:?}"
                );
            }
        }
    }
}

#[test]
fn a_diode_in_a_circuit_is_the_diode_element() {
    let parameters = [
        ("IS", "saturation_current", "1e-9"),
        ("N", "emission_coefficient", "1.05"),
        ("RS", "series_resistance", "10"),
        ("CJO", "junction_capacitance", "0.05"),
        ("VJ", "junction_potential", "0.7"),
        ("M", "grading_coefficient", "0.4"),
        ("TT", "transit_time", "0.01"),
        ("BV", "breakdown_voltage", "3"),
        ("IBV", "breakdown_current", "1e-4"),
        ("CP", "parallel_capacitance", "0.03"),
    ];
    let spice: Vec<(&str, &str)> = parameters
        .iter()
        .map(|&(key, _, value)| (key, value))
        .collect();
    let named: serde_json::Map<String, serde_json::Value> = parameters
        .iter()
        .map(|&(_, name, value)| (name.to_owned(), value.into()))
        .collect();
    let (_, element) = transmitted(diode("0", "1", &spice), "8000", "70");
    let (_, circuit) = transmitted(
        netlist(
            "0",
            "1",
            serde_json::json!([
                { "type": "diode", "name": "D", "nodes": ["1", "0"], "parameters": named }
            ]),
        ),
        "8000",
        "70",
    );
    let peak = element.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    let worst = element
        .iter()
        .zip(&circuit)
        .fold(0.0_f64, |m, (a, b)| m.max((a - b).abs()));
    assert!(worst < 1e-6 * peak, "off by {worst} of {peak}");
}

#[test]
fn a_biased_detector_rests_at_its_operating_point_and_closes_its_books() {
    // 1 V through 1 kΩ and a 100 nH choke biases the diode; 10 pF blocks
    // the DC from the pin, so the field sees no current at rest.
    let detector = netlist(
        "0",
        "1",
        serde_json::json!([
            { "type": "voltage_source", "name": "V", "nodes": ["4", "0"], "value": "1" },
            { "type": "resistor", "name": "R", "nodes": ["4", "5"], "value": "1000" },
            { "type": "inductor", "name": "L", "nodes": ["5", "2"], "value": "100" },
            { "type": "diode", "name": "D", "nodes": ["2", "0"],
              "parameters": { "saturation_current": "1e-9", "junction_capacitance": "0.05" } },
            { "type": "capacitor", "name": "C", "nodes": ["1", "2"], "value": "10" }
        ]),
    );
    // At rest the sheet passes the field untouched: the run with no wave
    // stays at zero.
    let (_, quiet) = transmitted(detector.clone(), "0", "70");
    // Up to what GMIN, there only at rest, leaves.
    let loudest = quiet.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    assert!(loudest < 1e-6, "{loudest} V/m");
    let mut project = project("100");
    element(&mut project, "detector", "50", detector);
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "wave".into(),
            signal: None,
            kind: wave_kind(Direction::PlusZ, Polarization::X, "2000"),
        })
        .unwrap();
    energy_balance(&mut project);
    let results = run(&mut project);
    let OutputData::EnergyBalance(balance) = &results.outputs[0].data else {
        panic!("an energy balance expected");
    };
    let totals = balance.totals.as_ref().unwrap();
    assert!(totals.absorbed > 0.01 * totals.injected, "{totals:?}");
    // Its books count the deviation from rest, so the bias gives nothing
    // but what the diode's curvature takes.
    assert!(
        totals.modulation.abs() < 1e-4 * totals.injected,
        "{totals:?}"
    );
    assert!(totals.residual.abs() < 1e-3 * totals.injected, "{totals:?}");
}

/// The S-matrices, the electric field monitor's values and the balance's
/// material fractions of a run.
type Sampled = (Vec<[[Complex; 2]; 2]>, Vec<Complex>, Vec<Vec<f64>>);

/// What a run of `project` with `sampling` set gives.
fn sampled(project: &mut Project, sampling: &str, every: &str) -> Result<Sampled, JobError> {
    let setup = SolverSetup::new("fdtd_1d")
        .with("cells_per_wavelength", "40")
        .with("min_cell_size", "0.01")
        .with_choice("stop", "energy_decay")
        .with("level_db", "-60")
        .with_choice("fourier_sampling", sampling)
        .with("fourier_every", every);
    let results = run_setup(project, setup)?;
    let (_, matrices) = s_matrix(&results);
    let monitor = results
        .outputs
        .iter()
        .find_map(|output| match &output.data {
            OutputData::FieldSnapshot(snapshot) if snapshot.x.unit == "V/m" => {
                Some(complex(&snapshot.x.data).to_vec())
            }
            _ => None,
        })
        .expect("a field monitor");
    let materials = fractions(&results)
        .materials
        .into_iter()
        .map(|(_, row)| row)
        .collect();
    Ok((matrices, monitor, materials))
}

#[test]
fn sparse_fourier_sampling_keeps_the_results_of_every_step() {
    let mut project = project("100");
    let mut lossy = normal("4");
    lossy.sigma = "0.05".into();
    let slab = material(&mut project, "slab", lossy);
    layers(
        &mut project,
        &[("slab", slab, "40", "50"), ("behind", VACUUM, "50", "100")],
    );
    port(&mut project, "p1", Face::ZMin, None);
    port(&mut project, "p2", Face::ZMax, None);
    s_parameters(&mut project);
    monitor(&mut project, MonitorField::E, "3");
    energy_balance(&mut project);

    let (s, e, materials) = sampled(&mut project, "every_step", "1").unwrap();
    for (sampling, every) in [("auto", "1"), ("every", "3")] {
        let (s_sparse, e_sparse, materials_sparse) =
            sampled(&mut project, sampling, every).unwrap();
        let worst_s = s
            .iter()
            .zip(&s_sparse)
            .flat_map(|(a, b)| (0..4).map(move |k| (a[k / 2][k % 2] - b[k / 2][k % 2]).abs()))
            .fold(0.0, f64::max);
        assert!(worst_s < 1e-3, "{sampling}: S off by {worst_s}");
        let peak = e.iter().map(|v| v.abs()).fold(0.0, f64::max);
        let worst_e = e
            .iter()
            .zip(&e_sparse)
            .map(|(a, b)| (*a - *b).abs())
            .fold(0.0, f64::max);
        assert!(
            worst_e < 1e-3 * peak,
            "{sampling}: monitor off by {worst_e} of {peak}"
        );
        let worst_balance = materials
            .iter()
            .flatten()
            .zip(materials_sparse.iter().flatten())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max);
        assert!(
            worst_balance < 1e-3,
            "{sampling}: balance off by {worst_balance}"
        );
    }
}

#[test]
fn sparse_fourier_sampling_refuses_to_alias() {
    let mut project = project("100");
    port(&mut project, "p1", Face::ZMin, None);
    port(&mut project, "p2", Face::ZMax, None);
    s_parameters(&mut project);
    let error = sampled(&mut project, "every", "1000").unwrap_err();
    assert!(
        format!("{error:?}").contains("sample more often"),
        "{error:?}"
    );
}

#[test]
fn the_mesher_gives_the_mesh_a_run_steps_on() {
    use crate::jobs::solver::mesh_job;

    let mut project = project("100");
    let slab = material(&mut project, "slab", normal("4"));
    layers(
        &mut project,
        &[("slab", slab, "40", "50"), ("behind", VACUUM, "50", "100")],
    );
    port(&mut project, "p1", Face::ZMin, None);
    port(&mut project, "p2", Face::ZMax, None);
    s_parameters(&mut project);
    let setup = project
        .create_setup(SetupInput {
            name: "mesh".into(),
            setup: SolverSetup::new("fdtd_1d")
                .with("cells_per_wavelength", "25")
                .with_diagnostic("mesh"),
        })
        .unwrap();
    let spec = JobSpec::new(&project, setup, None).unwrap();

    let info = Fdtd1d.info();
    let mesher = Fdtd1d.mesher().expect("a mesher");
    assert_eq!(info.mesher.as_deref(), Some(mesher.info().id.as_str()));
    for setting in &mesher.info().settings {
        assert!(
            info.settings.iter().any(|own| own.key == setting.key),
            "the solver lacks '{}'",
            setting.key
        );
    }

    let mesh = mesh_job(&spec, &info, mesher.as_ref()).unwrap();
    let results = run_job(&spec, &Fdtd1d, &mut RunContext::detached()).unwrap();
    let run = results
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.id == "mesh")
        .expect("the run's mesh");
    assert_eq!(mesh.values, run.values);
    assert_eq!(mesh.arrays, run.arrays);
    let cells = |values: &std::collections::BTreeMap<String, _>| match values.get("cells") {
        Some(crate::jobs::results::DiagnosticValue::Number { value, .. }) => *value,
        other => panic!("cells: {other:?}"),
    };
    assert!(cells(&mesh.values) > 25.0);
}

fn run_fdfd(
    project: &mut Project,
    cells_per_wavelength: &str,
) -> Result<Results<crate::jobs::results::Array>, JobError> {
    let setup = project
        .create_setup(SetupInput {
            name: format!("fd {}", project.revision()),
            setup: SolverSetup::new("fdfd_1d")
                .with("cells_per_wavelength", cells_per_wavelength)
                .with("min_cell_size", "0.01")
                .with("frequency_points", "201"),
        })
        .unwrap();
    let spec = JobSpec::new(project, setup, None).unwrap();
    run_job(&spec, &super::Fdfd1d, &mut RunContext::detached())
}

/// A lossy Debye slab at 40–50 mm between ports at 0 and 100 mm, and its
/// relative permittivity.
fn lossy_debye_slab(project: &mut Project) -> impl Fn(f64) -> Complex + use<> {
    use crate::data::material::DispersionTerm;
    let mut slab = normal("2");
    slab.sigma = "0.05".into();
    slab.electric_dispersion = vec![DispersionTerm::Debye {
        delta: "3".into(),
        relaxation_time: "0.02".into(),
    }];
    let slab = material(project, "slab", slab);
    layers(
        project,
        &[("slab", slab, "40", "50"), ("behind", VACUUM, "50", "100")],
    );
    port(project, "p1", Face::ZMin, None);
    port(project, "p2", Face::ZMax, None);
    s_parameters(project);
    let tau = 0.02e-9;
    move |f: f64| {
        let w = 2.0 * PI * f;
        Complex::new(2.0, -0.05 / (w * 8.854_187_812_8e-12))
            + Complex::new(3.0, 0.0) / Complex::new(1.0, w * tau)
    }
}

/// The worst difference from the analytic S-matrix of the slab.
fn slab_error(results: &Results<crate::jobs::results::Array>, eps: impl Fn(f64) -> Complex) -> f64 {
    let (frequencies, matrices) = s_matrix(results);
    let (one, mu) = (Complex::new(1.0, 0.0), Complex::new(1.0, 0.0));
    frequencies
        .iter()
        .zip(&matrices)
        .map(|(&f, s)| {
            let eps = eps(f);
            let s11 = slab_field(f, eps, mu, 40e-3, 50e-3, 0.0) - one;
            let s22 = slab_field(f, eps, mu, 50e-3, 60e-3, 0.0) - one;
            let s21 = slab_field(f, eps, mu, 40e-3, 50e-3, 100e-3 + 1e-12);
            [
                (s[0][0] - s11).abs(),
                (s[1][1] - s22).abs(),
                (s[1][0] - s21).abs(),
                (s[0][1] - s21).abs(),
            ]
            .into_iter()
            .fold(0.0, f64::max)
        })
        .fold(0.0, f64::max)
}

#[test]
fn the_frequency_domain_solver_has_the_analytic_s_parameters_of_a_lossy_dispersive_slab() {
    let mut project = project("100");
    let eps = lossy_debye_slab(&mut project);
    // Each cell's stencil is exact: no grid dispersion, coarse or fine.
    for cells_per_wavelength in ["10", "45"] {
        let worst = slab_error(&run_fdfd(&mut project, cells_per_wavelength).unwrap(), &eps);
        assert!(worst < 1e-8, "{cells_per_wavelength}: off by {worst}");
    }
}

#[test]
fn the_frequency_and_time_domain_solvers_agree() {
    let mut project = project("100");
    let _ = lossy_debye_slab(&mut project);
    let fd = run_fdfd(&mut project, "45").unwrap();
    let td = run_meshed(
        &mut project,
        "45",
        StopCriterion::EnergyDecay {
            level_db: "-80".into(),
        },
    )
    .unwrap();
    let ((f_fd, s_fd), (f_td, s_td)) = (s_matrix(&fd), s_matrix(&td));
    let mut worst: f64 = 0.0;
    for (f, s) in f_fd.iter().zip(&s_fd) {
        let k = f_td
            .iter()
            .position(|g| (g - f).abs() < 1.0)
            .expect("shared frequencies");
        for (a, b) in s.iter().flatten().zip(s_td[k].iter().flatten()) {
            worst = worst.max((*a - *b).abs());
        }
    }
    assert!(worst < 5e-3, "off by {worst}");
}

#[test]
fn the_frequency_domain_balance_closes() {
    let mut project = project("100");
    let _ = lossy_debye_slab(&mut project);
    energy_balance(&mut project);
    let results = run_fdfd(&mut project, "30").unwrap();
    let balance = results
        .outputs
        .iter()
        .find_map(|result| match &result.data {
            OutputData::EnergyBalance(balance) => Some(balance),
            _ => None,
        })
        .expect("an energy balance");
    let incident = real(&balance.incident.data);
    let worst = real(&balance.residual.data)
        .iter()
        .zip(incident)
        .map(|(r, i)| (r / i).abs())
        .fold(0.0, f64::max);
    let absorbed = real(&balance.materials.data)
        .iter()
        .zip(incident.iter().cycle())
        .map(|(m, i)| m / i)
        .fold(0.0, f64::max);
    assert!(absorbed > 0.05, "the slab absorbs {absorbed}");
    // The fields are exact; what the slab absorbs is summed over node and
    // cell samples, off by about (kh)²/100.
    assert!(worst < 2e-3, "residual {worst}");
}

#[test]
fn the_frequency_domain_solver_refuses_what_it_cannot_solve() {
    let mut project = project("100");
    let slab = material(&mut project, "slab", normal("4 + 0 * $t"));
    layers(
        &mut project,
        &[("slab", slab, "40", "50"), ("behind", VACUUM, "50", "100")],
    );
    port(&mut project, "p1", Face::ZMin, None);
    s_parameters(&mut project);
    let error = run_fdfd(&mut project, "20").unwrap_err();
    assert!(format!("{error}").contains("1D FDFD"), "{error}");
}

#[test]
fn the_frequency_domain_solver_reflects_plane_waves_off_walls_with_their_sign() {
    for (wall, sign) in [(Boundary::Electric, -1.0), (Boundary::Magnetic, 1.0)] {
        let mut project = project("100");
        boundaries(&mut project, Boundary::Open, wall);
        plane_wave(&mut project, Direction::PlusZ, Polarization::X);
        monitor(&mut project, MonitorField::E, "5");
        let results = run_fdfd(&mut project, "30").unwrap();
        let (positions, [ex, ey, _]) = snapshot(&results, 0);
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
        assert!(ey.iter().all(|value| *value == Complex::ZERO));
    }
}

#[test]
fn a_setup_without_a_slab_runs_as_a_project_without_it() {
    let build = || {
        let mut project = project("100");
        let dense = material(&mut project, "dense", normal("4"));
        let slab = project
            .create_object(ObjectInput::new("slab", dense, Shape::interval("40", "50")))
            .unwrap();
        plane_wave(&mut project, Direction::PlusZ, Polarization::X);
        probe(&mut project, ProbeField::E, Component::X, "20");
        (project, slab)
    };
    let setup = || {
        SolverSetup::new("fdtd_1d")
            .with("cells_per_wavelength", "30")
            .with("min_cell_size", "0.01")
    };

    let (mut variant, slab) = build();
    let mut leaving_out = setup();
    leaving_out.disabled.geometry.push(slab);
    let left_out = run_setup(&mut variant, leaving_out).unwrap();
    let with_slab = run_setup(&mut variant, setup()).unwrap();
    let (mut without, slab) = build();
    without.delete_object(slab).unwrap();
    let deleted = run_setup(&mut without, setup()).unwrap();

    assert_eq!(signal(&left_out, 0), signal(&deleted, 0));
    assert_ne!(signal(&with_slab, 0), signal(&deleted, 0));
}

#[test]
fn runs_that_end_before_the_field_rings_down_warn_of_truncated_spectra() {
    let mut project = slab_between_ports(40.0, 30.0);
    let base = || {
        SolverSetup::new("fdtd_1d")
            .with("cells_per_wavelength", "20")
            .with("min_cell_size", "0.01")
    };

    // Stopped while the pulse is still in the domain.
    let short = run_setup(
        &mut project,
        base()
            .with_choice("stop", "duration")
            .with("duration", "0.2"),
    )
    .unwrap();
    assert_eq!(short.warnings.len(), 2, "{:?}", short.warnings);
    assert!(
        short
            .warnings
            .iter()
            .all(|warning| warning.contains("truncated") && warning.contains("duration")),
        "{:?}",
        short.warnings
    );

    // A set time limit ends a run whose level it cannot reach, and says so.
    let limited = run_setup(
        &mut project,
        base()
            .with_choice("stop", "energy_decay")
            .with("level_db", "-300")
            .with_choice("time_limit", "set")
            .with("max_time", "0.5")
            .with_diagnostic("energy"),
    )
    .unwrap();
    assert!(
        limited
            .warnings
            .iter()
            .any(|warning| warning.contains("time limit")),
        "{:?}",
        limited.warnings
    );
    let time = real(&limited.diagnostics[0].arrays["time"].array.data);
    let last = *time.last().unwrap();
    assert!(last <= 0.5e-9 && last > 0.4e-9, "ended at {last} s");

    // A run that rings down says nothing.
    let decayed = run_meshed(
        &mut project,
        "20",
        StopCriterion::EnergyDecay {
            level_db: "-50".into(),
        },
    )
    .unwrap();
    assert!(decayed.warnings.is_empty(), "{:?}", decayed.warnings);
}

#[test]
fn time_monitors_sample_on_the_time_steps_and_take_power_at_one_time() {
    let mut project = project("100");
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    for (field, every) in [
        (MonitorField::H, Some("6")),
        (MonitorField::PowerFlow, Some("6")),
        (MonitorField::E, Some("1")),
        (MonitorField::E, None),
    ] {
        project
            .create_output(OutputInput {
                placing: Default::default(),
                name: format!("{field:?} {every:?}"),
                kind: OutputKind::FieldMonitor {
                    field,
                    at: Sampling::Times {
                        start: "0".into(),
                        end: Some("1".into()),
                        every: every.map(Into::into),
                    },
                    region: Some(Region::z("50", "50")),
                    precision: Default::default(),
                },
            })
            .unwrap();
    }
    let results = run_with(&mut project, StopCriterion::Duration { time: "1".into() }).unwrap();
    let series = |index: usize| match &results.outputs[index].data {
        OutputData::FieldSeries(series) => (
            real(&series.times.data).to_vec(),
            real(&series.x.data).to_vec(),
            real(&series.y.data).to_vec(),
            real(&series.z.data).to_vec(),
        ),
        _ => panic!("a field series expected"),
    };

    // Every step, then every sixth, evenly.
    let (fine, ..) = series(2);
    let dt = fine[1] - fine[0];
    let even = |times: &[f64], step: f64| {
        times
            .windows(2)
            .all(|pair| (pair[1] - pair[0] - step).abs() < 1e-18)
    };
    assert!(even(&fine, dt), "{fine:?}");
    let (sixth, ..) = series(0);
    assert!(even(&sixth, 6.0 * dt), "{sixth:?}");

    // Left to the solver: the most steps that still give twenty snapshots
    // a period of the top frequency, 1/(20·10 GHz) = 5 ps.
    let (automatic, ..) = series(3);
    let step = automatic[1] - automatic[0];
    assert!(even(&automatic, step), "{automatic:?}");
    assert!(
        step <= 5e-12 && step + dt > 5e-12,
        "automatic {step}, dt {dt}"
    );

    // H and the power flow are at H's times, half a step before E's, and a
    // wave travelling along +z carries S = η₀ H² there.
    let (h_times, _, h, _) = series(0);
    let (s_times, _, _, s) = series(1);
    assert_eq!(h_times, s_times);
    assert!(
        h_times
            .iter()
            .all(|time| ((time + dt / 2.0) / dt - ((time + dt / 2.0) / dt).round()).abs() < 1e-6),
        "{h_times:?}"
    );
    let largest = s.iter().copied().fold(0.0, f64::max);
    assert!(largest > 0.0);
    for (h, s) in h.iter().zip(&s) {
        let expected = 376.730_313_412 * h * h;
        assert!(
            (s - expected).abs() <= 0.02 * largest,
            "{s} against {expected}"
        );
    }
}

#[test]
fn the_mesh_diagnostic_estimates_what_time_monitors_take() {
    let mut project = project("100");
    plane_wave(&mut project, Direction::PlusZ, Polarization::X);
    for (name, end) in [("bounded", Some("1")), ("open", None)] {
        project
            .create_output(OutputInput {
                placing: Default::default(),
                name: name.into(),
                kind: OutputKind::FieldMonitor {
                    field: MonitorField::E,
                    at: Sampling::Times {
                        start: "0".into(),
                        end: end.map(Into::into),
                        every: Some("21".into()),
                    },
                    region: None,
                    precision: Default::default(),
                },
            })
            .unwrap();
    }
    let results = run_setup(
        &mut project,
        SolverSetup::new("fdtd_1d")
            .with("cells_per_wavelength", "20")
            .with("min_cell_size", "0.01")
            .with_choice("stop", "duration")
            .with("duration", "1")
            .with_diagnostic("mesh"),
    )
    .unwrap();
    let text = |name: &str| match &results.diagnostics[0].values[&format!("monitor: {name}")] {
        crate::jobs::results::DiagnosticValue::Text(text) => text.clone(),
        other => panic!("{other:?}"),
    };
    let bounded = text("bounded");
    assert!(
        bounded.starts_with("every 21 time steps (0.09932 ns)"),
        "{bounded}"
    );
    assert!(bounded.contains("11 snapshots"), "{bounded}");
    let open = text("open");
    assert!(open.ends_with("; until the run stops"), "{open}");
    let OutputData::FieldSeries(series) = &results.outputs[0].data else {
        panic!("a field series expected");
    };
    assert_eq!(series.times.data.len(), 11);
}

fn s_output(
    results: &Results<crate::jobs::results::Array>,
) -> &crate::jobs::results::SMatrix<crate::jobs::results::Array> {
    results
        .outputs
        .iter()
        .find_map(|output| match &output.data {
            OutputData::SMatrix(matrix) => Some(matrix),
            _ => None,
        })
        .expect("an S-matrix")
}

#[test]
fn parts_of_a_split_job_run_the_columns_of_the_whole_job() {
    let mut project = project("100");
    let slab = material(&mut project, "slab", normal("4"));
    layers(
        &mut project,
        &[("slab", slab, "40", "60"), ("behind", VACUUM, "60", "100")],
    );
    // Referred to 50 Ω, so joining the columns must renormalize them.
    port(&mut project, "p1", Face::ZMin, Some(50.0));
    port(&mut project, "p2", Face::ZMax, Some(50.0));
    s_parameters(&mut project);
    probe(&mut project, ProbeField::E, Component::X, "50");
    let setup = project
        .create_setup(SetupInput {
            name: "td".into(),
            setup: SolverSetup::new("fdtd_1d")
                .with("cells_per_wavelength", "30")
                .with("min_cell_size", "0.01"),
        })
        .unwrap();
    let part = |excitations: Option<Vec<ExcitationId>>| JobSpec {
        excitations,
        ..JobSpec::new(&project, setup, None).unwrap()
    };
    for (wrong, why) in [
        (vec![], "at least one"),
        (vec![ExcitationId(0), ExcitationId(0)], "twice"),
        (vec![ExcitationId(7)], "does not run excitation 7"),
    ] {
        let error = part(Some(wrong)).model().unwrap_err().to_string();
        assert!(error.contains(why), "{error}");
    }
    let spec = part(Some(vec![ExcitationId(1)]));
    assert_eq!(
        Job::queued(&spec).unwrap().excitations,
        Some(vec![ExcitationId(1)])
    );

    let run =
        |excitations| run_job(&part(excitations), &Fdtd1d, &mut RunContext::detached()).unwrap();
    let whole = run(None);
    let parts = [
        run(Some(vec![ExcitationId(0)])),
        run(Some(vec![ExcitationId(1)])),
    ];
    let joined = s_output(&whole);
    assert!(joined.driven.is_empty());
    let columns: Vec<_> = parts.iter().map(s_output).collect();
    assert_eq!(columns[0].driven, [0]);
    assert_eq!(columns[1].driven, [1]);
    let values = |matrix: &crate::jobs::results::SMatrix<crate::jobs::results::Array>| {
        complex(&matrix.values.data).to_vec()
    };
    let (whole_values, part_values) = (values(joined), [values(columns[0]), values(columns[1])]);
    assert!(part_values[0][1].re.is_nan() && part_values[1][0].re.is_nan());
    let mut worst: f64 = 0.0;
    for k in 0..whole_values.len() / 4 {
        // Each column from the part that ran it, then referred to 50 Ω.
        let s: Vec<Complex> = (0..4).map(|at| part_values[at % 2][k * 4 + at]).collect();
        let referred = crate::jobs::network::renormalize(
            &s,
            &columns[0].own_at(k),
            &columns[0].references_at(k),
        );
        for (a, b) in referred.iter().zip(&whole_values[k * 4..k * 4 + 4]) {
            worst = worst.max((*a - *b).abs());
        }
    }
    assert!(worst < 1e-9, "off by {worst}");

    // A run's own results are the same run's in the whole job.
    for (index, part) in parts.iter().enumerate() {
        let probes: Vec<_> = part
            .outputs
            .iter()
            .filter(|output| output.terminal.is_some())
            .collect();
        assert!(!probes.is_empty());
        for probe in probes {
            assert_eq!(probe.terminal.unwrap().excitation, ExcitationId(index));
            let same = whole
                .outputs
                .iter()
                .find(|output| output.output == probe.output && output.terminal == probe.terminal)
                .expect("the same run in the whole job");
            assert_eq!(same.data, probe.data);
        }
    }
}
