//! Checks against analytic solutions. Units: mm, GHz, ns.

use super::Fdtd2d;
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
        solver::{JobError, RunContext, run_job},
    },
    waveform::Waveform,
};
use std::f64::consts::PI;

const C_0: f64 = super::medium::C_0;
const VACUUM: MaterialId = MaterialId(0);

/// A project of vacuum from (0, 0) to (`width`, `length`) mm, 1–10 GHz,
/// with no padding and the faces given.
fn project(width: &str, length: &str, x: Boundary, z: Boundary) -> Project {
    let mut project = Project::new(
        "fdtd 2d".into(),
        Dimension::Two,
        Units::default(),
        Interval::new("1".into(), "10".into()),
    )
    .unwrap();
    project
        .update_domain(DomainPatch {
            boundaries: Some(Faces {
                x_min: Some(x),
                x_max: Some(x),
                z_min: z,
                z_max: z,
            }),
            padding: Some(Faces {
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
            name: format!("E at {frequency}"),
            kind: OutputKind::FieldMonitor {
                field: MonitorField::E,
                at: Sampling::Frequency {
                    frequency: frequency.into(),
                },
                region,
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
