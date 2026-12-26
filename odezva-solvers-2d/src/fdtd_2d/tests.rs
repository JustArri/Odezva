//! Checks against analytic solutions. Units: mm, GHz, ns.

use super::Fdtd2d;
use crate::{
    data::{
        domain::{Boundary, Dimension, DomainPatch, Face, Faces},
        excitation::{
            Direction, ExcitationInput, ExcitationKind, Mode, Polarization, PortRegion, Span,
            System,
        },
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
        solver::{JobError, RunContext, run_job},
    },
    waveform::Waveform,
};
use std::{borrow::Cow, f64::consts::PI};

mod gpu;

const C_0: f64 = super::medium::C_0;
const VACUUM: MaterialId = MaterialId(0);

/// A project of vacuum from (0, 0) to (`width`, `length`) mm, 1–10 GHz,
/// with no padding and the faces given.
fn project(width: &str, length: &str, x: Boundary, z: Boundary) -> Project {
    project_in(width, length, x, z, ("1", "10"))
}

/// As [`project`], over the band `(start, end)`, GHz.
fn project_in(
    width: &str,
    length: &str,
    x: Boundary,
    z: Boundary,
    (start, end): (&str, &str),
) -> Project {
    let mut project = Project::new(
        "fdtd 2d".into(),
        Dimension::Two,
        Units::default(),
        Interval::new(start.into(), end.into()),
    )
    .unwrap();
    // Tests set the padding they rely on.
    project
        .update_domain(crate::data::domain::DomainPatch {
            padding: Some(crate::data::domain::Faces::all(
                crate::data::domain::Dimension::Two,
                "0".to_owned(),
            )),
            ..Default::default()
        })
        .unwrap();
    project
        .update_domain(DomainPatch {
            boundaries: Some(Faces {
                y_min: None,
                y_max: None,
                x_min: Some(x),
                x_max: Some(x),
                z_min: z,
                z_max: z,
            }),
            padding: Some(Faces {
                y_min: None,
                y_max: None,
                x_min: Some("0".into()),
                x_max: Some("0".into()),
                z_min: "0".into(),
                z_max: "0".into(),
            }),
            ..Default::default()
        })
        .unwrap();
    project
        .create_object(ObjectInput::new(
            "space",
            VACUUM,
            Shape::rectangle(("0", "0"), (width, length)),
        ))
        .unwrap();
    project
}

/// A plane wave of amplitude 1 at θ from +z towards +x, E at ψ from θ̂.
fn plane_wave(project: &mut Project, theta: &str, psi: &str) {
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: format!("wave {theta} {psi}"),
            signal: None,
            kind: ExcitationKind::PlaneWave {
                direction: Direction {
                    theta: theta.into(),
                    phi: "0".into(),
                },
                polarization: Polarization { angle: psi.into() },
                amplitude: "1".into(),
                ellipticity: None,
                reference_frequency: None,
            },
        })
        .unwrap();
}

fn probe(project: &mut Project, field: ProbeField, component: Component, (x, z): (&str, &str)) {
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: format!("{field:?}{component:?} at {x}, {z}"),
            kind: OutputKind::FieldProbe {
                field,
                component,
                position: Point::xz(x.into(), z.into()),
                band: None,
                conversion: None,
            },
        })
        .unwrap();
}

fn monitor(project: &mut Project, frequency: &str, region: Option<Region<String>>) {
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: format!("E at {frequency}"),
            kind: OutputKind::FieldMonitor {
                field: MonitorField::E,
                at: Sampling::Frequency {
                    frequency: frequency.into(),
                },
                region,
                precision: Default::default(),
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
                ferrite: None,
            }),
        })
        .unwrap()
}

fn run_setup(
    project: &mut Project,
    setup: SolverSetup<String>,
) -> Result<Results<Array>, JobError> {
    let setup = project
        .create_setup(SetupInput {
            name: format!("td {}", project.revision()),
            setup,
        })
        .unwrap();
    let spec = JobSpec::new(project, setup, None).unwrap();
    let _ = Job::queued(&spec).unwrap();
    run_job(&spec, &Fdtd2d, &mut RunContext::detached())
}

/// A run at `cells` per wavelength to −60 dB.
fn run(project: &mut Project, cells: &str) -> Results<Array> {
    run_setup(
        project,
        SolverSetup::new("fdtd_2d")
            .with("cells_per_wavelength", cells)
            .with("min_cell_size", "0.01")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-60"),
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

/// The project's default Gaussian, as a function of time.
fn gaussian() -> impl FnMut(f64) -> f64 {
    let mut waveform = Waveform::gaussian(1e9, 10e9);
    move |t| waveform.value(t).unwrap()
}

/// The largest difference between a probe's signal and `expected`, scaled
/// by `share`, delayed by `delay` s.
fn probe_error(results: &Results<Array>, index: usize, share: f64, delay: f64) -> f64 {
    let mut expected = gaussian();
    let (start, step, values) = signal(results, index);
    values
        .iter()
        .enumerate()
        .map(|(n, value)| (value - share * expected(start + n as f64 * step - delay)).abs())
        .fold(0.0, f64::max)
}

#[test]
fn a_normal_plane_wave_crosses_vacuum_unchanged_in_both_systems() {
    // E along y (TE_y), then along x (TM_y).
    for (psi, component, other) in [
        ("90", Component::Y, Component::X),
        ("0", Component::X, Component::Y),
    ] {
        let mut project = project("10", "100", Boundary::Periodic, Boundary::Open);
        plane_wave(&mut project, "0", psi);
        probe(&mut project, ProbeField::E, component, ("5", "20"));
        probe(&mut project, ProbeField::E, component, ("2", "80"));
        probe(&mut project, ProbeField::E, other, ("5", "50"));
        let results = run(&mut project, "30");
        for (index, z) in [(0, 20e-3), (1, 80e-3)] {
            let error = probe_error(&results, index, 1.0, z / C_0);
            assert!(error < 0.01, "ψ {psi}: E at z = {z} m is off by {error}");
        }
        assert!(signal(&results, 2).2.iter().all(|value| *value == 0.0));
    }
}

#[test]
fn oblique_plane_waves_cross_vacuum_unchanged() {
    for theta in [30.0f64, 60.0] {
        for psi in ["90", "0"] {
            let mut project = project("100", "100", Boundary::Open, Boundary::Open);
            plane_wave(&mut project, &theta.to_string(), psi);
            let points = [("50", "50"), ("80", "70"), ("20", "85")];
            // E along y, or along θ̂ = (cos θ, 0, −sin θ).
            let (theta_rad, te) = (theta.to_radians(), psi == "90");
            let components: Vec<(Component, f64)> = if te {
                vec![(Component::Y, 1.0)]
            } else {
                vec![
                    (Component::X, theta_rad.cos()),
                    (Component::Z, -theta_rad.sin()),
                ]
            };
            for point in points {
                for (component, _) in &components {
                    probe(&mut project, ProbeField::E, *component, point);
                }
            }
            let results = run(&mut project, "30");
            let mut index = 0;
            for (x, z) in points {
                let (x, z) = (
                    x.parse::<f64>().unwrap() * 1e-3,
                    z.parse::<f64>().unwrap() * 1e-3,
                );
                // It reaches the extent at the origin.
                let delay = (theta_rad.sin() * x + theta_rad.cos() * z) / C_0;
                for (component, share) in &components {
                    let error = probe_error(&results, index, *share, delay);
                    assert!(
                        error < 0.02,
                        "θ {theta}, ψ {psi}: E{component:?} at ({x}, {z}) m is off by {error}"
                    );
                    index += 1;
                }
            }
        }
    }
}

#[test]
fn nothing_comes_back_from_the_pml_or_leaks_from_the_box() {
    for theta in ["0", "30", "60"] {
        let mut project = project("150", "150", Boundary::Open, Boundary::Open);
        plane_wave(&mut project, theta, "90");
        probe(&mut project, ProbeField::E, Component::Y, ("10", "10"));
        probe(&mut project, ProbeField::E, Component::Y, ("140", "140"));
        let results = run_setup(
            &mut project,
            SolverSetup::new("fdtd_2d")
                .with("cells_per_wavelength", "20")
                .with("min_cell_size", "0.01")
                .with_choice("stop", "duration")
                .with("duration", "6"),
        )
        .unwrap();
        for index in 0..2 {
            let (start, step, values) = signal(&results, index);
            // The pulse has left the domain after 2.5 ns.
            let after = values
                .iter()
                .enumerate()
                .filter(|(n, _)| start + *n as f64 * step > 2.5e-9)
                .map(|(_, value)| value.abs())
                .fold(0.0, f64::max);
            assert!(
                after < 1e-6,
                "θ {theta}: probe {index} sees {after} after the pulse"
            );
        }
    }
}

fn sqrt(z: Complex) -> Complex {
    Complex::cis(z.arg() / 2.0) * z.abs().sqrt()
}

/// The analytic field at `z` of a unit plane wave from z = 0 hitting a slab
/// of relative permittivity `eps` from `z1` to `z2` (m).
fn slab_field(frequency: f64, eps: Complex, z1: f64, z2: f64, z: f64) -> Complex {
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
    for (psi, component) in [("90", 1), ("0", 0)] {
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
        for frequency in ["3", "5", "8"] {
            monitor(
                &mut project,
                frequency,
                Some(Region {
                    min: Point::xz("5".into(), "0".into()),
                    max: Point::xz("5".into(), "100".into()),
                }),
            );
        }
        // The 2D step is below 1D's near-magic one, so the dispersion does
        // not cancel as it does in 1D: at 30 cells the standing wave before
        // the slab is 1.5 % off at 8 GHz, at 60 cells 0.65 %.
        let results = run(&mut project, "60");
        for (index, frequency) in [3e9, 5e9, 8e9].into_iter().enumerate() {
            let OutputData::FieldSnapshot(snapshot) = &results.outputs[index].data else {
                panic!("field snapshot expected");
            };
            let Grid::Rectilinear { z: Some(z), .. } = &snapshot.grid else {
                panic!("a rectilinear grid expected");
            };
            let values = complex(&[&snapshot.x, &snapshot.y][component].data).to_vec();
            let omega = 2.0 * PI * frequency;
            let eps = Complex::new(4.0, -0.2 / (omega * super::medium::EPS_0));
            let worst = real(&z.data)
                .iter()
                .zip(&values)
                .filter(|(z, _)| !(40e-3..=50e-3).contains(*z))
                .map(|(z, value)| (*value - slab_field(frequency, eps, 40e-3, 50e-3, *z)).abs())
                .fold(0.0, f64::max);
            assert!(worst < 0.01, "ψ {psi} at {frequency} Hz: off by {worst}");
        }
    }
}

/// Bessel's Jₙ(x), by the trapezoid rule over a period, which converges
/// exponentially.
fn bessel_j(n: i32, x: f64) -> f64 {
    let samples = 256;
    (0..samples)
        .map(|k| {
            let tau = 2.0 * PI * k as f64 / samples as f64;
            (n as f64 * tau - x * tau.sin()).cos()
        })
        .sum::<f64>()
        / samples as f64
}

/// Y₀(x) and Y₁(x) for x > 0 by their integrals (Simpson's rule), and Yₙ
/// from them by the upward recurrence, which is stable.
fn bessel_y(count: usize, x: f64) -> Vec<f64> {
    let simpson = |f: &dyn Fn(f64) -> f64, a: f64, b: f64, steps: usize| {
        let h = (b - a) / steps as f64;
        let inner: f64 = (1..steps)
            .map(|k| f(a + k as f64 * h) * if k % 2 == 1 { 4.0 } else { 2.0 })
            .sum();
        (f(a) + inner + f(b)) * h / 3.0
    };
    let order = |n: f64| {
        let first = simpson(&|t: f64| (x * t.sin() - n * t).sin(), 0.0, PI, 2000) / PI;
        let mut end = 1.0;
        while x * f64::sinh(end) - n * end < 60.0 {
            end += 0.5;
        }
        let second = simpson(
            &|t: f64| ((n * t).exp() + (n * PI).cos() * (-n * t).exp()) * (-x * t.sinh()).exp(),
            0.0,
            end,
            20_000,
        ) / PI;
        first - second
    };
    let mut y = vec![order(0.0), order(1.0)];
    for n in 1..count {
        let next = 2.0 * n as f64 / x * y[n] - y[n - 1];
        y.push(next);
    }
    y
}

/// The analytic E_y at (x, z) m of a unit plane wave along +z, E along y,
/// phase 0 at z = 0, around a cylinder along y of relative permittivity
/// `epsilon_r` and `radius` m at `center` (the series of Bessel functions,
/// e^{jωt}).
fn cylinder_field(
    frequency: f64,
    epsilon_r: f64,
    radius: f64,
    center: (f64, f64),
    (x, z): (f64, f64),
) -> Complex {
    const TERMS: usize = 24;
    let k0 = 2.0 * PI * frequency / C_0;
    let k1 = k0 * epsilon_r.sqrt();
    let (dx, dz) = (x - center.0, z - center.1);
    let rho = dx.hypot(dz);
    // The angle from the direction of travel.
    let angle = dx.atan2(dz);
    let j = |n: i32, x: f64| bessel_j(n, x);
    let dj = |n: i32, x: f64| (j(n - 1, x) - j(n + 1, x)) / 2.0;
    let y0 = bessel_y(TERMS + 2, k0 * radius);
    let h0 = |n: i32| Complex::new(j(n, k0 * radius), -y0[n as usize]);
    let dh0 = |n: i32| {
        let below = if n == 0 { -y0[1] } else { y0[n as usize - 1] };
        Complex::new(dj(n, k0 * radius), -(below - y0[n as usize + 1]) / 2.0)
    };
    let y_rho = (rho > 0.0).then(|| bessel_y(TERMS + 2, k0 * rho));
    let mut total = Complex::ZERO;
    for n in 0..TERMS as i32 {
        let (j0, dj0) = (j(n, k0 * radius), dj(n, k0 * radius));
        let (j1, dj1) = (j(n, k1 * radius), dj(n, k1 * radius));
        // The scattered wave's coefficient, from continuous E_y and ∂E_y/∂ρ.
        let a = Complex::new(k1 * dj1 * j0 - k0 * dj0 * j1, 0.0)
            / (dh0(n) * (k0 * j1) - h0(n) * (k1 * dj1));
        let radial = if rho < radius {
            // Inside: c = (J0 + a H0) / J1.
            (Complex::new(j0, 0.0) + a * h0(n)) * (j(n, k1 * rho) / j1)
        } else {
            let y = y_rho.as_ref().expect("outside the axis");
            Complex::new(j(n, k0 * rho), 0.0) + a * Complex::new(j(n, k0 * rho), -y[n as usize])
        };
        let weight = if n == 0 { 1.0 } else { 2.0 };
        total += Complex::cis(-PI / 2.0 * n as f64) * radial * (weight * (n as f64 * angle).cos());
    }
    Complex::cis(-k0 * center.1) * total
}

/// The largest error of E_y at `frequency` against the series along the
/// lines through the cylinder's center, at `cells` per wavelength.
fn cylinder_error(cells: &str, subpixel: &str, frequency: f64) -> f64 {
    let mut project = project("100", "100", Boundary::Open, Boundary::Open);
    let rod = material(&mut project, "4", "0");
    project
        .create_object(ObjectInput::new(
            "rod",
            rod,
            Shape::Circle {
                center: Point::xz("50".into(), "50".into()),
                radius: "10".into(),
            },
        ))
        .unwrap();
    plane_wave(&mut project, "0", "90");
    monitor(&mut project, &(frequency / 1e9).to_string(), None);
    let results = run_setup(
        &mut project,
        SolverSetup::new("fdtd_2d")
            .with("cells_per_wavelength", cells)
            .with("min_cell_size", "0.01")
            .with("subpixel", subpixel)
            .with_choice("stop", "energy_decay")
            .with("level_db", "-60"),
    )
    .unwrap();
    let OutputData::FieldSnapshot(snapshot) = &results.outputs[0].data else {
        panic!("field snapshot expected");
    };
    let Grid::Rectilinear {
        x: Some(x),
        z: Some(z),
        ..
    } = &snapshot.grid
    else {
        panic!("a rectilinear grid expected");
    };
    let (x, z) = (real(&x.data), real(&z.data));
    let values = complex(&snapshot.y.data);
    let nearest = |line: &[f64], at: f64| {
        (0..line.len())
            .min_by(|&a, &b| (line[a] - at).abs().total_cmp(&(line[b] - at).abs()))
            .unwrap()
    };
    let (ci, ck) = (nearest(x, 50e-3), nearest(z, 50e-3));
    let points = (0..z.len())
        .map(|k| (ci, k))
        .chain((0..x.len()).map(|i| (i, ck)))
        .step_by(2);
    points
        .map(|(i, k)| {
            let expected = cylinder_field(frequency, 4.0, 10e-3, (50e-3, 50e-3), (x[i], z[k]));
            (values[i * z.len() + k] - expected).abs()
        })
        .fold(0.0, f64::max)
}

#[test]
fn a_dielectric_cylinder_scatters_as_the_series_says_and_averaging_converges() {
    // Measured: averaged 0.69 %, 0.14 %, 0.064 % at 10, 20, 40 cells;
    // staircased 1.5 %, 1.5 %, 0.12 %, as the rod's outline happens to
    // fall on the cells.
    let averaged = [
        cylinder_error("10", "8", 3e9),
        cylinder_error("20", "8", 3e9),
    ];
    let staircased = cylinder_error("20", "1", 3e9);
    assert!(averaged[1] < 0.003, "averaged off by {averaged:?}");
    let order = (averaged[0] / averaged[1]).log2();
    assert!(
        order > 1.5,
        "averaged errors {averaged:?} converge at order {order}"
    );
    assert!(
        staircased > 3.0 * averaged[1],
        "staircased {staircased} against averaged {}",
        averaged[1]
    );
}

#[test]
fn a_conductor_reflects_everything_in_both_systems() {
    for (psi, component) in [("90", 1), ("0", 0)] {
        let mut project = project("10", "100", Boundary::Periodic, Boundary::Open);
        project
            .create_object(ObjectInput::new(
                "sheet",
                MaterialId(1),
                Shape::rectangle(("0", "50"), ("10", "60")),
            ))
            .unwrap();
        plane_wave(&mut project, "0", psi);
        monitor(
            &mut project,
            "5",
            Some(Region {
                min: Point::xz("5".into(), "0".into()),
                max: Point::xz("5".into(), "100".into()),
            }),
        );
        let results = run(&mut project, "60");
        let OutputData::FieldSnapshot(snapshot) = &results.outputs[0].data else {
            panic!("field snapshot expected");
        };
        let Grid::Rectilinear { z: Some(z), .. } = &snapshot.grid else {
            panic!("a rectilinear grid expected");
        };
        let values = complex(&[&snapshot.x, &snapshot.y][component].data);
        let k = 2.0 * PI * 5e9 / C_0;
        let worst = real(&z.data)
            .iter()
            .zip(values)
            .map(|(&z, value)| {
                let expected = if z < 50e-3 {
                    Complex::cis(-k * z) - Complex::cis(-k * (100e-3 - z))
                } else {
                    Complex::ZERO
                };
                (*value - expected).abs()
            })
            .fold(0.0, f64::max);
        assert!(worst < 0.01, "ψ {psi}: off by {worst}");
    }
}

#[test]
fn the_mesh_of_a_conductor_gives_finite_values() {
    let mut project = project("10", "100", Boundary::Periodic, Boundary::Open);
    project
        .create_object(ObjectInput::new(
            "sheet",
            MaterialId(1),
            Shape::rectangle(("0", "50"), ("10", "60")),
        ))
        .unwrap();
    plane_wave(&mut project, "0", "90");
    let results = run_setup(
        &mut project,
        SolverSetup::new("fdtd_2d")
            .with_choice("stop", "duration")
            .with("duration", "0.01")
            .with_diagnostic("mesh"),
    )
    .unwrap();
    let mesh = &results.diagnostics[0];
    let per = real(&mesh.arrays["cells_per_wavelength"].array.data);
    // JSON has no infinity: one would fail the mesher's answer.
    assert!(per.iter().all(|value| value.is_finite() && *value > 0.0));
}

#[test]
fn a_plane_wave_cannot_enter_through_a_wall() {
    let mut project = project("100", "100", Boundary::Open, Boundary::Electric);
    plane_wave(&mut project, "30", "90");
    probe(&mut project, ProbeField::E, Component::Y, ("50", "50"));
    let setup = project
        .create_setup(SetupInput {
            name: "td".into(),
            setup: SolverSetup::new("fdtd_2d"),
        })
        .unwrap();
    let error = JobSpec::new(&project, setup, None).unwrap_err();
    assert!(
        format!("{error:?}").contains("enters through z_min"),
        "{error:?}"
    );
}

/// A normal material of `epsilon_r` with nothing else.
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

fn named(project: &mut Project, name: &str, material: NormalMaterial<String>) -> MaterialId {
    project
        .create_material(MaterialInput {
            name: name.into(),
            preview_color: None,
            kind: MaterialKind::Normal(material),
        })
        .unwrap()
}

/// The 10 mm periodic cell of the slab tests, a slab of `slab` from 40 to
/// 50 mm, and monitors along the middle at 3, 5 and 8 GHz.
fn slab_cell(slab: NormalMaterial<String>, psi: &str) -> Project {
    let mut project = project("10", "100", Boundary::Periodic, Boundary::Open);
    let slab = named(&mut project, "slab", slab);
    project
        .create_object(ObjectInput::new(
            "slab",
            slab,
            Shape::rectangle(("0", "40"), ("10", "50")),
        ))
        .unwrap();
    plane_wave(&mut project, "0", psi);
    for frequency in ["3", "5", "8"] {
        monitor(
            &mut project,
            frequency,
            Some(Region {
                min: Point::xz("5".into(), "0".into()),
                max: Point::xz("5".into(), "100".into()),
            }),
        );
    }
    project
}

/// Monitor `index`'s component (0 for x, 1 for y) along z, with z in m.
fn along_z(results: &Results<Array>, index: usize, component: usize) -> Vec<(f64, Complex)> {
    let OutputData::FieldSnapshot(snapshot) = &results.outputs[index].data else {
        panic!("field snapshot expected");
    };
    let Grid::Rectilinear { z: Some(z), .. } = &snapshot.grid else {
        panic!("a rectilinear grid expected");
    };
    let values = complex(&[&snapshot.x, &snapshot.y][component].data);
    real(&z.data)
        .iter()
        .copied()
        .zip(values.iter().copied())
        .collect()
}

#[test]
fn dispersive_slabs_reflect_and_transmit_as_the_analytic_slab() {
    use crate::data::material::DispersionTerm;
    let lorentz = NormalMaterial {
        electric_dispersion: vec![DispersionTerm::Lorentz {
            delta: "2".into(),
            resonance_frequency: "12".into(),
            damping: "1".into(),
        }],
        ..normal("2")
    };
    let drude = NormalMaterial {
        electric_dispersion: vec![DispersionTerm::Drude {
            plasma_frequency: "5".into(),
            collision_frequency: "1".into(),
        }],
        ..normal("4")
    };
    let (w0, gamma, wp, nu) = (
        2.0 * PI * 12e9,
        2.0 * PI * 1e9,
        2.0 * PI * 5e9,
        2.0 * PI * 1e9,
    );
    let lorentz_eps = |w: f64| {
        Complex::new(2.0, 0.0)
            + Complex::new(2.0 * w0 * w0, 0.0) / Complex::new(w0 * w0 - w * w, w * gamma)
    };
    let drude_eps =
        |w: f64| Complex::new(4.0, 0.0) - Complex::new(wp * wp, 0.0) / Complex::new(w * w, -w * nu);
    type Permittivity<'a> = dyn Fn(f64) -> Complex + 'a;
    let cases: [(&str, NormalMaterial<String>, &Permittivity<'_>); 2] = [
        ("Lorentz", lorentz, &lorentz_eps),
        ("Drude", drude, &drude_eps),
    ];
    for (name, slab, eps) in cases {
        for (psi, component) in [("90", 1), ("0", 0)] {
            let mut project = slab_cell(slab.clone(), psi);
            let results = run(&mut project, "60");
            for (index, frequency) in [3e9, 5e9, 8e9].into_iter().enumerate() {
                let eps = eps(2.0 * PI * frequency);
                let worst = along_z(&results, index, component)
                    .into_iter()
                    .filter(|(z, _)| !(40e-3..=50e-3).contains(z))
                    .map(|(z, value)| (value - slab_field(frequency, eps, 40e-3, 50e-3, z)).abs())
                    .fold(0.0, f64::max);
                assert!(
                    worst < 0.015,
                    "{name}, ψ {psi} at {frequency} Hz: off by {worst}"
                );
            }
        }
    }
}

#[test]
fn a_sudden_permittivity_switch_splits_a_pulse_as_d_and_b_continuity_say() {
    // As in 1D: ε_r jumps from 1 to 4 at 2 ns in 100–1900 mm while the
    // pulse is inside, so it splits into E_f = (ε₁/ε₂ + n₁/n₂)/2 = 0.375
    // and E_b = (ε₁/ε₂ − n₁/n₂)/2 = −0.125 of the incident E.
    for (psi, component) in [("90", Component::Y), ("0", Component::X)] {
        let mut project = project("2", "2000", Boundary::Periodic, Boundary::Open);
        let switched = named(
            &mut project,
            "switched",
            normal("2.5 + 1.5 * tanh(($t - 2) / 0.005)"),
        );
        project
            .create_object(ObjectInput::new(
                "switched",
                switched,
                Shape::rectangle(("0", "100"), ("2", "1900")),
            ))
            .unwrap();
        plane_wave(&mut project, "0", psi);
        probe(&mut project, ProbeField::E, component, ("1", "200"));
        probe(&mut project, ProbeField::E, component, ("1", "800"));
        let results = run_setup(
            &mut project,
            SolverSetup::new("fdtd_2d")
                .with("cells_per_wavelength", "30")
                .with("min_cell_size", "0.01")
                .with_choice("stop", "duration")
                .with("duration", "4.8"),
        )
        .unwrap();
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
        assert!(
            (incident - 1.0).abs() < 0.01,
            "ψ {psi}: incident peak {incident}"
        );
        let backward = peak(0, 2.5e-9, 4.8e-9) / incident;
        let forward = peak(1, 2.5e-9, 4.8e-9) / incident;
        assert!((forward - 0.375).abs() < 0.01, "ψ {psi}: forward {forward}");
        assert!(
            (backward - 0.125).abs() < 0.01,
            "ψ {psi}: backward {backward}"
        );
    }
}

#[test]
fn a_graded_slab_runs_alike_fixed_and_general() {
    // ε_r rising across the slab: varying in space only, it is fixed; the
    // same with a `$t` that changes nothing takes the general update.
    let graded = "2 + 2 * ($z - 40) / 10";
    let mut results = Vec::new();
    for epsilon_r in [graded.to_owned(), format!("{graded} + 0 * $t")] {
        let mut project = slab_cell(normal(&epsilon_r), "90");
        results.push(run(&mut project, "40"));
    }
    for index in 0..3 {
        let (fixed, general) = (
            along_z(&results[0], index, 1),
            along_z(&results[1], index, 1),
        );
        let worst = fixed
            .iter()
            .zip(&general)
            .map(|((_, a), (_, b))| (*a - *b).abs())
            .fold(0.0, f64::max);
        assert!(
            worst < 0.005,
            "monitor {index}: fixed and general differ by {worst}"
        );
    }
}

#[test]
fn a_dispersive_material_may_not_reach_an_open_face() {
    use crate::data::material::DispersionTerm;
    let mut project = project("10", "100", Boundary::Periodic, Boundary::Open);
    let water = named(
        &mut project,
        "water",
        NormalMaterial {
            electric_dispersion: vec![DispersionTerm::Debye {
                delta: "74".into(),
                relaxation_time: "0.008".into(),
            }],
            ..normal("5")
        },
    );
    project
        .create_object(ObjectInput::new(
            "water",
            water,
            Shape::rectangle(("0", "60"), ("10", "100")),
        ))
        .unwrap();
    plane_wave(&mut project, "0", "90");
    let error = run_setup(&mut project, SolverSetup::new("fdtd_2d")).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("material 'water' reaches the open z_max face"),
        "{error}"
    );
}

#[test]
fn a_uniaxial_slab_gives_each_system_its_own_permittivity() {
    use crate::data::material::{Anisotropy, AxisProperties};
    let along = |epsilon_r: &str| AxisProperties {
        epsilon_r: Some(epsilon_r.into()),
        mu_r: None,
        sigma: None,
        sigma_m: None,
    };
    let slab = NormalMaterial {
        anisotropy: Some(Anisotropy {
            x: along("2"),
            y: along("4"),
            // At normal incidence nothing points along z.
            z: along("9"),
        }),
        ..normal("1")
    };
    for (psi, component, epsilon_r) in [("90", 1, 4.0), ("0", 0, 2.0)] {
        let mut project = slab_cell(slab.clone(), psi);
        let results = run(&mut project, "60");
        for (index, frequency) in [3e9, 5e9, 8e9].into_iter().enumerate() {
            let eps = Complex::new(epsilon_r, 0.0);
            let worst = along_z(&results, index, component)
                .into_iter()
                .filter(|(z, _)| !(40e-3..=50e-3).contains(z))
                .map(|(z, value)| (value - slab_field(frequency, eps, 40e-3, 50e-3, z)).abs())
                .fold(0.0, f64::max);
            assert!(worst < 0.01, "ψ {psi} at {frequency} Hz: off by {worst}");
        }
    }
}

/// E behind 50 mm of χ⁽²⁾ or χ⁽³⁾ (ε_r 1) that a 3 GHz tone burst of 10
/// cycles crosses at normal incidence, E at ψ: `(step, values)`.
fn behind_a_nonlinear_slab(
    chi2: Option<&str>,
    chi3: Option<&str>,
    psi: &str,
    component: Component,
) -> Result<(f64, Vec<f64>), JobError> {
    use crate::data::{
        material::Nonlinear,
        signal::{SignalInput, SignalKind},
    };
    let mut project = project("2", "100", Boundary::Periodic, Boundary::Open);
    let slab = named(
        &mut project,
        "slab",
        NormalMaterial {
            nonlinear: (chi2.is_some() || chi3.is_some()).then(|| Nonlinear {
                chi2: chi2.map(Into::into),
                chi3: chi3.map(Into::into),
            }),
            ..normal("1")
        },
    );
    project
        .create_object(ObjectInput::new(
            "slab",
            slab,
            Shape::rectangle(("0", "20"), ("2", "70")),
        ))
        .unwrap();
    let burst = project
        .create_signal(SignalInput {
            name: "burst".into(),
            kind: SignalKind::ToneBurst {
                frequency: "3".into(),
                cycles: "10".into(),
            },
        })
        .unwrap();
    plane_wave(&mut project, "0", psi);
    project
        .update_excitation(
            crate::data::excitation::ExcitationId(0),
            crate::data::excitation::ExcitationPatch {
                signal: Some(burst),
                ..Default::default()
            },
        )
        .unwrap();
    probe(&mut project, ProbeField::E, component, ("1", "90"));
    let results = run_setup(
        &mut project,
        SolverSetup::new("fdtd_2d")
            .with("cells_per_wavelength", "40")
            .with("min_cell_size", "0.01")
            .with_choice("stop", "duration")
            .with("duration", "6"),
    )?;
    let (_, step, values) = signal(&results, 0);
    Ok((step, values))
}

#[test]
fn nonlinear_slabs_generate_harmonics_as_the_weak_field_solution_says() {
    for (psi, component) in [("90", Component::Y), ("0", Component::X)] {
        let (step, linear) = behind_a_nonlinear_slab(None, None, psi, component).unwrap();
        // As in 1D: phase matched in ε_r = 1, a weak nonlinearity adds
        // −(L/2c) d/dt (χ⁽²⁾E² + χ⁽³⁾E³) of the passing wave.
        for (chi2, chi3) in [(Some("1e-3"), None), (None, Some("1e-3"))] {
            let (_, nonlinear) = behind_a_nonlinear_slab(chi2, chi3, psi, component).unwrap();
            let (two, three) = (
                chi2.map_or(0.0, |value| value.parse().unwrap()),
                chi3.map_or(0.0, |value| value.parse::<f64>().unwrap()),
            );
            let polarization = |e: f64| two * e * e + three * e * e * e;
            let scale = -50e-3 / (2.0 * C_0);
            let expected: Vec<f64> = (1..linear.len() - 1)
                .map(|n| {
                    scale * (polarization(linear[n + 1]) - polarization(linear[n - 1]))
                        / (2.0 * step)
                })
                .collect();
            let peak = expected
                .iter()
                .fold(0.0f64, |peak, value| peak.max(value.abs()));
            let error = (1..linear.len() - 1)
                .map(|n| (nonlinear[n] - linear[n] - expected[n - 1]).abs())
                .fold(0.0, f64::max)
                / peak;
            assert!(peak > 1e-3, "{peak}");
            assert!(
                error < 0.01,
                "ψ {psi}, χ2 {chi2:?} χ3 {chi3:?}: off by {error} of {peak}"
            );
        }
    }
}

#[test]
fn a_nonlinear_material_refuses_a_run_of_both_systems() {
    let error = behind_a_nonlinear_slab(None, Some("1e-3"), "45", Component::X).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("drive E along y or in the plane"),
        "{error}"
    );
}

#[test]
fn a_lorentz_slab_loses_what_its_polarization_current_says() {
    use crate::data::material::DispersionTerm;
    // A broad resonance near 5 GHz, so its loss is large there. (A Drude
    // term keeps a static polarization after the pulse, which a run's
    // phasor of P picks up from wherever it stops.)
    let slab = NormalMaterial {
        electric_dispersion: vec![DispersionTerm::Lorentz {
            delta: "1".into(),
            resonance_frequency: "6".into(),
            damping: "3".into(),
        }],
        ..normal("3")
    };
    let mut project = slab_cell(slab, "90");
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: "loss at 5".into(),
            kind: OutputKind::FieldMonitor {
                field: MonitorField::PowerLossDensity,
                at: Sampling::Frequency {
                    frequency: "5".into(),
                },
                region: Some(Region {
                    min: Point::xz("5".into(), "0".into()),
                    max: Point::xz("5".into(), "100".into()),
                }),
                precision: Default::default(),
            },
        })
        .unwrap();
    let results = run(&mut project, "60");
    let OutputData::ScalarSnapshot(loss) = &results.outputs[3].data else {
        panic!("a scalar snapshot expected");
    };
    // Losses come only from the polarization current jωP, P = ε₀χ(ω)E:
    // ½ωε₀(−Im ε)|E|² on average.
    let omega = 2.0 * PI * 5e9;
    let (w0, gamma) = (2.0 * PI * 6e9, 2.0 * PI * 3e9);
    let chi = Complex::new(w0 * w0, 0.0) / Complex::new(w0 * w0 - omega * omega, omega * gamma);
    let mut inside = 0;
    for ((z, e), loss) in along_z(&results, 1, 1).iter().zip(real(&loss.values.data)) {
        if !(39e-3..=51e-3).contains(z) {
            assert!(loss.abs() < 1e-12, "a loss of {loss} at z = {z}");
        }
        // Away from the faces, where the dual cells straddle them.
        if !(41e-3..=49e-3).contains(z) {
            continue;
        }
        inside += 1;
        let expected = 0.5 * omega * super::medium::EPS_0 * -chi.im * e.abs().powi(2);
        assert!(
            (loss / expected - 1.0).abs() < 0.02,
            "{loss} W/m³ at z = {z}, expected {expected}"
        );
    }
    assert!(inside > 5, "{inside} points inside");
}

#[test]
fn the_materials_diagnostic_marks_general_points() {
    use crate::data::material::DispersionTerm;
    let slab = NormalMaterial {
        electric_dispersion: vec![DispersionTerm::Debye {
            delta: "2".into(),
            relaxation_time: "0.02".into(),
        }],
        ..normal("3")
    };
    let mut project = slab_cell(slab, "90");
    let results = run_setup(
        &mut project,
        SolverSetup::new("fdtd_2d")
            .with("cells_per_wavelength", "20")
            .with("min_cell_size", "0.01")
            .with_choice("stop", "duration")
            .with("duration", "0.1")
            .with_diagnostic("materials"),
    )
    .unwrap();
    let diagnostic = &results.diagnostics[0];
    let array = |name: &str| real(&diagnostic.arrays[name].array.data).to_vec();
    let (z, eps, general) = (array("z_ey"), array("eps_r_ey"), array("general_ey"));
    let rows = z.len();
    for (k, eps) in eps.iter().enumerate() {
        let (z, general) = (z[k % rows], general[k] == 1.0);
        if (40.5e-3..=49.5e-3).contains(&z) {
            assert!(general && (eps - 3.0).abs() < 1e-12, "ε_r {eps} at z = {z}");
        } else if !(39.5e-3..=50.5e-3).contains(&z) {
            assert!(
                !general && (eps - 1.0).abs() < 1e-12,
                "ε_r {eps} at z = {z}"
            );
        }
    }
    // H sees no dispersion.
    assert!(array("general_hx").iter().all(|&general| general == 0.0));
}

/// A waveguide port on `face` with eigenmodes `modes`, over `region` if
/// given.
fn eigen_port(
    project: &mut Project,
    name: &str,
    face: Face,
    modes: &[(System, u32)],
    region: Option<(&str, &str)>,
) {
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: name.into(),
            signal: None,
            kind: ExcitationKind::WaveguidePort {
                direction: None,
                face,
                region: region.map(|(start, end)| {
                    PortRegion::Span(Span {
                        start: start.into(),
                        end: end.into(),
                    })
                }),
                modes: modes
                    .iter()
                    .map(|&(system, number)| Mode::Eigenmode {
                        voltage: None,
                        current: None,
                        system: Some(system),
                        number,
                    })
                    .collect(),
                reference_impedance: None,
                reference_plane: None,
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

/// The run's S-matrix: (frequencies, terminals, S[f][i][j] flattened).
fn s_matrix(results: &Results<Array>) -> (Vec<f64>, usize, Vec<Complex>) {
    let OutputData::SMatrix(matrix) = &results
        .outputs
        .iter()
        .find(|output| matches!(output.data, OutputData::SMatrix(_)))
        .expect("an S-matrix")
        .data
    else {
        unreachable!()
    };
    (
        real(&matrix.frequencies.data).to_vec(),
        matrix.terminals.len(),
        complex(&matrix.values.data).to_vec(),
    )
}

/// A sheet across z at 30 mm over the cell's width, of `material`.
fn sheet_across(project: &mut Project, material: MaterialId, thickness: Option<&str>) {
    use odezva_core::data::{
        geometry::Axis,
        node::{NodeInput, NodeKind},
    };
    project
        .create_node(NodeInput::new(
            "sheet",
            NodeKind::Sheet {
                axis: Axis::Z,
                at: "30".into(),
                material: Some(material),
                profile: Shape::Box {
                    min: Point::new(Some("0".into()), None, None),
                    max: Point::new(Some("10".into()), None, None),
                    bevels: Vec::new(),
                },
                thickness: thickness.map(Into::into),
            },
        ))
        .unwrap();
}

fn lossy_metal(project: &mut Project, sigma: &str) -> MaterialId {
    use odezva_core::data::material::lossy_metal::LossyMetal;
    project
        .create_material(MaterialInput {
            name: format!("metal σ {sigma}"),
            preview_color: None,
            kind: MaterialKind::LossyMetal(LossyMetal {
                sigma: sigma.into(),
                mu_r: "1".into(),
            }),
        })
        .unwrap()
}

#[test]
fn a_resistive_sheet_passes_two_thirds_at_its_free_space_impedance() {
    // σ·t = 1/η₀: T = 2/(2 + η₀ σ t) = 2/3 and R = −1/3 at every
    // frequency, t far below the skin depth.
    let eta_0 = (super::medium::MU_0 / super::medium::EPS_0).sqrt();
    let sigma = 1e4;
    let thickness = 1.0 / (eta_0 * sigma) * 1e3;
    for system in [System::TeY, System::TmY] {
        let mut project = project("10", "60", Boundary::Periodic, Boundary::Open);
        let metal = lossy_metal(&mut project, &sigma.to_string());
        sheet_across(&mut project, metal, Some(&thickness.to_string()));
        eigen_port(&mut project, "in", Face::ZMin, &[(system, 1)], None);
        eigen_port(&mut project, "out", Face::ZMax, &[(system, 1)], None);
        s_parameters(&mut project);
        let results = run(&mut project, "30");
        let (frequencies, n, s) = s_matrix(&results);
        assert_eq!(n, 2);
        let mut worst: f64 = 0.0;
        for k in 0..frequencies.len() {
            let (s11, s21) = (s[k * 4], s[k * 4 + 2]);
            worst = worst
                .max((s21.abs() - 2.0 / 3.0).abs())
                .max((s11.abs() - 1.0 / 3.0).abs());
        }
        assert!(worst < 0.01, "{system:?}: off by {worst}");
    }
}

#[test]
fn a_pec_sheet_reflects_all() {
    for system in [System::TeY, System::TmY] {
        let mut project = project("10", "60", Boundary::Periodic, Boundary::Open);
        sheet_across(&mut project, MaterialId(1), None);
        eigen_port(&mut project, "in", Face::ZMin, &[(system, 1)], None);
        eigen_port(&mut project, "out", Face::ZMax, &[(system, 1)], None);
        s_parameters(&mut project);
        let results = run(&mut project, "20");
        let (frequencies, _, s) = s_matrix(&results);
        for k in 0..frequencies.len() {
            let (s11, s21) = (s[k * 4], s[k * 4 + 2]);
            assert!(s21.abs() < 1e-3, "{system:?}: S21 {}", s21.abs());
            assert!(
                (s11.abs() - 1.0).abs() < 1e-3,
                "{system:?}: S11 {}",
                s11.abs()
            );
        }
    }
}

#[test]
fn a_mirror_copies_a_port_to_the_opposite_face() {
    use odezva_core::data::{
        anchors::Placing,
        excitation::Terminal,
        geometry::Axis,
        node::{ExcitationCopies, NodeInput, NodeKind},
        object::Shape,
    };
    let system = [(System::TmY, 1)];
    let mut copied = project("10", "60", Boundary::Periodic, Boundary::Open);
    let glass = material(&mut copied, "4", "0");
    let mut mirror = NodeInput::new(
        "pair",
        NodeKind::Mirror {
            axis: Axis::Z,
            origin: Some(Point::z("30".into())),
        },
    )
    .with_children(vec![NodeInput::object(
        "block",
        glass,
        Shape::rectangle(("0", "20"), ("10", "24")),
    )]);
    mirror.excitations = ExcitationCopies::Copy;
    let pair = copied.create_node(mirror).unwrap();
    let port = copied
        .create_excitation(ExcitationInput {
            placing: Placing {
                parent: Some(pair.into()),
                gap: false,
                ..Placing::default()
            },
            name: "port".into(),
            signal: None,
            kind: ExcitationKind::WaveguidePort {
                direction: None,
                face: Face::ZMin,
                region: None,
                modes: vec![Mode::Eigenmode {
                    voltage: None,
                    current: None,
                    system: Some(System::TmY),
                    number: 1,
                }],
                reference_impedance: None,
                reference_plane: None,
            },
        })
        .unwrap();
    s_parameters(&mut copied);
    // The same mirrored blocks with the two ports written out.
    let mut written = project("10", "60", Boundary::Periodic, Boundary::Open);
    let glass = material(&mut written, "4", "0");
    written
        .create_node(
            NodeInput::new(
                "pair",
                NodeKind::Mirror {
                    axis: Axis::Z,
                    origin: Some(Point::z("30".into())),
                },
            )
            .with_children(vec![NodeInput::object(
                "block",
                glass,
                Shape::rectangle(("0", "20"), ("10", "24")),
            )]),
        )
        .unwrap();
    eigen_port(&mut written, "in", Face::ZMin, &system, None);
    eigen_port(&mut written, "out", Face::ZMax, &system, None);
    s_parameters(&mut written);
    let written = run(&mut written, "20");
    let copied = run(&mut copied, "20");
    assert_eq!(
        s_matrix_data(&copied).terminals,
        [Terminal::of(port, 0, 0), Terminal::of(port, 1, 0)]
    );
    let ((_, n, a), (_, _, b)) = (s_matrix(&copied), s_matrix(&written));
    assert_eq!(n, 2);
    let worst = a
        .iter()
        .zip(&b)
        .map(|(a, b)| (*a - *b).abs())
        .fold(0.0, f64::max);
    assert!(worst < 1e-9, "off by {worst}");
}

#[test]
fn a_periodic_cell_of_vacuum_passes_its_floquet_order_unchanged() {
    for system in [System::TeY, System::TmY] {
        let mut project = project("10", "60", Boundary::Periodic, Boundary::Open);
        eigen_port(&mut project, "in", Face::ZMin, &[(system, 1)], None);
        eigen_port(&mut project, "out", Face::ZMax, &[(system, 1)], None);
        s_parameters(&mut project);
        let results = run(&mut project, "20");
        let (frequencies, n, s) = s_matrix(&results);
        assert_eq!(n, 2);
        let mut worst: (f64, f64, f64) = (0.0, 0.0, 0.0);
        for (k, &f) in frequencies.iter().enumerate() {
            let at = |i: usize, j: usize| s[(k * n + i) * n + j];
            let phase = (at(1, 0) * Complex::cis(2.0 * PI * f * 0.06 / C_0)).arg();
            worst.0 = worst.0.max(at(0, 0).abs());
            worst.1 = worst.1.max((at(1, 0).abs() - 1.0).abs());
            worst.2 = worst.2.max(phase.abs());
        }
        assert!(worst.0 < 1e-3, "{system:?}: |S11| up to {}", worst.0);
        assert!(worst.1 < 1e-3, "{system:?}: |S21| off by up to {}", worst.1);
        // The grid's own dispersion at 20 cells per wavelength.
        assert!(
            worst.2 < 0.05,
            "{system:?}: S21's phase off by up to {}",
            worst.2
        );
    }
}

/// The ports diagnostic's β of terminal (excitation, mode), rad/m.
fn port_beta(results: &Results<Array>, excitation: usize, mode: usize) -> Vec<f64> {
    let diagnostic = results
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.id == "ports")
        .expect("a ports diagnostic");
    let array = &diagnostic.arrays[&format!("{excitation}.{mode}.beta")];
    real(&array.array.data).to_vec()
}

#[test]
fn a_straight_slab_guide_transmits_its_mode_with_the_solved_phase() {
    // An 8 mm core of εr 10 across 40 mm of vacuum, 60 mm long, 7–10 GHz.
    // One profile, the mode frequency's, measures well only near it.
    for (system, samples) in [(System::TmY, "5"), (System::TeY, "5"), (System::TeY, "1")] {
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
        let results = run_setup(
            &mut project,
            SolverSetup::new("fdtd_2d")
                .with("cells_per_wavelength", "20")
                .with("min_cell_size", "0.01")
                .with("port_mode_samples", samples)
                .with_choice("stop", "energy_decay")
                .with("level_db", "-60")
                .with_diagnostic("ports"),
        )
        .unwrap();
        let (frequencies, n, s) = s_matrix(&results);
        let beta = port_beta(&results, 0, 0);
        let (mut reflected, mut magnitude, mut phase): (f64, f64, f64) = (0.0, 0.0, 0.0);
        for k in 0..frequencies.len() {
            let at = |i: usize, j: usize| s[(k * n + i) * n + j];
            reflected = reflected.max(at(0, 0).abs());
            magnitude = magnitude.max((at(1, 0).abs() - 1.0).abs());
            phase = phase.max((at(1, 0) * Complex::cis(beta[k] * 0.06)).arg().abs());
        }
        // Profiles across the band measure what one profile cannot.
        let (limit, phase_limit) = if samples == "5" {
            (2e-3, 3e-3)
        } else {
            (1e-2, 1e-2)
        };
        assert!(
            reflected < limit,
            "{system:?} {samples}: |S11| up to {reflected}"
        );
        assert!(
            magnitude < limit,
            "{system:?} {samples}: |S21| off by up to {magnitude}"
        );
        assert!(
            phase < phase_limit,
            "{system:?} {samples}: S21's phase off by {phase}"
        );
    }
}

#[test]
fn a_parallel_plate_line_cuts_its_te_mode_off() {
    // Electric walls 20 mm apart: TE_y 1 cuts off at c / 40 mm = 7.49 GHz,
    // TM_y 1 is the TEM line. Across the cutoff the line rings there, which
    // never decays: the run warns, and S is checked apart, above it.
    let cutoff = C_0 / 0.04;
    let both = [(System::TmY, 1), (System::TeY, 1)];
    let line = |band: (&str, &str), mode_frequency: &str| {
        let mut project = project_in("20", "60", Boundary::Electric, Boundary::Open, band);
        eigen_port(&mut project, "in", Face::ZMin, &both, None);
        eigen_port(&mut project, "out", Face::ZMax, &both, None);
        s_parameters(&mut project);
        let results = run_setup(
            &mut project,
            SolverSetup::new("fdtd_2d")
                .with("cells_per_wavelength", "20")
                .with("min_cell_size", "0.01")
                .with("port_mode_frequency", mode_frequency)
                .with_choice("stop", "energy_decay")
                .with("level_db", "-60"),
        )
        .unwrap();
        let OutputData::SMatrix(matrix) = &results.outputs[0].data else {
            panic!("an S-matrix expected");
        };
        let cutoffs = matrix.cutoff_frequencies.clone();
        let (frequencies, n, s) = s_matrix(&results);
        (results.warnings, cutoffs, frequencies, n, s)
    };

    let (warnings, cutoffs, frequencies, n, s) = line(("1", "10"), "9");
    // Terminals in model order: in TM, in TE, out TM, out TE.
    assert_eq!(cutoffs.len(), 4);
    assert_eq!(cutoffs[0], 0.0);
    assert!((cutoffs[1] - cutoff).abs() < 5e-3 * cutoff, "{cutoffs:?}");
    assert!(
        warnings.iter().any(|warning| warning.contains("cuts off")),
        "{warnings:?}"
    );
    for (k, &f) in frequencies.iter().enumerate() {
        let at = |i: usize, j: usize| s[(k * n + i) * n + j];
        assert!(
            (at(2, 0).abs() - 1.0).abs() < 1e-3,
            "TEM at {f}: {}",
            at(2, 0).abs()
        );
        if f < cutoffs[1] {
            assert_eq!(at(3, 1).abs(), 0.0);
            assert_eq!(at(1, 1).abs(), 0.0);
        }
        // The systems do not couple.
        assert!(at(3, 0).abs() < 1e-6 && at(2, 1).abs() < 1e-6);
    }

    let (_, _, frequencies, n, s) = line(("9", "11"), "0");
    for (k, &f) in frequencies.iter().enumerate() {
        let at = |i: usize, j: usize| s[(k * n + i) * n + j];
        assert!(at(1, 1).abs() < 1e-3, "TE |S11| at {f}: {}", at(1, 1).abs());
        assert!(
            (at(3, 1).abs() - 1.0).abs() < 1e-3,
            "TE |S21| at {f}: {}",
            at(3, 1).abs()
        );
    }
}

#[test]
fn port_modes_are_surveyed_without_running_whatever_the_port_lists() {
    // An 8 mm core of εr 10 guides two TE modes at 8.5 GHz; the port lists
    // a seventh, which does not exist.
    let mut project = project_in("40", "60", Boundary::Open, Boundary::Open, ("7", "10"));
    let core = material(&mut project, "10", "0");
    project
        .create_object(ObjectInput::new(
            "core",
            core,
            Shape::rectangle(("16", "0"), ("24", "60")),
        ))
        .unwrap();
    eigen_port(&mut project, "in", Face::ZMin, &[(System::TeY, 7)], None);
    let setup = project
        .create_setup(SetupInput {
            name: "td".into(),
            setup: SolverSetup::new("fdtd_2d").with("cells_per_wavelength", "20"),
        })
        .unwrap();
    let spec = JobSpec::new(&project, setup, None).unwrap();
    let survey = crate::jobs::solver::port_modes_job(&spec, &Fdtd2d)
        .unwrap()
        .expect("the 2D FDTD solves port modes");
    let n_eff = real(&survey.arrays["0.te_y.n_eff"].array.data).to_vec();
    assert_eq!(n_eff.len(), 7 + 4);
    assert!(n_eff[0] > n_eff[1] && n_eff[1] > 1.0, "{n_eff:?}");
    // Below the cladding's index the rest are the walls' own modes.
    assert!(n_eff[2] < 1.0, "{n_eff:?}");
    let e = &survey.arrays["0.te_y.e"].array;
    let points = survey.arrays["0.te_y.position"].array.data.len();
    assert_eq!(e.shape, vec![11, points]);

    let error = run_job(&spec, &Fdtd2d, &mut RunContext::detached()).unwrap_err();
    assert!(error.to_string().contains("has no TE_y mode 7"), "{error}");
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

fn balance_of(results: &Results<Array>) -> &crate::jobs::results::EnergyBalance<Array> {
    results
        .outputs
        .iter()
        .find_map(|result| match &result.data {
            OutputData::EnergyBalance(balance) => Some(balance),
            _ => None,
        })
        .expect("an energy balance")
}

/// Row `row` of a `[rows, frequencies]` table.
fn row(table: &Array, row: usize) -> Vec<f64> {
    let count = table.shape[1];
    real(&table.data)[row * count..(row + 1) * count].to_vec()
}

/// A slab's reflection and transmission at normal incidence, e^{jωt}.
fn slab_rt(frequency: f64, eps: Complex, thickness: f64) -> (Complex, Complex) {
    let one = Complex::new(1.0, 0.0);
    let n = sqrt(eps);
    let r12 = (one - n) / (one + n);
    let delta = n * (2.0 * PI * frequency / C_0 * thickness);
    let phase = Complex::cis(-2.0 * delta.re) * (2.0 * delta.im).exp();
    let half = Complex::cis(-delta.re) * delta.im.exp();
    let denominator = one - r12 * r12 * phase;
    (
        r12 * (one - phase) / denominator,
        (one - r12 * r12) * half / denominator,
    )
}

#[test]
fn a_lossy_slab_balances_as_the_analytic_slab() {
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
        let results = run(&mut project, "60");
        let balance = balance_of(&results);
        let frequencies = real(&balance.frequencies.data);
        let incident = real(&balance.incident.data);
        let faces = &balance.face_names;
        let reflected = row(
            &balance.faces,
            faces.iter().position(|f| *f == Face::ZMin).unwrap(),
        );
        let transmitted = row(
            &balance.faces,
            faces.iter().position(|f| *f == Face::ZMax).unwrap(),
        );
        let absorbed = row(&balance.materials, 0);
        let residual = real(&balance.residual.data);
        let mut worst: f64 = 0.0;
        for (k, &frequency) in frequencies.iter().enumerate() {
            if !(2e9..=9e9).contains(&frequency) {
                continue;
            }
            let omega = 2.0 * PI * frequency;
            let eps = Complex::new(4.0, -0.2 / (omega * super::medium::EPS_0));
            let (r, t) = slab_rt(frequency, eps, 10e-3);
            let (r2, t2) = (r.abs().powi(2), t.abs().powi(2));
            let share = |power: f64| power / incident[k];
            worst = worst
                .max((share(reflected[k]) - r2).abs())
                .max((share(transmitted[k]) - t2).abs())
                .max((share(absorbed[k]) - (1.0 - r2 - t2)).abs())
                .max(share(residual[k]).abs());
        }
        assert!(worst < 0.01, "ψ {psi}: the balance is off by {worst}");
        let totals = balance.totals.as_ref().unwrap();
        assert!(
            totals.residual.abs() < 0.01 * totals.injected,
            "ψ {psi}: totals {totals:?}"
        );
    }
}

#[test]
fn a_plane_wave_through_an_empty_open_domain_leaves_as_it_came() {
    for psi in ["90", "0"] {
        let mut project = project("40", "40", Boundary::Open, Boundary::Open);
        plane_wave(&mut project, "30", psi);
        energy_balance(&mut project);
        let results = run(&mut project, "20");
        let balance = balance_of(&results);
        let incident = real(&balance.incident.data);
        let residual = real(&balance.residual.data);
        let scattered = real(&balance.scattered.as_ref().unwrap().data);
        let intensity = real(&balance.intensity.as_ref().unwrap().data);
        let frequencies = real(&balance.frequencies.data);
        for k in 0..incident.len() {
            if !(2e9..=9e9).contains(&frequencies[k]) {
                continue;
            }
            assert!(
                residual[k].abs() < 1e-3 * incident[k],
                "ψ {psi}: residual {} of {}",
                residual[k],
                incident[k]
            );
            assert!(
                scattered[k].abs() < 1e-3 * incident[k],
                "ψ {psi}: scattered {} of {}",
                scattered[k],
                incident[k]
            );
            // The aperture the wave crosses: 40 mm across x and z seen at
            // 30°, less the flux lines' cell inside each face.
            let aperture = incident[k] / intensity[k];
            let full = 0.04 * (30f64.to_radians().cos() + 30f64.to_radians().sin());
            assert!(
                aperture < full && aperture > 0.9 * full,
                "ψ {psi}: aperture {aperture} m of {full}"
            );
        }
    }
}

#[test]
fn a_straight_guide_balances_its_listed_mode() {
    for system in [System::TeY, System::TmY] {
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
        energy_balance(&mut project);
        let results = run_setup(
            &mut project,
            SolverSetup::new("fdtd_2d")
                .with("cells_per_wavelength", "20")
                .with("min_cell_size", "0.01")
                .with_choice("stop", "energy_decay")
                .with("level_db", "-60"),
        )
        .unwrap();
        let balance = balance_of(&results);
        let incident = real(&balance.incident.data);
        let through = row(&balance.ports, 1);
        let others = balance.other_modes.as_ref().expect("other modes");
        let residual = real(&balance.residual.data);
        for k in 0..incident.len() {
            let share = |power: f64| power / incident[k];
            // What the launch puts in beyond the listed mode leaves through
            // the driven port (backward) and elsewhere (forward).
            assert!(
                share(through[k]) > 0.95 && share(through[k]) < 1.002,
                "{system:?}: through {}",
                share(through[k])
            );
            let driven = row(others, 0)[k];
            assert!(
                share(driven) > -2e-3,
                "{system:?}: driven other modes {driven}"
            );
            assert!(
                share(residual[k]).abs() < 5e-3,
                "{system:?}: residual {}",
                share(residual[k])
            );
        }
        // One profile launched across the band: purest at the mode
        // frequency, in the middle.
        let middle = incident.len() / 2;
        assert!(
            1.0 - through[middle] / incident[middle] < 2e-3,
            "{system:?}: impurity at the mode frequency {}",
            1.0 - through[middle] / incident[middle]
        );
    }
}

/// The scattering width of a cylinder along y of relative permittivity
/// `epsilon_r` and `radius` m, for a plane wave with E along y, m: from the
/// scattered wave's coefficients, (4/k) Σ |aₙ|² over n from −∞ to ∞, which
/// the optical theorem's −(4/k) Re Σ aₙ equals for a lossless one.
fn cylinder_width(frequency: f64, epsilon_r: f64, radius: f64) -> f64 {
    const TERMS: usize = 24;
    let k0 = 2.0 * PI * frequency / C_0;
    let k1 = k0 * epsilon_r.sqrt();
    let j = |n: i32, x: f64| bessel_j(n, x);
    let dj = |n: i32, x: f64| (j(n - 1, x) - j(n + 1, x)) / 2.0;
    let y0 = bessel_y(TERMS + 2, k0 * radius);
    let (mut squares, mut sum) = (0.0, 0.0);
    for n in 0..TERMS as i32 {
        let h0 = Complex::new(j(n, k0 * radius), -y0[n as usize]);
        let below = if n == 0 { -y0[1] } else { y0[n as usize - 1] };
        let dh0 = Complex::new(dj(n, k0 * radius), -(below - y0[n as usize + 1]) / 2.0);
        let (j0, dj0) = (j(n, k0 * radius), dj(n, k0 * radius));
        let (j1, dj1) = (j(n, k1 * radius), dj(n, k1 * radius));
        let a =
            Complex::new(k1 * dj1 * j0 - k0 * dj0 * j1, 0.0) / (dh0 * (k0 * j1) - h0 * (k1 * dj1));
        let weight = if n == 0 { 1.0 } else { 2.0 };
        squares += weight * a.abs().powi(2);
        sum += weight * a.re;
    }
    let (scattering, extinction) = (4.0 / k0 * squares, -4.0 / k0 * sum);
    assert!(
        (scattering - extinction).abs() < 1e-6 * scattering,
        "the series disagrees with itself: {scattering} and {extinction}"
    );
    scattering
}

#[test]
fn a_dielectric_cylinder_scatters_the_width_the_series_says() {
    let mut project = project("100", "100", Boundary::Open, Boundary::Open);
    let rod = material(&mut project, "4", "0");
    project
        .create_object(ObjectInput::new(
            "rod",
            rod,
            Shape::Circle {
                center: Point::xz("50".into(), "50".into()),
                radius: "10".into(),
            },
        ))
        .unwrap();
    plane_wave(&mut project, "0", "90");
    energy_balance(&mut project);
    let results = run_setup(
        &mut project,
        SolverSetup::new("fdtd_2d")
            .with("cells_per_wavelength", "30")
            .with("min_cell_size", "0.01")
            .with("balance_points", "11")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-60"),
    )
    .unwrap();
    let balance = balance_of(&results);
    let frequencies = real(&balance.frequencies.data);
    assert_eq!(frequencies.len(), 11);
    let scattered = real(&balance.scattered.as_ref().unwrap().data);
    let intensity = real(&balance.intensity.as_ref().unwrap().data);
    let incident = real(&balance.incident.data);
    let residual = real(&balance.residual.data);
    for (k, &frequency) in frequencies.iter().enumerate() {
        if !(2e9..=9e9).contains(&frequency) {
            continue;
        }
        let width = scattered[k] / intensity[k];
        let expected = cylinder_width(frequency, 4.0, 10e-3);
        assert!(
            (width / expected - 1.0).abs() < 0.02,
            "at {frequency} Hz: a width of {width} m, not {expected}"
        );
        assert!(
            residual[k].abs() < 2e-3 * incident[k],
            "at {frequency} Hz: residual {} of {}",
            residual[k],
            incident[k]
        );
    }
}

/// A parallel-plate line, walls 20 mm apart, 1–6 GHz, its TEM mode
/// through a slab of εr 100 that rings, with a probe in the slab.
fn ringing_line() -> Project {
    let mut project = project_in("20", "60", Boundary::Electric, Boundary::Open, ("1", "6"));
    let slab = material(&mut project, "100", "0");
    project
        .create_object(ObjectInput::new(
            "slab",
            slab,
            Shape::rectangle(("0", "25"), ("20", "35")),
        ))
        .unwrap();
    eigen_port(&mut project, "in", Face::ZMin, &[(System::TmY, 1)], None);
    eigen_port(&mut project, "out", Face::ZMax, &[(System::TmY, 1)], None);
    probe(&mut project, ProbeField::E, Component::X, ("10", "27"));
    s_parameters(&mut project);
    project
}

fn cavity_run(extrapolate: bool) -> Results<Array> {
    super::CHECK_SHARE.with(|share| share.set(f64::INFINITY));
    let setup = SolverSetup::new("fdtd_2d")
        .with("cells_per_wavelength", "15")
        .with("min_cell_size", "0.01")
        .with_choice("stop", "energy_decay")
        .with("level_db", "-100");
    let setup = if extrapolate {
        setup
            .with_choice("extrapolate", "on")
            .with("extrapolation_db", "-60")
    } else {
        setup
    };
    run_setup(&mut ringing_line(), setup).unwrap()
}

#[test]
fn extrapolation_stops_a_ringing_line_early_with_the_same_spectra() {
    let (full, short) = (cavity_run(false), cavity_run(true));
    assert!(short.warnings.is_empty(), "{:?}", short.warnings);
    let (long, brief) = (signal(&full, 0).2.len(), signal(&short, 0).2.len());
    assert!(brief * 2 < long, "stopped after {brief} of {long} samples");
    let ((_, n, expected), (_, _, found)) = (s_matrix(&full), s_matrix(&short));
    assert_eq!(n, 2);
    let worst = expected
        .iter()
        .zip(&found)
        .map(|(a, b)| (*a - *b).abs())
        .fold(0.0, f64::max);
    assert!(worst < 2e-3, "the S-parameters moved by {worst}");
}

#[test]
fn port_signals_follow_the_mode_through_a_matched_line() {
    // The TEM line between walls passes the wave unchanged: what leaves
    // the far port is what came in, a little under 60 mm later, since the
    // ports measure a few cells inside their faces.
    let mut project = project_in("20", "60", Boundary::Electric, Boundary::Open, ("1", "6"));
    eigen_port(&mut project, "in", Face::ZMin, &[(System::TmY, 1)], None);
    eigen_port(&mut project, "out", Face::ZMax, &[(System::TmY, 1)], None);
    let results = run_setup(
        &mut project,
        SolverSetup::new("fdtd_2d")
            .with("cells_per_wavelength", "20")
            .with("min_cell_size", "0.01")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-60")
            .with_diagnostic("port_signals"),
    )
    .unwrap();
    let signals = results
        .diagnostics
        .iter()
        .filter(|result| result.id == "port_signals")
        .collect::<Vec<_>>();
    assert_eq!(signals.len(), 2, "one per driving port");
    let arrays = &signals[0].arrays;
    let array = |name: &str| real(&arrays[name].array.data).to_vec();
    let (time, incident) = (array("time"), array("incident"));
    let keys: Vec<_> = arrays.keys().collect();
    let through = keys
        .iter()
        .filter(|key| key.starts_with("outgoing."))
        .map(|key| array(key))
        .max_by(|a, b| {
            let peak = |v: &Vec<f64>| v.iter().fold(0.0f64, |m, x| m.max(x.abs()));
            peak(a).total_cmp(&peak(b))
        })
        .unwrap();
    let peak_at = |values: &[f64]| {
        (0..values.len())
            .max_by(|&a, &b| values[a].abs().total_cmp(&values[b].abs()))
            .unwrap()
    };
    let (a, b) = (peak_at(&incident), peak_at(&through));
    let delay = time[b] - time[a];
    let expected = 0.06 / C_0;
    assert!(
        delay > 0.75 * expected && delay < expected,
        "the peak arrives after {delay} s, not {expected}"
    );
    let ratio = through[b].abs() / incident[a].abs();
    assert!((ratio - 1.0).abs() < 0.02, "the peak's ratio is {ratio}");
}

/// A slab guide of εr 10 along z, its core `width` mm wide about x = 20,
/// from z = `start` to `end` mm.
fn core(project: &mut Project, material: MaterialId, width: f64, (start, end): (&str, &str)) {
    let (low, high) = (20.0 - width / 2.0, 20.0 + width / 2.0);
    project
        .create_object(ObjectInput::new(
            format!("core {start}–{end}"),
            material,
            Shape::rectangle((&*low.to_string(), start), (&*high.to_string(), end)),
        ))
        .unwrap();
}

#[test]
fn a_step_between_two_slab_widths_conserves_power() {
    let mut project = project_in("40", "60", Boundary::Open, Boundary::Open, ("7", "10"));
    let material = material(&mut project, "10", "0");
    core(&mut project, material, 8.0, ("0", "30"));
    core(&mut project, material, 2.0, ("30", "60"));
    eigen_port(&mut project, "in", Face::ZMin, &[(System::TeY, 1)], None);
    eigen_port(&mut project, "out", Face::ZMax, &[(System::TeY, 1)], None);
    s_parameters(&mut project);
    energy_balance(&mut project);
    let results = run_setup(
        &mut project,
        SolverSetup::new("fdtd_2d")
            .with("cells_per_wavelength", "20")
            .with("min_cell_size", "0.01")
            .with("balance_points", "1001")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-60"),
    )
    .unwrap();
    let (frequencies, n, s) = s_matrix(&results);
    let balance = balance_of(&results);
    assert_eq!(real(&balance.frequencies.data), &frequencies[..]);
    let incident = real(&balance.incident.data);
    let others = balance.other_modes.as_ref().unwrap();
    let faces = &balance.faces;
    let residual = real(&balance.residual.data);
    let mut lost: f64 = 0.0;
    for k in 0..frequencies.len() {
        // Driven from port 1: what the listed modes take, against what
        // the balance says leaves elsewhere.
        let at = |i: usize| s[(k * n + i) * n].abs().powi(2);
        let listed = at(0) + at(1);
        let elsewhere = (0..2).map(|port| row(others, port)[k]).sum::<f64>()
            + (0..faces.shape[0])
                .map(|face| row(faces, face)[k])
                .sum::<f64>();
        lost = lost.max(1.0 - listed);
        assert!(
            listed < 1.002,
            "at {} Hz: |S11|² + |S21|² = {listed}",
            frequencies[k]
        );
        assert!(
            (listed + elsewhere / incident[k] - 1.0).abs() < 0.01,
            "at {} Hz: {listed} listed, {} elsewhere",
            frequencies[k],
            elsewhere / incident[k]
        );
        assert!(residual[k].abs() < 0.005 * incident[k]);
    }
    // The narrower core holds its mode less tightly: the step radiates.
    assert!(lost > 0.01, "the step loses only {lost}");
}

#[test]
fn moving_the_reference_planes_matches_a_shorter_guide() {
    let guide = |length: &str, plane: Option<&str>| {
        let mut project = project_in("40", length, Boundary::Open, Boundary::Open, ("7", "10"));
        let material = material(&mut project, "10", "0");
        core(&mut project, material, 8.0, ("0", length));
        for (name, face) in [("in", Face::ZMin), ("out", Face::ZMax)] {
            project
                .create_excitation(ExcitationInput {
                    placing: Default::default(),
                    name: name.into(),
                    signal: None,
                    kind: ExcitationKind::WaveguidePort {
                        direction: None,
                        face,
                        region: None,
                        modes: vec![Mode::Eigenmode {
                            voltage: None,
                            current: None,
                            system: Some(System::TeY),
                            number: 1,
                        }],
                        reference_impedance: None,
                        reference_plane: plane.map(Into::into),
                    },
                })
                .unwrap();
        }
        s_parameters(&mut project);
        run(&mut project, "20")
    };
    // 5 mm inward at each end of 70 mm: 60 mm between the planes.
    let (moved, short) = (guide("70", Some("-5")), guide("60", None));
    let ((frequencies, n, moved), (_, _, short)) = (s_matrix(&moved), s_matrix(&short));
    let worst = (0..frequencies.len())
        .map(|k| (moved[k * n * n + 2] - short[k * n * n + 2]).abs())
        .fold(0.0, f64::max);
    assert!(worst < 5e-3, "S21 differs by up to {worst}");
}

/// The reflection and transmission of layers (εr, thickness m) between
/// vacuum on both sides at normal incidence, by transfer matrices.
fn layers_rt(frequency: f64, layers: &[(f64, f64)]) -> (Complex, Complex) {
    let k0 = 2.0 * PI * frequency / C_0;
    let one = Complex::new(1.0, 0.0);
    // The matrix taking (E, ηH) at the far side to the near side.
    let mut m = [[one, Complex::ZERO], [Complex::ZERO, one]];
    for &(epsilon, thickness) in layers {
        let n = epsilon.sqrt();
        let delta = k0 * n * thickness;
        let (c, s) = (
            Complex::new(delta.cos(), 0.0),
            Complex::new(0.0, delta.sin()),
        );
        let layer = [[c, s * (1.0 / n)], [s * n, c]];
        m = [
            [
                m[0][0] * layer[0][0] + m[0][1] * layer[1][0],
                m[0][0] * layer[0][1] + m[0][1] * layer[1][1],
            ],
            [
                m[1][0] * layer[0][0] + m[1][1] * layer[1][0],
                m[1][0] * layer[0][1] + m[1][1] * layer[1][1],
            ],
        ];
    }
    let denominator = m[0][0] + m[0][1] + m[1][0] + m[1][1];
    (
        (m[0][0] + m[0][1] - m[1][0] - m[1][1]) / denominator,
        Complex::new(2.0, 0.0) / denominator,
    )
}

/// The largest difference between S of a Bragg mirror in a periodic cell
/// at `cells` per wavelength and its layers' transfer matrices.
fn bragg_error(cells: &str) -> f64 {
    // Five pairs of εr 4 and 1, a quarter wave at 7.5 GHz each, between
    // ports on the faces of a periodic cell: its Floquet order 0 is the
    // 1D line.
    let quarter = |epsilon: f64| C_0 / 7.5e9 / 4.0 / epsilon.sqrt() * 1e3;
    let (high, low) = (quarter(4.0), quarter(1.0));
    let mut project = project_in("5", "100", Boundary::Periodic, Boundary::Open, ("5", "10"));
    let dense = material(&mut project, "4", "0");
    let mut z = 20.0;
    let mut layers = Vec::new();
    for pair in 0..5 {
        project
            .create_object(ObjectInput::new(
                format!("layer {pair}"),
                dense,
                Shape::rectangle(("0", &*z.to_string()), ("5", &*(z + high).to_string())),
            ))
            .unwrap();
        layers.push((4.0, high * 1e-3));
        layers.push((1.0, low * 1e-3));
        z += high + low;
    }
    layers.pop();
    let end = (z - low) * 1e-3;
    eigen_port(&mut project, "in", Face::ZMin, &[(System::TeY, 1)], None);
    eigen_port(&mut project, "out", Face::ZMax, &[(System::TeY, 1)], None);
    s_parameters(&mut project);
    let results = run_setup(
        &mut project,
        SolverSetup::new("fdtd_2d")
            .with("cells_per_wavelength", cells)
            .with("min_cell_size", "0.01")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-60"),
    )
    .unwrap();
    let (frequencies, n, s) = s_matrix(&results);
    let mut worst: f64 = 0.0;
    for (k, &frequency) in frequencies.iter().enumerate() {
        // Referred to the faces: the layers start 20 mm in and end
        // 100 mm − `end` before the far face.
        let (r, t) = layers_rt(frequency, &layers);
        let k0 = 2.0 * PI * frequency / C_0;
        let r = r * Complex::cis(-2.0 * k0 * 0.02);
        let t = t * Complex::cis(-k0 * (0.02 + 0.1 - end));
        worst = worst
            .max((s[k * n * n] - r).abs())
            .max((s[k * n * n + 2] - t).abs());
    }
    worst
}

#[test]
fn a_bragg_mirror_in_a_periodic_cell_converges_to_its_layers() {
    // The band edges are steep, so errors show there most. The layers'
    // faces are mesh lines on a graded mesh, where a node's dual cell has
    // unequal halves: sampled as one, its fill was off by up to 1/16 and
    // the error 0.10 at 60 cells; each half sampled on its own, 0.019.
    let (coarse, fine) = (bragg_error("60"), bragg_error("120"));
    assert!(
        coarse < 0.025,
        "S differs from the layers' by up to {coarse}"
    );
    assert!(fine < 0.01, "S differs from the layers' by up to {fine}");
}

#[test]
fn a_ring_resonator_rings_where_its_guide_says() {
    // A ring of εr 12, 3.5 mm wide about a 14.25 mm radius, 0.75 mm from a
    // bus of the same width; 8–12 GHz, where both carry one TE_y mode.
    let mut project = project_in("90", "70", Boundary::Open, Boundary::Open, ("8", "12"));
    let core = material(&mut project, "12", "0");
    project
        .create_object(ObjectInput::new(
            "bus",
            core,
            Shape::rectangle(("25", "0"), ("28.5", "70")),
        ))
        .unwrap();
    project
        .create_object(ObjectInput::new(
            "ring",
            core,
            Shape::Ring {
                center: Point::xz("45.25".into(), "35".into()),
                inner_radius: "12.5".into(),
                outer_radius: "16".into(),
                start_angle: None,
                end_angle: None,
            },
        ))
        .unwrap();
    eigen_port(&mut project, "in", Face::ZMin, &[(System::TeY, 1)], None);
    eigen_port(&mut project, "out", Face::ZMax, &[(System::TeY, 1)], None);
    probe(&mut project, ProbeField::E, Component::Y, ("59.5", "35"));
    s_parameters(&mut project);
    // The ring rings long: the spectra are completed from its modes.
    super::CHECK_SHARE.with(|share| share.set(f64::INFINITY));
    let results = run_setup(
        &mut project,
        SolverSetup::new("fdtd_2d")
            .with("cells_per_wavelength", "20")
            .with("min_cell_size", "0.01")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-80")
            .with_choice("extrapolate", "on")
            .with("extrapolation_db", "-60")
            .with_diagnostic("ports"),
    )
    .unwrap();
    assert!(results.warnings.is_empty(), "{:?}", results.warnings);
    let (frequencies, n, s) = s_matrix(&results);
    let beta = port_beta(&results, 0, 0);
    let through: Vec<f64> = (0..frequencies.len())
        .map(|k| s[(k * n + 1) * n].abs().powi(2))
        .collect();
    // The dips of |S21|² deeper than 1 %, each with its width at half its
    // depth.
    let mut dips = Vec::new();
    for k in 1..frequencies.len() - 1 {
        if through[k] < through[k - 1] && through[k] <= through[k + 1] && through[k] < 0.99 {
            let half = (1.0 + through[k]) / 2.0;
            let edge = |direction: isize| {
                let mut j = k as isize;
                while j > 0 && (j as usize) < frequencies.len() - 1 && through[j as usize] < half {
                    j += direction;
                }
                frequencies[j as usize]
            };
            dips.push((frequencies[k], edge(1) - edge(-1)));
        }
    }
    // The ring's own resonances, from the probe in it after the pulse.
    let (_, step, values) = signal(&results, 1);
    let band = crate::jobs::resonances::Span {
        start: 8e9,
        end: 12e9,
    };
    let rings = crate::jobs::resonances::fit_time_signal(&values, 0.0, step, band, 3e-9).unwrap();
    let strongest = rings
        .resonances
        .iter()
        .filter_map(|ring| ring.amplitude)
        .fold(0.0, f64::max);
    let rings: Vec<_> = rings
        .resonances
        .iter()
        .filter(|ring| ring.amplitude.unwrap() > 0.01 * strongest)
        .collect();
    assert!(dips.len() >= 3, "dips {dips:?}");
    // Each dip is a resonance of the ring, as wide as its decay says.
    for &(frequency, width) in &dips {
        let ring = rings
            .iter()
            .min_by(|a, b| {
                (a.frequency - frequency)
                    .abs()
                    .total_cmp(&(b.frequency - frequency).abs())
            })
            .unwrap();
        assert!(
            (ring.frequency / frequency - 1.0).abs() < 2e-3,
            "a dip at {frequency} Hz, the nearest resonance at {}",
            ring.frequency
        );
        let expected = ring.frequency / ring.q;
        assert!(
            (width / expected - 1.0).abs() < 0.1,
            "the dip at {frequency} Hz is {width} Hz wide, its resonance {expected} Hz"
        );
    }
    // Neighbors lie a free spectral range c/(n_g L) apart, n_g the bus's
    // group index from its solved β(f), L the ring's center line. The bend
    // pushes the mode outward and lengthens its path, by about 5 % here.
    let group = |f: f64| {
        let k = frequencies
            .iter()
            .position(|&g| g >= f)
            .unwrap()
            .clamp(1, frequencies.len() - 2);
        C_0 * (beta[k + 1] - beta[k - 1]) / (2.0 * PI * (frequencies[k + 1] - frequencies[k - 1]))
    };
    for pair in rings.windows(2) {
        let middle = (pair[0].frequency + pair[1].frequency) / 2.0;
        let expected = C_0 / (group(middle) * 2.0 * PI * 14.25e-3);
        let range = pair[1].frequency - pair[0].frequency;
        assert!(
            range < expected && range > 0.9 * expected,
            "neighbors {range} Hz apart, the straight guide says {expected}"
        );
    }
}

fn conductor(project: &mut Project, name: &str, kind: MaterialKind<String>) -> MaterialId {
    project
        .create_material(MaterialInput {
            name: name.into(),
            preview_color: None,
            kind,
        })
        .unwrap()
}

/// The scattering width of a perfectly conducting cylinder of `radius` m,
/// m: E along its axis (`along`), or H.
fn pec_width(frequency: f64, radius: f64, along: bool) -> f64 {
    const TERMS: usize = 24;
    let k = 2.0 * PI * frequency / C_0;
    let x = k * radius;
    let j = |n: i32| bessel_j(n, x);
    let y = bessel_y(TERMS + 2, x);
    let (mut sum, mut extinction) = (0.0, 0.0);
    for n in 0..TERMS as i32 {
        let below = if n == 0 { -y[1] } else { y[n as usize - 1] };
        // E along the axis vanishes on the wall; H along it has no normal
        // derivative there.
        let (num, den) = if along {
            (j(n), Complex::new(j(n), -y[n as usize]))
        } else {
            let dj = (j(n - 1) - j(n + 1)) / 2.0;
            (dj, Complex::new(dj, -(below - y[n as usize + 1]) / 2.0))
        };
        let a = Complex::new(-num, 0.0) / den;
        let weight = if n == 0 { 1.0 } else { 2.0 };
        sum += weight * a.abs().powi(2);
        extinction += weight * a.re;
    }
    assert!(
        (sum + extinction).abs() < 1e-6 * sum,
        "the series disagrees with itself: {sum} and {}",
        -extinction
    );
    4.0 / k * sum
}

/// The largest relative error of a conducting cylinder's scattering width
/// over 2–9 GHz, E along y (`along`) or in the plane, at `cells` per
/// wavelength with `subpixel` samples.
fn pec_cylinder_error(along: bool, cells: &str, subpixel: &str) -> f64 {
    let mut project = project("100", "100", Boundary::Open, Boundary::Open);
    let metal = conductor(&mut project, "pec", MaterialKind::Pec);
    project
        .create_object(ObjectInput::new(
            "rod",
            metal,
            Shape::Circle {
                center: Point::xz("50".into(), "50".into()),
                radius: "10".into(),
            },
        ))
        .unwrap();
    plane_wave(&mut project, "0", if along { "90" } else { "0" });
    energy_balance(&mut project);
    let results = run_setup(
        &mut project,
        SolverSetup::new("fdtd_2d")
            .with("cells_per_wavelength", cells)
            .with("min_cell_size", "0.01")
            .with("subpixel", subpixel)
            .with("balance_points", "15")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-60"),
    )
    .unwrap();
    let balance = balance_of(&results);
    let frequencies = real(&balance.frequencies.data);
    let scattered = real(&balance.scattered.as_ref().unwrap().data);
    let intensity = real(&balance.intensity.as_ref().unwrap().data);
    frequencies
        .iter()
        .enumerate()
        .filter(|(_, f)| (2e9..=9e9).contains(*f))
        .map(|(k, &f)| {
            let e = scattered[k] / intensity[k] / pec_width(f, 10e-3, along) - 1.0;
            e.abs()
        })
        .fold(0.0, f64::max)
}

#[test]
fn conducting_cylinders_scatter_the_width_the_series_says() {
    // H along the axis: the cut cells' contours bring the staircase's 27 %
    // and 11 % at 15 and 30 cells per wavelength to 1 % and 0.7 %.
    let (coarse, fine) = (
        pec_cylinder_error(false, "15", "8"),
        pec_cylinder_error(false, "30", "8"),
    );
    let staircase = pec_cylinder_error(false, "30", "1");
    assert!(
        coarse < 0.015 && fine < 0.01,
        "H along y: {coarse} and {fine}"
    );
    assert!(
        staircase > 5.0 * fine,
        "H along y: the staircase's {staircase}"
    );
    // E along the axis: the distance to the wall, with nodes a wall passes
    // near held at 0, brings the staircase's 5.5 % to 2.6 % and 0.67 %
    // (5 % and 2 % while those distances were floored).
    let (coarse, fine) = (
        pec_cylinder_error(true, "15", "8"),
        pec_cylinder_error(true, "30", "8"),
    );
    let staircase = pec_cylinder_error(true, "30", "1");
    eprintln!("E along y: {coarse:.2e} and {fine:.2e}, the staircase {staircase:.2e}");
    assert!(
        coarse < 0.035 && fine < 0.01,
        "E along y: {coarse} and {fine}"
    );
    assert!(
        staircase > 5.0 * fine,
        "E along y: the staircase's {staircase}"
    );
}

#[test]
fn a_lossy_metal_plate_absorbs_what_its_surface_impedance_says() {
    let eta = (super::medium::MU_0 / super::medium::EPS_0).sqrt();
    // Grid-aligned faces: what the plate absorbs, 1.5 % and 0.02 % of what
    // comes in, within 1 % of 1 − |R|² in both systems.
    for sigma in [1e4, 5.8e7] {
        for psi in ["90", "0"] {
            let mut project = project("10", "100", Boundary::Periodic, Boundary::Open);
            let metal = conductor(
                &mut project,
                "metal",
                MaterialKind::LossyMetal(crate::data::material::lossy_metal::LossyMetal {
                    sigma: sigma.to_string(),
                    mu_r: "1".into(),
                }),
            );
            project
                .create_object(ObjectInput::new(
                    "plate",
                    metal,
                    Shape::rectangle(("0", "50"), ("10", "60")),
                ))
                .unwrap();
            plane_wave(&mut project, "0", psi);
            energy_balance(&mut project);
            let results = run(&mut project, "30");
            let balance = balance_of(&results);
            let frequencies = real(&balance.frequencies.data);
            let incident = real(&balance.incident.data);
            let absorbed = row(&balance.materials, 0);
            let residual = real(&balance.residual.data);
            for (k, &frequency) in frequencies.iter().enumerate() {
                if !(2e9..=9e9).contains(&frequency) {
                    continue;
                }
                let z =
                    crate::data::material::lossy_metal::surface_impedance(sigma, 1.0, frequency);
                let r = (z - Complex::new(eta, 0.0)) / (z + Complex::new(eta, 0.0));
                let expected = 1.0 - r.abs().powi(2);
                let found = absorbed[k] / incident[k];
                assert!(
                    (found / expected - 1.0).abs() < 0.01,
                    "σ {sigma}, ψ {psi} at {frequency} Hz: absorbs {found}, not {expected}"
                );
                assert!(
                    residual[k].abs() < 1e-3 * incident[k],
                    "σ {sigma}, ψ {psi} at {frequency} Hz: residual {}",
                    residual[k] / incident[k]
                );
            }
        }
    }
}

#[test]
fn tilted_walls_stay_stable_over_a_long_run() {
    // A square turned by 17° cuts cells and edges at every share; its
    // floors keep the uncut time step. Over some 10⁵ steps the field
    // decays and never grows back.
    let corners = |center: (f64, f64)| {
        (0..4)
            .map(|k| {
                let angle = 17f64.to_radians() + k as f64 * PI / 2.0;
                let (x, z) = (center.0 + 9.0 * angle.cos(), center.1 + 9.0 * angle.sin());
                Point::xz(x.to_string(), z.to_string())
            })
            .collect::<Vec<_>>()
    };
    for (psi, component) in [("90", Component::Y), ("0", Component::X)] {
        let mut project = project("30", "100", Boundary::Periodic, Boundary::Open);
        let pec = conductor(&mut project, "pec", MaterialKind::Pec);
        let metal = conductor(
            &mut project,
            "metal",
            MaterialKind::LossyMetal(crate::data::material::lossy_metal::LossyMetal {
                sigma: "1e4".into(),
                mu_r: "1".into(),
            }),
        );
        for (name, material, center) in [("pec", pec, (15.0, 35.0)), ("metal", metal, (15.0, 65.0))]
        {
            project
                .create_object(ObjectInput::new(
                    name,
                    material,
                    Shape::polygon(corners(center)),
                ))
                .unwrap();
        }
        plane_wave(&mut project, "0", psi);
        probe(&mut project, ProbeField::E, component, ("15", "50"));
        let results = run_setup(
            &mut project,
            SolverSetup::new("fdtd_2d")
                .with("cells_per_wavelength", "20")
                .with("min_cell_size", "0.01")
                .with_choice("stop", "duration")
                .with("duration", "300"),
        )
        .unwrap();
        let (_, _, values) = signal(&results, 0);
        let peak = values.iter().fold(0.0, |m: f64, v| m.max(v.abs()));
        let tail = values[values.len() * 9 / 10..]
            .iter()
            .fold(0.0, |m: f64, v| m.max(v.abs()));
        assert!(values.len() > 50_000, "only {} steps", values.len());
        assert!(
            tail < 1e-6 * peak,
            "ψ {psi}: the tail holds {} of the peak",
            tail / peak
        );
    }
}

/// |R|² and |T|² of a lossless slab of `eps` and `thickness` m at
/// `frequency`, for a wave at sin θ = `sine`, E along the slab (`te`) or
/// in the plane of incidence.
fn oblique_slab(frequency: f64, eps: f64, thickness: f64, sine: f64, te: bool) -> (f64, f64) {
    let one = Complex::new(1.0, 0.0);
    let cosine = (1.0 - sine * sine).sqrt();
    let q = (eps - sine * sine).sqrt();
    // The ratio of the slab's wave admittance along z to vacuum's.
    let ratio = if te { q / cosine } else { eps / q * cosine };
    let ratio = Complex::new(ratio, 0.0);
    let r12 = (one - ratio) / (one + ratio);
    let delta = 2.0 * PI * frequency / C_0 * thickness * q;
    let phase = Complex::cis(-2.0 * delta);
    let r = r12 * (one - phase) / (one - r12 * r12 * phase);
    let r2 = r.abs().powi(2);
    (r2, 1.0 - r2)
}

#[test]
fn an_oblique_slab_in_a_bloch_cell_reflects_as_fresnel_says_at_each_frequencys_angle() {
    // The wavenumber along x is kept at the center frequency, 6.5 GHz, at
    // 20°: at f the wave crosses at sin θ = sin 20° · 6.5 GHz / f, from 34°
    // at 4 GHz to 14° at 9 GHz.
    for psi in ["90", "0"] {
        let mut project = project_in("10", "100", Boundary::Periodic, Boundary::Open, ("4", "9"));
        let slab = material(&mut project, "4", "0");
        project
            .create_object(ObjectInput::new(
                "slab",
                slab,
                Shape::rectangle(("0", "40"), ("10", "50")),
            ))
            .unwrap();
        plane_wave(&mut project, "20", psi);
        energy_balance(&mut project);
        let results = run(&mut project, "40");
        assert!(
            results
                .warnings
                .iter()
                .any(|warning| warning.contains("33.8° at 4.0000 GHz")),
            "{:?}",
            results.warnings
        );
        let balance = balance_of(&results);
        let frequencies = real(&balance.frequencies.data);
        let incident = real(&balance.incident.data);
        let faces = &balance.face_names;
        let face = |name: Face| {
            row(
                &balance.faces,
                faces.iter().position(|f| *f == name).unwrap(),
            )
        };
        let (reflected, transmitted) = (face(Face::ZMin), face(Face::ZMax));
        let mut worst: f64 = 0.0;
        for (k, &frequency) in frequencies.iter().enumerate() {
            if !(4.2e9..=8.8e9).contains(&frequency) {
                continue;
            }
            let sine = 20f64.to_radians().sin() * 6.5e9 / frequency;
            let (r2, t2) = oblique_slab(frequency, 4.0, 10e-3, sine, psi == "90");
            let (r, t) = (reflected[k] / incident[k], transmitted[k] / incident[k]);
            worst = worst.max((r - r2).abs()).max((t - t2).abs());
        }
        assert!(worst < 0.008, "ψ {psi}: off by {worst}");
    }
}

#[test]
fn an_oblique_slab_in_a_bloch_cell_stays_right_at_steep_angles_and_fine_cells() {
    // At 45° and 63.4°, the validation's c17: what the slab scatters
    // reaches the PML at those angles, which must take it whatever the
    // cells.
    for (angle, psi, cells) in [
        ("45", "90", "40"),
        ("45", "90", "160"),
        ("45", "0", "160"),
        ("63.435", "90", "40"),
        ("63.435", "90", "160"),
        ("63.435", "0", "160"),
    ] {
        let mut project = project_in("1", "46", Boundary::Periodic, Boundary::Open, ("9", "11"));
        let slab = material(&mut project, "4", "0");
        project
            .create_object(ObjectInput::new(
                "slab",
                slab,
                Shape::rectangle(("0", "20"), ("1", "26")),
            ))
            .unwrap();
        plane_wave(&mut project, angle, psi);
        energy_balance(&mut project);
        let results = run(&mut project, cells);
        let balance = balance_of(&results);
        let frequencies = real(&balance.frequencies.data);
        let incident = real(&balance.incident.data);
        let faces = &balance.face_names;
        let face = |name: Face| {
            row(
                &balance.faces,
                faces.iter().position(|f| *f == name).unwrap(),
            )
        };
        let (reflected, transmitted) = (face(Face::ZMin), face(Face::ZMax));
        let sine0: f64 = angle.parse::<f64>().unwrap().to_radians().sin();
        let mut worst: f64 = 0.0;
        for (k, &frequency) in frequencies.iter().enumerate() {
            // Near grazing the PML takes waves less well: the check stays
            // within 5° of the angle at the center.
            let sine = sine0 * 10e9 / frequency;
            if !(9.2e9..=10.8e9).contains(&frequency)
                || (sine.asin() - sine0.asin()).abs() > 5f64.to_radians()
            {
                continue;
            }
            let (r2, t2) = oblique_slab(frequency, 4.0, 6e-3, sine, psi == "90");
            let (r, t) = (reflected[k] / incident[k], transmitted[k] / incident[k]);
            worst = worst.max((r - r2).abs()).max((t - t2).abs());
        }
        eprintln!("{angle}° ψ {psi}, {cells} cells per wavelength: off by {worst:.2e}");
        assert!(
            worst < 0.01,
            "{angle}° ψ {psi}, {cells} cells: off by {worst}"
        );
    }
}

#[test]
fn a_bloch_cell_with_guided_modes_below_its_cutoff_stays_stable() {
    // At 30° the slab guides modes below the 3.25 GHz cutoff, evanescent
    // in the PML, where they grew until the PML took a little matched
    // loss. They ring for good, as they should, but do not grow.
    let mut project = project_in("10", "100", Boundary::Periodic, Boundary::Open, ("4", "9"));
    let slab = material(&mut project, "4", "0");
    project
        .create_object(ObjectInput::new(
            "slab",
            slab,
            Shape::rectangle(("0", "40"), ("10", "50")),
        ))
        .unwrap();
    plane_wave(&mut project, "30", "0");
    probe(&mut project, ProbeField::E, Component::Z, ("5", "20"));
    let results = run_setup(
        &mut project,
        SolverSetup::new("fdtd_2d")
            .with("cells_per_wavelength", "40")
            .with("min_cell_size", "0.01")
            .with_choice("stop", "duration")
            .with("duration", "200"),
    )
    .unwrap();
    let (_, _, values) = signal(&results, 0);
    let peak =
        |range: std::ops::Range<usize>| values[range].iter().fold(0.0, |m: f64, v| m.max(v.abs()));
    let n = values.len();
    let (middle, end) = (peak(n * 4 / 10..n / 2), peak(n * 9 / 10..n));
    assert!(n > 100_000, "only {n} steps");
    assert!(end < 1.5 * middle, "grew from {middle} to {end}");
}

#[test]
fn a_lossless_grating_in_a_bloch_cell_keeps_power_as_its_orders_open() {
    // A 40 mm period opens the −1 order above about 5.3 GHz at 20°: what
    // the faces take, every order of both, adds up to what comes in. Its
    // guided-mode resonances ring long: the run goes to −80 dB.
    for psi in ["90", "0"] {
        let mut project = project_in("40", "100", Boundary::Periodic, Boundary::Open, ("4", "9"));
        let teeth = material(&mut project, "4", "0");
        project
            .create_object(ObjectInput::new(
                "tooth",
                teeth,
                Shape::rectangle(("10", "45"), ("30", "55")),
            ))
            .unwrap();
        plane_wave(&mut project, "20", psi);
        energy_balance(&mut project);
        let results = run_setup(
            &mut project,
            SolverSetup::new("fdtd_2d")
                .with("cells_per_wavelength", "25")
                .with("min_cell_size", "0.01")
                .with_choice("stop", "energy_decay")
                .with("level_db", "-80"),
        )
        .unwrap();
        let balance = balance_of(&results);
        let frequencies = real(&balance.frequencies.data);
        let incident = real(&balance.incident.data);
        let faces = &balance.face_names;
        let face = |name: Face| {
            row(
                &balance.faces,
                faces.iter().position(|f| *f == name).unwrap(),
            )
        };
        let (reflected, transmitted) = (face(Face::ZMin), face(Face::ZMax));
        let residual = real(&balance.residual.data);
        let mut worst: f64 = 0.0;
        for (k, &frequency) in frequencies.iter().enumerate() {
            if !(4.2e9..=8.8e9).contains(&frequency) {
                continue;
            }
            let total = (reflected[k] + transmitted[k]) / incident[k];
            worst = worst
                .max((total - 1.0).abs())
                .max((residual[k] / incident[k]).abs());
        }
        assert!(worst < 0.003, "ψ {psi}: power off by {worst}");
    }
}

/// An element of `circuit` from `position` to `end`, mm, or along y.
fn element_2d(
    project: &mut Project,
    name: &str,
    position: (&str, &str),
    end: Option<(&str, &str)>,
    circuit: crate::data::element::Circuit<String>,
) {
    project
        .create_element(crate::data::element::ElementInput {
            state: None,
            ports: Vec::new(),
            model: None,
            placing: Default::default(),
            name: name.into(),
            position: Point::xz(position.0.into(), position.1.into()),
            end: end.map(|(x, z)| Point::xz(x.into(), z.into())),
            circuit,
        })
        .unwrap();
}

/// A parallel-plate line, plates at x = 0 and 10 mm, along z over 60 mm,
/// with TEM ports at both ends: its characteristic impedance per metre
/// along y is η₀ d.
fn plate_line() -> Project {
    let mut project = project("10", "60", Boundary::Electric, Boundary::Open);
    eigen_port(&mut project, "in", Face::ZMin, &[(System::TmY, 1)], None);
    eigen_port(&mut project, "out", Face::ZMax, &[(System::TmY, 1)], None);
    s_parameters(&mut project);
    energy_balance(&mut project);
    project
}

const ETA_0: f64 = 376.730_313_412;

/// An admittance per metre along y at a frequency, S.
type Admittance = fn(f64) -> Complex;

#[test]
fn a_resistor_and_a_capacitor_across_a_plate_line_load_it_as_the_line_model_says() {
    use crate::data::element::{Circuit, Topology};
    let z0 = ETA_0 * 0.01;
    // A shunt admittance Y per metre across a line of Z₀: S₂₁ = 2/(2 + Z₀Y)
    // and S₁₁ = S₂₁ − 1.
    let cases: [(Circuit<String>, Admittance); 2] = [
        (Circuit::resistor("2"), |_| Complex::new(0.5, 0.0)),
        (
            Circuit::Rlc {
                topology: Topology::Parallel,
                resistance: None,
                inductance: None,
                capacitance: Some("20".into()),
            },
            |f| Complex::new(0.0, 2.0 * PI * f * 20e-12),
        ),
    ];
    for (circuit, admittance) in cases {
        let mut project = plate_line();
        element_2d(
            &mut project,
            "load",
            ("0", "30"),
            Some(("10", "30")),
            circuit,
        );
        let results = run(&mut project, "30");
        let (frequencies, n, s) = s_matrix(&results);
        assert_eq!(n, 2);
        let balance = balance_of(&results);
        let incident = real(&balance.incident.data);
        let residual = real(&balance.residual.data);
        let mut worst: f64 = 0.0;
        for (k, &f) in frequencies.iter().enumerate() {
            let at = |i: usize, j: usize| s[(k * n + i) * n + j];
            let s21 = Complex::new(2.0, 0.0) / (Complex::new(2.0, 0.0) + admittance(f) * z0);
            let s11 = s21 - Complex::new(1.0, 0.0);
            worst = worst
                .max((at(1, 0).abs() - s21.abs()).abs())
                .max((at(0, 0).abs() - s11.abs()).abs());
        }
        for (k, incident) in incident.iter().enumerate() {
            assert!(
                (residual[k] / incident).abs() < 5e-3,
                "residual {}",
                residual[k] / incident
            );
        }
        assert!(worst < 5e-3, "|S| off by up to {worst}");
    }
}

#[test]
fn a_discrete_port_across_a_plate_line_sees_both_halves() {
    let z0 = ETA_0 * 0.01;
    for resistance in [1.0, 10.0] {
        let mut project = project("10", "60", Boundary::Electric, Boundary::Open);
        project
            .create_excitation(ExcitationInput {
                placing: Default::default(),
                name: "feed".into(),
                signal: None,
                kind: ExcitationKind::DiscretePort {
                    position: Point::xz("0".into(), "30".into()),
                    end: Some(Point::xz("10".into(), "30".into())),
                    modes: vec![Mode::Tem {
                        voltage: None,
                        current: None,
                        polarization: Polarization { angle: "0".into() },
                    }],
                    impedance: Some(resistance.to_string()),
                    load: None,
                },
            })
            .unwrap();
        s_parameters(&mut project);
        let results = run(&mut project, "30");
        let (frequencies, n, s) = s_matrix(&results);
        assert_eq!(n, 1);
        let expected = (z0 / 2.0 - resistance) / (z0 / 2.0 + resistance);
        for (k, &f) in frequencies.iter().enumerate() {
            assert!(
                (s[k] - Complex::new(expected, 0.0)).abs() < 0.01,
                "{resistance} Ω at {f}: S11 {:?}, not {expected}",
                s[k]
            );
        }
    }
}

#[test]
fn a_row_of_line_resistors_along_y_acts_as_a_resistive_sheet() {
    // One line every mm across a 10 mm periodic cell, off its faces: a
    // sheet of R Δx per square. At η₀/2 it passes half the field and reflects half.
    let mut project = project("10", "60", Boundary::Periodic, Boundary::Open);
    eigen_port(&mut project, "in", Face::ZMin, &[(System::TeY, 1)], None);
    eigen_port(&mut project, "out", Face::ZMax, &[(System::TeY, 1)], None);
    s_parameters(&mut project);
    let ohms = (ETA_0 / 2.0 / 1e-3).to_string();
    for k in 0..10 {
        element_2d(
            &mut project,
            &format!("r{k}"),
            (&format!("{k}.5"), "30"),
            None,
            crate::data::element::Circuit::resistor(&ohms),
        );
    }
    let results = run(&mut project, "20");
    let (frequencies, n, s) = s_matrix(&results);
    for (k, &f) in frequencies.iter().enumerate() {
        let at = |i: usize, j: usize| s[(k * n + i) * n + j];
        assert!(
            (at(1, 0).abs() - 0.5).abs() < 0.005 && (at(0, 0).abs() - 0.5).abs() < 0.005,
            "at {f}: |S21| {} and |S11| {}",
            at(1, 0).abs(),
            at(0, 0).abs()
        );
    }
}

#[test]
fn sources_across_a_plate_line_launch_what_the_line_model_says() {
    // Across the middle of an open line of Z₀ per metre: a voltage source
    // of V holds Eₓ = V/d, and a current source of I per metre (one per
    // metre along y) drives both halves, Eₓ = I Z₀/(2d). Both run outward.
    let z0 = ETA_0 * 0.01;
    for (voltage, expected) in [(true, 1.0 / 0.01), (false, z0 / 2.0 / 0.01)] {
        let mut project = project("10", "60", Boundary::Electric, Boundary::Open);
        let (position, end) = (
            Point::xz("0".to_owned(), "30".to_owned()),
            Some(Point::xz("10".to_owned(), "30".to_owned())),
        );
        let polarization = Polarization { angle: "0".into() };
        let kind = if voltage {
            ExcitationKind::VoltageSource {
                position,
                end,
                polarization,
                pitch: "1000".into(),
                voltage: "1".into(),
            }
        } else {
            ExcitationKind::CurrentSource {
                position,
                end,
                polarization,
                pitch: "1000".into(),
                current: "1".into(),
            }
        };
        project
            .create_excitation(ExcitationInput {
                placing: Default::default(),
                name: "source".into(),
                signal: None,
                kind,
            })
            .unwrap();
        probe(&mut project, ProbeField::E, Component::X, ("5", "45"));
        let results = run(&mut project, "30");
        let error = probe_error(&results, 0, expected, 0.015 / C_0);
        assert!(
            error < 0.02 * expected,
            "voltage source {voltage}: off by {error} of {expected}"
        );
    }
}

#[test]
fn a_diode_across_a_plate_line_rectifies() {
    use crate::data::element::{Circuit, Diode};
    let mut project = project("10", "60", Boundary::Electric, Boundary::Open);
    eigen_port(&mut project, "in", Face::ZMin, &[(System::TmY, 1)], None);
    element_2d(
        &mut project,
        "detector",
        ("0", "30"),
        Some(("10", "30")),
        Circuit::Diode(Box::new(Diode {
            angle: "0".into(),
            pitch: "1000".into(),
            saturation_current: Some("1e-9".into()),
            emission_coefficient: None,
            series_resistance: Some("0.01".into()),
            junction_capacitance: None,
            junction_potential: None,
            grading_coefficient: None,
            depletion_coefficient: None,
            transit_time: None,
            breakdown_voltage: None,
            breakdown_current: None,
            temperature: None,
            shunt_conductance: None,
            parallel_capacitance: None,
            bias: None,
        })),
    );
    probe(&mut project, ProbeField::E, Component::X, ("5", "45"));
    let results = run(&mut project, "30");
    // Forward along +x it conducts and clips the positive swing; backward
    // it blocks: what passes is lopsided.
    let index = results
        .outputs
        .iter()
        .position(|output| matches!(output.data, OutputData::TimeSignal(_)))
        .expect("the probe");
    let (_, _, values) = signal(&results, index);
    let (low, high) = values.iter().fold((0.0f64, 0.0f64), |(low, high), &v| {
        (low.min(v), high.max(v))
    });
    assert!(values.iter().all(|v| v.is_finite()));
    assert!(
        high < 0.6 * -low,
        "passed {high} forward and {low} backward"
    );
}

#[test]
fn runs_that_end_before_the_field_rings_down_warn_of_truncated_spectra() {
    let mut project = plate_line();
    let base = || {
        SolverSetup::new("fdtd_2d")
            .with("cells_per_wavelength", "20")
            .with("min_cell_size", "0.01")
    };

    // Stopped while the pulse is still in the line.
    let short = run_setup(
        &mut project,
        base()
            .with_choice("stop", "duration")
            .with("duration", "0.1"),
    )
    .unwrap();
    assert!(
        !short.warnings.is_empty()
            && short
                .warnings
                .iter()
                .all(|warning| warning.contains("truncated") && warning.contains("duration")),
        "{:?}",
        short.warnings
    );

    // A set time limit ends a run whose level it cannot reach.
    let limited = run_setup(
        &mut project,
        base()
            .with_choice("stop", "energy_decay")
            .with("level_db", "-300")
            .with_choice("time_limit", "set")
            .with("max_time", "0.3")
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
    assert!(last <= 0.3e-9 && last > 0.2e-9, "ended at {last} s");
}

/// Between metal walls the waves near the channel's cutoff barely move
/// along the open ends' PML. Without its stretch κ, a scatterer kept them
/// growing long after the pulse had passed: a port's TE_y wave here grew
/// about threefold every 10 ns, where with κ it holds.
#[test]
fn metal_walls_with_a_scatterer_stay_stable() {
    let mut project = project("24", "30", Boundary::Electric, Boundary::Open);
    let dielectric = material(&mut project, "3", "0");
    project
        .create_object(ObjectInput::new(
            "rod",
            dielectric,
            Shape::Circle {
                center: Point::xz("12".into(), "15".into()),
                radius: "5".into(),
            },
        ))
        .unwrap();
    project
        .create_object(ObjectInput::new(
            "block",
            MaterialId(1),
            Shape::rectangle(("6", "20"), ("10", "22")),
        ))
        .unwrap();
    eigen_port(&mut project, "in", Face::ZMin, &[(System::TeY, 1)], None);
    probe(&mut project, ProbeField::E, Component::Y, ("12", "8"));
    let results = run_setup(
        &mut project,
        SolverSetup::new("fdtd_2d")
            .with("cells_per_wavelength", "12")
            .with("min_cell_size", "0.01")
            .with_choice("stop", "duration")
            .with("port_mode_frequency", "9")
            .with("duration", "40"),
    )
    .unwrap();
    let (_, step, values) = signal(&results, 0);
    let peak = |from: f64, to: f64| {
        values[(from * 1e-9 / step) as usize..(to * 1e-9 / step) as usize]
            .iter()
            .fold(0.0_f64, |peak, value| peak.max(value.abs()))
    };
    let (pulse, late) = (peak(0.0, 10.0), peak(30.0, 40.0));
    assert!(
        late < pulse,
        "{late} after 30 ns, {pulse} in the first 10 ns"
    );
}

/// The scattering width of a perfectly conducting cylinder of radius `a`
/// m at wavenumber `k`, at angle `angle` from the direction of travel:
/// (4/k) |∑ εₙ cₙ cos nφ|², cₙ = −Jₙ(ka)/Hₙ⁽²⁾(ka) with E along the axis,
/// −Jₙ'(ka)/Hₙ⁽²⁾'(ka) with H along it.
fn conductor_width(k: f64, a: f64, e_along: bool, angle: f64) -> f64 {
    const TERMS: usize = 16;
    let x = k * a;
    let y = bessel_y(TERMS + 2, x);
    let j = |n: i32| bessel_j(n, x);
    let mut sum = Complex::ZERO;
    for n in 0..TERMS as i32 {
        let c = if e_along {
            Complex::new(-j(n), 0.0) / Complex::new(j(n), -y[n as usize])
        } else {
            let below = if n == 0 { -y[1] } else { y[n as usize - 1] };
            let dj = (j(n - 1) - j(n + 1)) / 2.0;
            let dy = (below - y[n as usize + 1]) / 2.0;
            Complex::new(-dj, 0.0) / Complex::new(dj, -dy)
        };
        let weight = if n == 0 { 1.0 } else { 2.0 };
        sum += c * (weight * (n as f64 * angle).cos());
    }
    4.0 / k * sum.abs().powi(2)
}

#[test]
fn a_conducting_cylinder_scatters_as_the_series_says_in_either_polarization() {
    for (psi, e_along) in [("90", true), ("0", false)] {
        let mut project = project("100", "100", Boundary::Open, Boundary::Open);
        project
            .create_object(ObjectInput::new(
                "rod",
                MaterialId(1),
                Shape::Circle {
                    center: Point::xz("50".into(), "50".into()),
                    radius: "10".into(),
                },
            ))
            .unwrap();
        plane_wave(&mut project, "0", psi);
        project
            .create_output(OutputInput {
                placing: Default::default(),
                name: "far field".into(),
                kind: OutputKind::FarField {
                    frequency: "3".into(),
                    region: None,
                    step: Some("5".into()),
                },
            })
            .unwrap();
        let results = run(&mut project, "40");
        let Some(OutputData::FarField(far)) = results
            .outputs
            .iter()
            .map(|output| &output.data)
            .find(|data| matches!(data, OutputData::FarField(_)))
        else {
            panic!("a far field expected");
        };
        let widths = real(&far.rcs.as_ref().expect("a scattering width").data);
        let k = 2.0 * PI * 3e9 / C_0;
        let peak = (0..72)
            .map(|i| conductor_width(k, 10e-3, e_along, (i as f64 * 5.0).to_radians()))
            .fold(0.0, f64::max);
        let worst = widths
            .iter()
            .enumerate()
            .map(|(i, &width)| {
                let expected = conductor_width(k, 10e-3, e_along, (i as f64 * 5.0).to_radians());
                (width - expected).abs() / peak
            })
            .fold(0.0, f64::max);
        eprintln!(
            "ψ {psi}: back {:.4e} m (series {:.4e}), off by up to {worst:.2e} of the peak",
            widths[36],
            conductor_width(k, 10e-3, e_along, PI)
        );
        assert!(worst < 0.03, "ψ {psi}: off by {worst} of the peak");
    }
}

#[test]
fn a_line_current_radiates_alike_every_way_with_its_gain_its_directivity() {
    let mut project = project("100", "100", Boundary::Open, Boundary::Open);
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "line".into(),
            signal: None,
            kind: ExcitationKind::CurrentSource {
                position: Point::xz("50".into(), "50".into()),
                end: None,
                polarization: Polarization { angle: "0".into() },
                pitch: "1000".into(),
                current: "1".into(),
            },
        })
        .unwrap();
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: "far field".into(),
            kind: OutputKind::FarField {
                frequency: "3".into(),
                region: None,
                step: Some("10".into()),
            },
        })
        .unwrap();
    let results = run_setup(
        &mut project,
        SolverSetup::new("fdtd_2d")
            .with("cells_per_wavelength", "30")
            .with("frequency_points", "10")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-60"),
    )
    .unwrap();
    let Some(OutputData::FarField(far)) = results
        .outputs
        .iter()
        .map(|output| &output.data)
        .find(|data| matches!(data, OutputData::FarField(_)))
    else {
        panic!("a far field expected");
    };
    let directivity = real(&far.directivity.data);
    let gain = real(&far.gain.as_ref().expect("a gain").data);
    let spread = directivity
        .iter()
        .map(|value| (value - 1.0).abs())
        .fold(0.0, f64::max);
    eprintln!(
        "directivity within {spread:.2e} of 1, gain {:.4}, radiated {:.4e} W/m, accepted {:.4e} \
         W/m",
        gain[0],
        far.radiated_power,
        far.accepted_power.unwrap_or_default()
    );
    assert!(spread < 1e-3, "directivity off 1 by {spread}");
    assert!((gain[0] - 1.0).abs() < 0.02, "gain {}", gain[0]);
    assert!(far.realized_gain.is_none());
}

#[test]
fn monitors_keep_the_normal_field_jump_at_a_dielectric_interface() {
    // Half the periodic cell, x < 5 mm, of εr 4; the wave along z with E
    // along x, normal to the interface, where εE (D) is continuous.
    let mut project = project("10", "100", Boundary::Periodic, Boundary::Open);
    let dielectric = material(&mut project, "4", "0");
    project
        .create_object(ObjectInput::new(
            "half",
            dielectric,
            Shape::rectangle(("0", "40"), ("5", "60")),
        ))
        .unwrap();
    plane_wave(&mut project, "0", "0");
    monitor(
        &mut project,
        "5",
        Some(Region {
            min: Point::xz("0".into(), "50".into()),
            max: Point::xz("10".into(), "50".into()),
        }),
    );
    let results = run(&mut project, "60");
    let OutputData::FieldSnapshot(snapshot) = &results.outputs[0].data else {
        panic!("field snapshot expected");
    };
    let Grid::Rectilinear {
        x: Some(x),
        materials: Some(materials),
        ..
    } = &snapshot.grid
    else {
        panic!("a rectilinear grid with materials expected");
    };
    let (x, materials, ex) = (
        real(&x.data),
        real(&materials.data),
        complex(&snapshot.x.data),
    );
    let id = dielectric.0 as f64;
    let below = x.iter().rposition(|&x| x < 5e-3 - 1e-9).unwrap();
    let above = x.iter().position(|&x| x > 5e-3 + 1e-9).unwrap();
    let on = x.iter().position(|&x| (x - 5e-3).abs() < 1e-9).unwrap();
    assert_eq!(materials[below], id);
    assert_ne!(materials[above], id);
    let ratio = ex[above].abs() / ex[below].abs();
    assert!((ratio - 4.0).abs() < 0.2, "Ex jumps by {ratio}");
    // The node on the interface takes its own material's side whole.
    let side = if materials[on] == id { below } else { above };
    let off = (ex[on] - ex[side]).abs() / ex[side].abs();
    assert!(off < 0.02, "the interface node is {off} off its side");
}

fn surface_monitor(project: &mut Project, field: MonitorField, frequency: &str) {
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: format!("{field:?} at {frequency}"),
            kind: OutputKind::FieldMonitor {
                field,
                at: Sampling::Frequency {
                    frequency: frequency.into(),
                },
                region: None,
                precision: Default::default(),
            },
        })
        .unwrap();
}

/// A surface result's pieces: (middle, normal, length) and the values,
/// three per piece for a vector, one for a scalar.
struct SurfaceValues {
    middles: Vec<[f64; 3]>,
    normals: Vec<[f64; 3]>,
    lengths: Vec<f64>,
    values: Vec<Vec<Complex>>,
}

fn surface_of(results: &Results<Array>, index: usize) -> SurfaceValues {
    let (grid, values) = match &results.outputs[index].data {
        OutputData::FieldSnapshot(snapshot) => (
            &snapshot.grid,
            [&snapshot.x, &snapshot.y, &snapshot.z]
                .map(|array| complex(&array.data).to_vec())
                .to_vec(),
        ),
        OutputData::ScalarSnapshot(snapshot) => (
            &snapshot.grid,
            vec![complex(&snapshot.values.data).to_vec()],
        ),
        _ => panic!("a snapshot expected"),
    };
    let Grid::Surface {
        vertices,
        cells,
        normals,
        areas,
        ..
    } = grid
    else {
        panic!("a surface grid expected");
    };
    assert_eq!(cells.shape[1], 2, "pieces of a line expected");
    let vertices = real(&vertices.data);
    SurfaceValues {
        middles: vertices
            .chunks(6)
            .map(|v| std::array::from_fn(|i| (v[i] + v[3 + i]) / 2.0))
            .collect(),
        normals: real(&normals.data)
            .chunks(3)
            .map(|n| [n[0], n[1], n[2]])
            .collect(),
        lengths: real(&areas.data).to_vec(),
        values,
    }
}

#[test]
fn a_conducting_sheet_carries_twice_the_incident_current_on_its_lit_side() {
    // E along y, then along x: J_s = 2 n × H_inc, along E.
    for (psi, component) in [("90", 1), ("0", 0)] {
        let mut project = project("10", "100", Boundary::Periodic, Boundary::Open);
        project
            .create_object(ObjectInput::new(
                "sheet",
                MaterialId(1),
                Shape::rectangle(("0", "50"), ("10", "60")),
            ))
            .unwrap();
        plane_wave(&mut project, "0", psi);
        surface_monitor(&mut project, MonitorField::SurfaceCurrent, "5");
        let results = run(&mut project, "60");
        let surface = surface_of(&results, 0);
        let k = 2.0 * PI * 5e9 / C_0;
        let lit = Complex::cis(-k * 50e-3) * (2.0 / ETA_0);
        let (mut lit_length, mut dark_length) = (0.0, 0.0);
        let mut worst: f64 = 0.0;
        for (i, normal) in surface.normals.iter().enumerate() {
            let j = [0, 1, 2].map(|c| surface.values[c][i]);
            // The sides lie on the periodic cell's faces: no surface.
            assert!(
                normal[2].abs() > 1.0 - 1e-9,
                "a side at {:?}",
                surface.middles[i]
            );
            if normal[2] < 0.0 {
                lit_length += surface.lengths[i];
                worst = worst.max((j[component] - lit).abs() / lit.abs());
                let across: f64 = (0..3).filter(|&c| c != component).map(|c| j[c].abs()).sum();
                worst = worst.max(across / lit.abs());
            } else {
                dark_length += surface.lengths[i];
                let dark = j.iter().map(|v| v.abs()).fold(0.0, f64::max);
                assert!(dark < 0.01 * lit.abs(), "ψ {psi}: {dark} behind the sheet");
            }
        }
        assert!(
            (lit_length - 10e-3).abs() < 1e-12,
            "lit length {lit_length}"
        );
        assert!(
            (dark_length - 10e-3).abs() < 1e-12,
            "dark length {dark_length}"
        );
        eprintln!("ψ {psi}: J_s off by {worst:.2e}");
        assert!(worst < 0.02, "ψ {psi}: J_s off by {worst}");
    }
}

/// On a conducting cylinder of radius a under a unit plane wave, at the
/// angle φ from the direction of travel: |J_s| with E along the axis (TM),
/// |J_s| and |ρ_s| with H along it (TE), from the series of Hankel
/// functions and their Wronskian.
fn conducting_cylinder(frequency: f64, radius: f64, angle: f64) -> [f64; 3] {
    const TERMS: usize = 24;
    let k = 2.0 * PI * frequency / C_0;
    let x = k * radius;
    let y = bessel_y(TERMS + 2, x);
    let j = |n: i32| bessel_j(n, x);
    let h = |n: usize| Complex::new(j(n as i32), -y[n]);
    let dh = |n: usize| {
        let below = if n == 0 { -y[1] } else { y[n - 1] };
        Complex::new(
            (j(n as i32 - 1) - j(n as i32 + 1)) / 2.0,
            -(below - y[n + 1]) / 2.0,
        )
    };
    let (mut tm, mut te, mut charge) = (Complex::ZERO, Complex::ZERO, Complex::ZERO);
    for n in 0..TERMS {
        let weight = if n == 0 { 1.0 } else { 2.0 };
        let phase = Complex::cis(-PI / 2.0 * n as f64) * weight;
        let nf = n as f64;
        tm += phase * (nf * angle).cos() / h(n);
        te += phase * (nf * angle).cos() / dh(n);
        charge += phase * nf * (nf * angle).sin() / dh(n);
    }
    let scale = 2.0 / (ETA_0 * PI * x);
    let omega = 2.0 * PI * frequency;
    [
        scale * tm.abs(),
        scale * te.abs(),
        scale * charge.abs() / (omega * radius),
    ]
}

/// The worst errors, as shares of the largest value, of |J_s| (and |ρ_s|
/// with H along the axis) on a conducting rod against the series.
fn rod_errors(psi: &str, cells: &str) -> [f64; 2] {
    let (frequency, radius) = (3e9, 10e-3);
    let mut project = project("100", "100", Boundary::Open, Boundary::Open);
    project
        .create_object(ObjectInput::new(
            "rod",
            MaterialId(1),
            Shape::Circle {
                center: Point::xz("50".into(), "50".into()),
                radius: "10".into(),
            },
        ))
        .unwrap();
    plane_wave(&mut project, "0", psi);
    surface_monitor(&mut project, MonitorField::SurfaceCurrent, "3");
    surface_monitor(&mut project, MonitorField::SurfaceCharge, "3");
    let results = run(&mut project, cells);
    let current = surface_of(&results, 0);
    let charge = surface_of(&results, 1);
    let te = psi == "0";
    let total: f64 = current.lengths.iter().sum();
    assert!(
        (total - 2.0 * PI * radius).abs() < 0.01 * 2.0 * PI * radius,
        "the rod's outline is {total} m long"
    );
    let (mut current_off, mut charge_off): (f64, f64) = (0.0, 0.0);
    let (mut current_top, mut charge_top): (f64, f64) = (0.0, 0.0);
    for (i, normal) in current.normals.iter().enumerate() {
        let [x, _, z] = current.middles[i];
        // Out of the rod.
        let radial = [(x - 50e-3) / radius, (z - 50e-3) / radius];
        assert!(radial[0] * normal[0] + radial[1] * normal[2] > 0.99);
        let angle = normal[0].atan2(normal[2]);
        let [tm, te_current, te_charge] = conducting_cylinder(frequency, radius, angle);
        let j = (0..3)
            .map(|c| current.values[c][i].abs().powi(2))
            .sum::<f64>()
            .sqrt();
        let expected = if te { te_current } else { tm };
        current_off = current_off.max((j - expected).abs());
        current_top = current_top.max(expected);
        if te {
            charge_off = charge_off.max((charge.values[0][i].abs() - te_charge).abs());
            charge_top = charge_top.max(te_charge);
        } else {
            charge_off = charge_off.max(charge.values[0][i].abs());
        }
    }
    let charge_share = if te {
        charge_off / charge_top
    } else {
        // No charge with E along the axis: against what H along it gives.
        charge_off * ETA_0 * 2.0 * PI * frequency * radius
    };
    [current_off / current_top, charge_share]
}

#[test]
fn a_conducting_rod_carries_the_current_and_charge_the_series_says() {
    for psi in ["90", "0"] {
        let [current, charge] = rod_errors(psi, "30");
        eprintln!("ψ {psi}: J_s off by {current:.2e}, ρ_s by {charge:.2e}");
        // Measured: 2.4 % with E along the rod, 0.4 % and 1.8 % with H
        // along it.
        let bound = if psi == "90" { 0.03 } else { 0.01 };
        assert!(current < bound, "ψ {psi}: J_s off by {current}");
        assert!(charge < 0.025, "ψ {psi}: ρ_s off by {charge}");
    }
}

/// The gradient (∂/∂x, ∂/∂z) of E_y for a unit plane wave along +z, E
/// along y, around a conducting cylinder of `radius` m at `center`, at
/// (x, z) outside it (the series).
fn conducting_cylinder_gradient(
    frequency: f64,
    radius: f64,
    center: (f64, f64),
    (x, z): (f64, f64),
) -> [Complex; 2] {
    const TERMS: usize = 24;
    let k = 2.0 * PI * frequency / C_0;
    let (dx, dz) = (x - center.0, z - center.1);
    let rho = dx.hypot(dz);
    let angle = dx.atan2(dz);
    let ya = bessel_y(TERMS + 2, k * radius);
    let yr = bessel_y(TERMS + 2, k * rho);
    let j = |n: i32, x: f64| bessel_j(n, x);
    let dj = |n: i32, x: f64| (j(n - 1, x) - j(n + 1, x)) / 2.0;
    let dy = |n: usize, y: &[f64]| {
        let below = if n == 0 { -y[1] } else { y[n - 1] };
        (below - y[n + 1]) / 2.0
    };
    let (mut radial, mut around) = (Complex::ZERO, Complex::ZERO);
    for n in 0..TERMS {
        let ni = n as i32;
        let weight = if n == 0 { 1.0 } else { 2.0 };
        let c = Complex::cis(-PI / 2.0 * n as f64) * weight;
        // The scattered wave's share: E_y = 0 on the cylinder.
        let a = Complex::new(-j(ni, k * radius), 0.0) / Complex::new(j(ni, k * radius), -ya[n]);
        let value = Complex::new(j(ni, k * rho), 0.0) + a * Complex::new(j(ni, k * rho), -yr[n]);
        let slope =
            Complex::new(dj(ni, k * rho), 0.0) + a * Complex::new(dj(ni, k * rho), -dy(n, &yr));
        radial += c * slope * (k * (n as f64 * angle).cos());
        around += c * value * (-(n as f64) * (n as f64 * angle).sin() / rho);
    }
    // ρ̂ = (sin φ, cos φ) and φ̂ = (cos φ, −sin φ) in (x, z).
    let (sin, cos) = angle.sin_cos();
    [radial * sin + around * cos, radial * cos - around * sin]
}

/// |H| of a unit plane wave along +z, E along y, around a conducting
/// cylinder of `radius` m at `center`, at (x, z) outside it (the series).
fn conducting_cylinder_h(
    frequency: f64,
    radius: f64,
    center: (f64, f64),
    point: (f64, f64),
) -> f64 {
    let [gx, gz] = conducting_cylinder_gradient(frequency, radius, center, point);
    let omega = 2.0 * PI * frequency;
    (gx.abs().powi(2) + gz.abs().powi(2)).sqrt() / (omega * 4e-7 * PI)
}

/// The worst error of |H| at the nodes within one cell of a conducting
/// rod's wall, and within the next cell, as shares of the peak on the wall,
/// with E along the rod.
fn rod_near_field(cells: &str) -> [f64; 2] {
    let (frequency, radius, center) = (3e9, 10e-3, (50e-3, 50e-3));
    let mut project = project("100", "100", Boundary::Open, Boundary::Open);
    project
        .create_object(ObjectInput::new(
            "rod",
            MaterialId(1),
            Shape::Circle {
                center: Point::xz("50".into(), "50".into()),
                radius: "10".into(),
            },
        ))
        .unwrap();
    plane_wave(&mut project, "0", "90");
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: "H".into(),
            kind: OutputKind::FieldMonitor {
                field: MonitorField::H,
                at: Sampling::Frequency {
                    frequency: "3".into(),
                },
                region: Some(Region {
                    min: Point::xz("37".into(), "37".into()),
                    max: Point::xz("63".into(), "63".into()),
                }),
                precision: Default::default(),
            },
        })
        .unwrap();
    let results = run(&mut project, cells);
    let OutputData::FieldSnapshot(snapshot) = &results.outputs[0].data else {
        panic!("field snapshot expected");
    };
    let Grid::Rectilinear {
        x: Some(xs),
        z: Some(zs),
        ..
    } = &snapshot.grid
    else {
        panic!("a rectilinear grid expected");
    };
    let (xs, zs) = (real(&xs.data), real(&zs.data));
    let (hx, hz) = (complex(&snapshot.x.data), complex(&snapshot.z.data));
    // The local cell: the mesh's spacing at the rod.
    let cell = xs
        .windows(2)
        .filter(|w| (w[0] - center.0).abs() < radius)
        .map(|w| w[1] - w[0])
        .fold(0.0, f64::max);
    let peak = conducting_cylinder_h(
        frequency,
        radius,
        center,
        (center.0, center.1 - radius - 1e-9),
    );
    let mut worst = [0.0f64; 2];
    for (i, &x) in xs.iter().enumerate() {
        for (k, &z) in zs.iter().enumerate() {
            let rho = (x - center.0).hypot(z - center.1);
            let band = ((rho - radius) / cell).floor();
            if !(0.0..2.0).contains(&band) {
                continue;
            }
            let at = i * zs.len() + k;
            let value = (hx[at].abs().powi(2) + hz[at].abs().powi(2)).sqrt();
            let expected = conducting_cylinder_h(frequency, radius, center, (x, z));
            let band = band as usize;
            worst[band] = worst[band].max((value - expected).abs() / peak);
        }
    }
    worst
}

#[test]
fn the_field_beside_a_conformal_wall_is_the_series_field() {
    let [first, second] = rod_near_field("30");
    eprintln!("|H| beside the rod: off by {first:.2e} within a cell, {second:.2e} in the next");
    // Measured: 5.1 % and 3.1 % of the peak; 13 % and 5.8 % while the
    // walls were floored for the time step.
    assert!(first < 0.06, "off by {first} within a cell");
    assert!(second < 0.035, "off by {second} in the next cell");
}

fn voltage(project: &mut Project, (x, z): (&str, &str), (end_x, end_z): (&str, &str)) {
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: format!("V from {x}, {z} to {end_x}, {end_z}"),
            kind: OutputKind::Voltage {
                position: Point::xz(x.into(), z.into()),
                end: Point::xz(end_x.into(), end_z.into()),
                band: None,
                conversion: None,
            },
        })
        .unwrap();
}

fn current(project: &mut Project, (x, z): (&str, &str), (end_x, end_z): (&str, &str)) {
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: format!("I around {x}, {z} to {end_x}, {end_z}"),
            kind: OutputKind::Current {
                region: Region {
                    min: Point::xz(x.into(), z.into()),
                    max: Point::xz(end_x.into(), end_z.into()),
                },
                band: None,
                conversion: None,
            },
        })
        .unwrap();
}

/// A time signal's spectrum: frequencies, Hz, and values.
fn spectrum_of(results: &Results<Array>, index: usize) -> (Vec<f64>, Vec<Complex>) {
    let OutputData::TimeSignal(signal) = &results.outputs[index].data else {
        panic!("time signal expected");
    };
    let spectrum = signal.spectrum.as_ref().expect("a spectrum");
    (
        real(&spectrum.frequencies.data).to_vec(),
        complex(&spectrum.values.data).to_vec(),
    )
}

/// The cell centers nearest `low` and `high` on a line of `nodes` whose
/// extent runs from `start` to `end`, where a loop's sides lie, m.
fn loop_sides(nodes: &[f64], (start, end): (f64, f64), (low, high): (f64, f64)) -> (f64, f64) {
    let centers: Vec<f64> = (0..nodes.len() - 1)
        .filter(|&c| nodes[c] >= start - 1e-12 && nodes[c + 1] <= end + 1e-12)
        .map(|c| (nodes[c] + nodes[c + 1]) / 2.0)
        .collect();
    let nearest = |value: f64| {
        *centers
            .iter()
            .min_by(|a, b| (*a - value).abs().total_cmp(&(*b - value).abs()))
            .unwrap()
    };
    (nearest(low), nearest(high))
}

/// The dual edges a loop from `low` to `high` takes on a line of `nodes`
/// whose extent runs from `start` to `end`: each node between the cell
/// centers nearest the two, with its gap between centers, m.
fn loop_nodes(nodes: &[f64], (start, end): (f64, f64), (low, high): (f64, f64)) -> Vec<(f64, f64)> {
    let center = |c: usize| (nodes[c] + nodes[c + 1]) / 2.0;
    let inside: Vec<usize> = (0..nodes.len() - 1)
        .filter(|&c| nodes[c] >= start - 1e-12 && nodes[c + 1] <= end + 1e-12)
        .collect();
    let nearest = |value: f64| {
        *inside
            .iter()
            .min_by(|&&a, &&b| {
                (center(a) - value)
                    .abs()
                    .total_cmp(&(center(b) - value).abs())
            })
            .unwrap()
    };
    (nearest(low) + 1..=nearest(high))
        .map(|node| (nodes[node], center(node) - center(node - 1)))
        .collect()
}

#[test]
fn a_loop_in_vacuum_carries_the_displacement_current_through_it() {
    // A unit plane wave along +z, E along y, through a loop of about 5 by
    // 19 mm: ∮H·dl = jωε₀ ∫E_y dA over the E_y nodes inside it, each with
    // its dual cell, Ampère's law as the update applies it.
    let mut project = project("10", "100", Boundary::Periodic, Boundary::Open);
    plane_wave(&mut project, "0", "90");
    current(&mut project, ("2.5", "40.5"), ("7.5", "59.5"));
    let results = run_setup(
        &mut project,
        SolverSetup::new("fdtd_2d")
            .with("cells_per_wavelength", "30")
            .with("min_cell_size", "0.01")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-60")
            .with_diagnostic("mesh"),
    )
    .unwrap();
    let mesh = &results.diagnostics[0];
    let nodes = |axis: &str| real(&mesh.arrays[axis].array.data).to_vec();
    let number = |name: &str| match &mesh.values[name] {
        crate::jobs::results::DiagnosticValue::Number { value, .. } => *value,
        _ => panic!("{name} is not a number"),
    };
    let across = loop_nodes(
        &nodes("x"),
        (number("extent_x_start"), number("extent_x_end")),
        (2.5e-3, 7.5e-3),
    );
    let along = loop_nodes(
        &nodes("z"),
        (number("extent_start"), number("extent_end")),
        (40.5e-3, 59.5e-3),
    );
    let width: f64 = across.iter().map(|(_, gap)| gap).sum();
    let (frequencies, values) = spectrum_of(&results, 0);
    let mut worst: f64 = 0.0;
    for (f, value) in frequencies.iter().zip(&values) {
        let k = 2.0 * PI * f / C_0;
        let flux = along
            .iter()
            .map(|&(z, gap)| Complex::cis(-k * z) * gap)
            .fold(Complex::ZERO, |sum, term| sum + term);
        let expected = 2.0 * PI * f / (ETA_0 * C_0) * width * flux.abs();
        worst = worst.max((value.abs() - expected).abs() / expected);
    }
    eprintln!("displacement current off by {worst:.2e}");
    assert!(worst < 0.01, "displacement current off by {worst}");
}

#[test]
fn a_voltage_path_across_a_discrete_port_reads_its_voltage() {
    // V = √R (a + b) of the port's own waves, at every step.
    let mut project = project("10", "60", Boundary::Electric, Boundary::Open);
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "feed".into(),
            signal: None,
            kind: ExcitationKind::DiscretePort {
                position: Point::xz("0".into(), "30".into()),
                end: Some(Point::xz("10".into(), "30".into())),
                modes: vec![Mode::Tem {
                    voltage: None,
                    current: None,
                    polarization: Polarization { angle: "0".into() },
                }],
                impedance: Some("10".into()),
                load: None,
            },
        })
        .unwrap();
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: "signals".into(),
            kind: OutputKind::PortSignals {
                ports: None,
                band: None,
            },
        })
        .unwrap();
    voltage(&mut project, ("0", "30"), ("10", "30"));
    let results = run(&mut project, "30");
    let OutputData::PortSignals(signals) = &results.outputs[0].data else {
        panic!("port signals expected");
    };
    let (start, step, values) = signal(&results, 1);
    assert_eq!(signals.terminals.len(), 1);
    assert!(
        (signals.start - start).abs() < 1e-3 * step,
        "{} against {start}",
        signals.start
    );
    let root = signals.reference_impedances[0].sqrt();
    let (a, b) = (real(&signals.incident.data), real(&signals.outgoing.data));
    let peak = values.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    assert!(peak > 0.0);
    let worst = values
        .iter()
        .zip(a.iter().zip(b))
        .map(|(v, (a, b))| (v - root * (a + b)).abs())
        .fold(0.0, f64::max);
    eprintln!("V off by {:.2e} of its peak", worst / peak);
    assert!(worst < 1e-9 * peak, "V off by {} of its peak", worst / peak);
}

#[test]
fn a_loop_around_a_conducting_rod_carries_the_current_the_series_says() {
    // E along the rod: ∮H·dl around the loop's rectangle, the rod's
    // current and the displacement current through the vacuum around it,
    // from the series' H = ∇E_y × ŷ / (jωμ₀). Measured within 1.8 % from 2
    // to 9 GHz. Below, the spectrum ripples up to 15 % about the series
    // whatever the stop's level: the run ends before the rod's slow 2D
    // tail does. Above, the source's band edge.
    let (radius, center) = (10e-3, (50e-3, 50e-3));
    let mut project = project("100", "100", Boundary::Open, Boundary::Open);
    project
        .create_object(ObjectInput::new(
            "rod",
            MaterialId(1),
            Shape::Circle {
                center: Point::xz("50".into(), "50".into()),
                radius: "10".into(),
            },
        ))
        .unwrap();
    plane_wave(&mut project, "0", "90");
    current(&mut project, ("38", "38"), ("62", "62"));
    let results = run_setup(
        &mut project,
        SolverSetup::new("fdtd_2d")
            .with("cells_per_wavelength", "30")
            .with("min_cell_size", "0.01")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-60")
            .with_diagnostic("mesh"),
    )
    .unwrap();
    let mesh = &results.diagnostics[0];
    let nodes = |axis: &str| real(&mesh.arrays[axis].array.data).to_vec();
    let number = |name: &str| match &mesh.values[name] {
        crate::jobs::results::DiagnosticValue::Number { value, .. } => *value,
        _ => panic!("{name} is not a number"),
    };
    let (x0, x1) = loop_sides(
        &nodes("x"),
        (number("extent_x_start"), number("extent_x_end")),
        (38e-3, 62e-3),
    );
    let (z0, z1) = loop_sides(
        &nodes("z"),
        (number("extent_start"), number("extent_end")),
        (38e-3, 62e-3),
    );
    let (frequencies, values) = spectrum_of(&results, 0);
    let mut worst: f64 = 0.0;
    let compared = frequencies
        .iter()
        .zip(&values)
        .step_by(50)
        .filter(|(f, _)| (2e9..=9e9).contains(*f));
    for (f, value) in compared {
        // H·dl = (∂E_y/∂z dx − ∂E_y/∂x dz) / (jωμ₀), by the midpoint rule.
        const STEPS: usize = 50;
        let mut sum = Complex::ZERO;
        let mut side = |from: (f64, f64), to: (f64, f64)| {
            let (dx, dz) = (
                (to.0 - from.0) / STEPS as f64,
                (to.1 - from.1) / STEPS as f64,
            );
            for s in 0..STEPS {
                let t = (s as f64 + 0.5) / STEPS as f64;
                let at = (from.0 + t * (to.0 - from.0), from.1 + t * (to.1 - from.1));
                let [gx, gz] = conducting_cylinder_gradient(*f, radius, center, at);
                sum += gz * dx - gx * dz;
            }
        };
        side((x0, z0), (x0, z1));
        side((x0, z1), (x1, z1));
        side((x1, z1), (x1, z0));
        side((x1, z0), (x0, z0));
        let expected = sum.abs() / (2.0 * PI * f * 4e-7 * PI);
        let off = (value.abs() - expected).abs() / expected;
        worst = worst.max(off);
    }
    eprintln!("the loop's current off by {worst:.2e}");
    assert!(worst < 0.03, "the loop's current off by {worst}");
}

/// A port with TM_y mode 1 and, where given, a voltage path along its
/// face from `path.0` to `path.1` mm, referred to `reference` Ω.
fn path_port(
    project: &mut Project,
    name: &str,
    face: Face,
    path: Option<(&str, &str)>,
    region: Option<(&str, &str)>,
    reference: Option<&str>,
) {
    use crate::data::excitation::ModeVoltage;
    let along = |value: &str| Point {
        anchor: None,
        x: Some(value.to_owned()),
        y: None,
        z: None,
    };
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: name.into(),
            signal: None,
            kind: ExcitationKind::WaveguidePort {
                direction: None,
                face,
                region: region.map(|(start, end)| {
                    PortRegion::Span(Span {
                        start: start.into(),
                        end: end.into(),
                    })
                }),
                modes: vec![Mode::Eigenmode {
                    system: Some(System::TmY),
                    number: 1,
                    voltage: path.map(|(start, end)| ModeVoltage {
                        position: along(start),
                        end: along(end),
                    }),
                    current: None,
                }],
                reference_impedance: reference.map(Into::into),
                reference_plane: None,
            },
        })
        .unwrap();
}

fn s_matrix_data(results: &Results<Array>) -> &crate::jobs::results::SMatrix<Array> {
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
fn a_parallel_plate_lines_impedance_is_eta_times_its_gap() {
    // Plates 20 mm apart: η₀ · 20 mm for 1 m of y, 7.53 Ω.
    let mut project = project_in("20", "60", Boundary::Electric, Boundary::Open, ("1", "10"));
    path_port(
        &mut project,
        "in",
        Face::ZMin,
        Some(("0", "20")),
        None,
        None,
    );
    let setup = project
        .create_setup(SetupInput {
            name: "td".into(),
            setup: SolverSetup::new("fdtd_2d").with("cells_per_wavelength", "20"),
        })
        .unwrap();
    let spec = JobSpec::new(&project, setup, None).unwrap();
    let survey = crate::jobs::solver::port_modes_job(&spec, &Fdtd2d)
        .unwrap()
        .expect("the 2D FDTD solves port modes");
    let number = |name: &str| match &survey.values[name] {
        crate::jobs::results::DiagnosticValue::Number { value, .. } => *value,
        _ => panic!("no {name}"),
    };
    let expected = 376.730_313_668 * 0.02;
    let z = number("0.0.line_impedance");
    assert!(
        (z / expected - 1.0).abs() < 5e-3,
        "{z} Ω against {expected}"
    );
    assert!((number("0.0.voltage").powi(2) - z).abs() < 1e-9 * z);
}

/// A parallel-plate line half filled with εr 4 along x, its TM_y mode
/// dispersive, between ports whose paths cross the gap (the out port's
/// reversed if asked; none if `paths` is false), referred to `reference`.
fn half_filled_line(paths: bool, reference: Option<&str>, reversed: bool) -> Results<Array> {
    let mut project = project_in("20", "60", Boundary::Electric, Boundary::Open, ("1", "10"));
    let fill = material(&mut project, "4", "0");
    project
        .create_object(ObjectInput::new(
            "fill",
            fill,
            Shape::rectangle(("0", "0"), ("10", "60")),
        ))
        .unwrap();
    let path = |path| paths.then_some(path);
    path_port(
        &mut project,
        "in",
        Face::ZMin,
        path(("0", "20")),
        None,
        reference,
    );
    let out = if reversed { ("20", "0") } else { ("0", "20") };
    path_port(&mut project, "out", Face::ZMax, path(out), None, reference);
    s_parameters(&mut project);
    run_setup(
        &mut project,
        SolverSetup::new("fdtd_2d")
            .with("cells_per_wavelength", "20")
            .with("min_cell_size", "0.01")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-60"),
    )
    .unwrap()
}

#[test]
fn a_line_against_another_reference_is_renormalized_at_each_frequency() {
    let own = half_filled_line(true, None, false);
    let other = half_filled_line(true, Some("20"), false);
    let reversed = half_filled_line(true, None, true);
    let modal = half_filled_line(false, None, false);
    let (own, other, reversed, modal) = (
        s_matrix_data(&own),
        s_matrix_data(&other),
        s_matrix_data(&reversed),
        s_matrix_data(&modal),
    );
    assert!(modal.line_impedances.is_none());
    let lines = real(&own.line_impedances.as_ref().expect("line impedances").data).to_vec();
    let frequencies = real(&own.frequencies.data).to_vec();
    let n = own.terminals.len();
    assert_eq!(n, 2);
    // Its own references follow the line; a given one does not.
    assert!(own.reference_impedance_spectrum.is_some());
    assert!(other.reference_impedance_spectrum.is_none());
    assert_eq!(other.reference_impedances, [20.0, 20.0]);
    let (low, high) = lines
        .iter()
        .fold((f64::INFINITY, 0.0_f64), |(l, h), &z| (l.min(z), h.max(z)));
    eprintln!("the line's impedance runs from {low:.4} to {high:.4} Ω");
    assert!(low > 0.0 && high.is_finite());
    let (s_own, s_other, s_reversed, s_modal) = (
        complex(&own.values.data),
        complex(&other.values.data),
        complex(&reversed.values.data),
        complex(&modal.values.data),
    );
    let mut worst: f64 = 0.0;
    for k in 0..frequencies.len() {
        let at = |s: &[Complex], i: usize, j: usize| s[(k * n + i) * n + j];
        // Referred to its own line, S is the modes' but for its sign.
        for (i, j) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let (a, b) = (at(s_own, i, j), at(s_modal, i, j));
            assert!(
                (a.abs() - b.abs()).abs() < 1e-9,
                "S{}{}: {a:?} and {b:?}",
                i + 1,
                j + 1
            );
        }
        let z = [lines[k * n], lines[k * n + 1]];
        let block = &s_own[k * n * n..(k + 1) * n * n];
        let expected = crate::jobs::network::renormalize(block, &z, &[20.0, 20.0]);
        for (i, value) in expected.iter().enumerate() {
            worst = worst.max((*value - s_other[k * n * n + i]).abs());
        }
        // Reversing the out port's path turns its mode, and S21's sign.
        let (a, b) = (at(s_own, 1, 0), at(s_reversed, 1, 0));
        assert!(
            (a + b).abs() < 1e-9 * a.abs(),
            "S21 {a:?} and reversed {b:?}"
        );
        assert!((at(s_own, 0, 0) - at(s_reversed, 0, 0)).abs() < 1e-9);
    }
    assert!(worst < 1e-9, "renormalized S off by {worst}");
}

#[test]
fn tdr_reads_both_lines_of_a_narrowing_parallel_plate_line() {
    use crate::data::signal::{SignalInput, SignalKind};
    // 20 mm between plates for 30 mm, then 10 mm: η₀ · 20 mm, then η₀ · 10 mm.
    let mut project = project_in("20", "60", Boundary::Electric, Boundary::Open, ("0", "10"));
    project
        .create_object(ObjectInput::new(
            "step",
            MaterialId(1),
            Shape::rectangle(("10", "30"), ("20", "60")),
        ))
        .unwrap();
    path_port(
        &mut project,
        "in",
        Face::ZMin,
        Some(("0", "20")),
        None,
        None,
    );
    path_port(
        &mut project,
        "out",
        Face::ZMax,
        Some(("0", "10")),
        Some(("0", "10")),
        None,
    );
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
                crate::data::excitation::ExcitationPatch {
                    signal: Some(pulse),
                    ..Default::default()
                },
            )
            .unwrap();
    }
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: "signals".into(),
            kind: OutputKind::PortSignals {
                ports: None,
                band: None,
            },
        })
        .unwrap();
    let results = run_setup(
        &mut project,
        SolverSetup::new("fdtd_2d")
            .with("cells_per_wavelength", "30")
            .with("min_cell_size", "0.01")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-60"),
    )
    .unwrap();
    let OutputData::PortSignals(signals) = &results.outputs[0].data else {
        panic!("port signals expected");
    };
    let n = signals.terminals.len();
    let profile = real(&signals.tdr_impedance.as_ref().expect("a profile").data);
    let a = real(&signals.incident.data);
    // Times from the incident step's half height.
    let total: f64 = (0..a.len() / n).map(|t| a[t * n]).sum();
    let mut sum = 0.0;
    let half = (0..a.len() / n)
        .position(|t| {
            sum += a[t * n];
            sum >= total / 2.0
        })
        .unwrap();
    let mean = |from: f64, to: f64| {
        let values: Vec<f64> = (0..profile.len() / n)
            .filter(|&t| {
                let time = (t as f64 - half as f64) * signals.step;
                time >= from && time <= to
            })
            .map(|t| profile[t * n])
            .collect();
        values.iter().sum::<f64>() / values.len() as f64
    };
    // The step returns from 27 mm in, after 0.18 ns; the far port takes
    // the rest away.
    let eta = 376.730_313_668;
    let (first, second) = (mean(0.03e-9, 0.12e-9), mean(0.35e-9, 0.5e-9));
    eprintln!("TDR: {first:.4} Ω, then {second:.4} Ω");
    assert!((first / (eta * 0.02) - 1.0).abs() < 0.02, "{first} Ω");
    assert!((second / (eta * 0.01) - 1.0).abs() < 0.02, "{second} Ω");
}

/// A parallel-plate line with an iris of PEC across it at z 28–32 mm,
/// open from x 7 to 13 mm: two plates, or one bar with the window
/// subtracted.
fn iris_line(boolean: bool) -> Results<Array> {
    use crate::data::node::{NodeInput, Operation};

    let mut project = project_in("20", "60", Boundary::Electric, Boundary::Open, ("1", "10"));
    let pec = MaterialId(1);
    let bar = |(x0, x1): (&str, &str)| Shape::rectangle((x0, "28"), (x1, "32"));
    if boolean {
        project
            .create_node(NodeInput::boolean(
                "iris",
                Operation::Subtract,
                pec,
                vec![
                    NodeInput::operand("bar", bar(("0", "20"))),
                    NodeInput::operand("window", bar(("7", "13"))),
                ],
            ))
            .unwrap();
    } else {
        for (name, span) in [("left", ("0", "7")), ("right", ("13", "20"))] {
            project
                .create_object(ObjectInput::new(name, pec, bar(span)))
                .unwrap();
        }
    }
    path_port(&mut project, "in", Face::ZMin, None, None, None);
    path_port(&mut project, "out", Face::ZMax, None, None, None);
    s_parameters(&mut project);
    run(&mut project, "20")
}

#[test]
fn a_subtracted_window_is_the_plates_around_it() {
    // The same material at every point and the same mesh lines: the same
    // run, to the last bit.
    let (plates, boolean) = (iris_line(false), iris_line(true));
    let (plates, boolean) = (s_matrix_data(&plates), s_matrix_data(&boolean));
    assert_eq!(plates, boolean);
    // And the iris reflects: it is there at all.
    let ArrayData::Complex(values) = &plates.values.data else {
        panic!("complex S")
    };
    let s11 = values[0].re.hypot(values[0].im);
    assert!(s11 > 0.05, "|S11| {s11}");
}
