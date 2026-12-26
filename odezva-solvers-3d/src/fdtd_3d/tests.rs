//! Checks against analytic solutions. Units: mm, GHz, ns.

use super::{Fdtd3d, Fdtd3dGpu};
use crate::{
    data::{
        domain::{Boundary, Dimension, DomainPatch, Face, Faces},
        excitation::{Direction, ExcitationInput, ExcitationKind, Mode, Polarization},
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
use std::{borrow::Cow, f64::consts::PI};

const C_0: f64 = super::medium::C_0;
const VACUUM: MaterialId = MaterialId(0);
const PEC: MaterialId = MaterialId(1);

fn point(x: &str, y: &str, z: &str) -> Point<String> {
    Point {
        anchor: None,
        x: Some(x.into()),
        y: Some(y.into()),
        z: Some(z.into()),
    }
}

fn cuboid(min: (&str, &str, &str), max: (&str, &str, &str)) -> Shape<String> {
    Shape::Box {
        min: point(min.0, min.1, min.2),
        max: point(max.0, max.1, max.2),
        bevels: Vec::new(),
    }
}

/// A project of vacuum from the origin to `size` mm, 1–10 GHz, with no
/// padding: faces along x and y `side`, along z `ends`.
fn project(size: (&str, &str, &str), side: Boundary, ends: Boundary) -> Project {
    project_in(size, side, ends, ("1", "10"))
}

/// A project of frequencies of interest `start` to `end`.
fn project_in(
    size: (&str, &str, &str),
    side: Boundary,
    ends: Boundary,
    (start, end): (&str, &str),
) -> Project {
    let mut project = Project::new(
        "fdtd 3d".into(),
        Dimension::Three,
        Units::default(),
        Interval::new(start.into(), end.into()),
    )
    .unwrap();
    // Tests set the padding they rely on.
    project
        .update_domain(crate::data::domain::DomainPatch {
            padding: Some(crate::data::domain::Faces::all(
                crate::data::domain::Dimension::Three,
                "0".to_owned(),
            )),
            ..Default::default()
        })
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
            placing: Default::default(),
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
            placing: Default::default(),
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
            placing: Default::default(),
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

/// A setup of `solver` on the fully fine mesh: a test that does not test
/// subgridding holds it off, whatever its default. One that does turns it
/// on after, with `Subgrid::subgrid`.
fn full_mesh(solver: &str) -> SolverSetup<String> {
    SolverSetup::new(solver).with_choice("subgrid", "off")
}

trait Subgrid {
    /// Subgridding at `ratio` wherever the model allows it, saving much or
    /// not, so that the coupling is tested on small models; off at "0".
    fn subgrid(self, ratio: &str) -> Self;
}

impl Subgrid for SolverSetup<String> {
    fn subgrid(self, ratio: &str) -> Self {
        if ratio == "0" {
            self.with_choice("subgrid", "off")
        } else {
            self.with_choice("subgrid", "on")
                .with("subgrid_ratio", ratio)
        }
    }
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
        full_mesh("fdtd_3d")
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
            full_mesh("fdtd_3d")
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

/// A slab whose faces lie on mesh lines where the cells grade: each face's
/// node takes the slab's share of its dual cell, which there is not half.
/// Its four samples once rounded that share to half, which left the
/// reflection off at first order in the cells.
#[test]
fn a_slab_where_the_cells_grade_reflects_as_the_analytic_slab() {
    let eps = Complex::new(4.0, 0.0);
    let frequencies = [6e9, 8e9, 10e9];
    let mut project = project(("2", "2", "100"), Boundary::Periodic, Boundary::Open);
    let slab = material(&mut project, "4", "0");
    project
        .create_object(ObjectInput::new(
            "slab",
            slab,
            cuboid(("0", "0", "40"), ("2", "2", "50")),
        ))
        .unwrap();
    plane_wave(&mut project, "0", "0", "0");
    for frequency in ["6", "8", "10"] {
        line_monitor(&mut project, frequency, "1", "100");
    }
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "20")
            .with("min_cell_size", "0.01")
            .with("max_grading", "1.5")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-60"),
    )
    .unwrap();
    for (index, frequency) in frequencies.into_iter().enumerate() {
        // |R| from the standing wave before the slab, fitted as two waves.
        let k = 2.0 * PI * frequency / C_0;
        let samples: Vec<(f64, Complex)> = along_z(&results, index, 0)
            .into_iter()
            .filter(|(z, _)| (10e-3..=38e-3).contains(z))
            .collect();
        let (mut aa, mut ab, mut bb) = (0.0, Complex::new(0.0, 0.0), 0.0);
        let (mut ya, mut yb) = (Complex::new(0.0, 0.0), Complex::new(0.0, 0.0));
        for &(z, value) in &samples {
            let (a, b) = (Complex::cis(-k * z), Complex::cis(k * z));
            aa += 1.0;
            bb += 1.0;
            ab += a.conj() * b;
            ya += a.conj() * value;
            yb += b.conj() * value;
        }
        let det = Complex::new(aa * bb, 0.0) - ab * ab.conj();
        let incident = (ya * bb - ab * yb) / det;
        let reflected = (yb * aa - ab.conj() * ya) / det;
        let found = reflected.abs() / incident.abs();
        let expected =
            (slab_field(frequency, eps, 40e-3, 50e-3, 0.0) - Complex::new(1.0, 0.0)).abs();
        eprintln!("{frequency} Hz: |R| {found:.5} against {expected:.5}");
        assert!(
            (found - expected).abs() < 0.01,
            "{frequency} Hz: |R| {found} against {expected}"
        );
    }
}

/// Lossy layers across E, thinner than the cells, a tenth of each period:
/// the cells they share take the harmonic mean of the complex
/// permittivities, so the block reflects as a slab of that mean. Their
/// conductivity once took the plain mean, which overstates the loss.
#[test]
fn lossy_layers_across_e_take_the_harmonic_mean_of_their_complex_permittivity() {
    let (z1, z2) = (40e-3, 50e-3);
    let mut project = project(("2", "2", "100"), Boundary::Periodic, Boundary::Open);
    let lossy = material(&mut project, "4", "0.5");
    project
        .create_object(ObjectInput::new(
            "layer",
            lossy,
            cuboid(("0.3", "0", "40"), ("0.5", "2", "50")),
        ))
        .unwrap();
    plane_wave(&mut project, "0", "0", "0");
    for frequency in ["3", "5"] {
        line_monitor(&mut project, frequency, "1", "100");
    }
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "30")
            .with("min_cell_size", "0.01")
            .with("thin_layers", "0.5")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-60"),
    )
    .unwrap();
    for (index, frequency) in [3e9, 5e9].into_iter().enumerate() {
        let omega = 2.0 * PI * frequency;
        let one = Complex::new(1.0, 0.0);
        let layer = Complex::new(4.0, -0.5 / (omega * super::medium::EPS_0));
        let mean = one / (one / layer * 0.1 + one * 0.9);
        let worst = along_z(&results, index, 0)
            .into_iter()
            .filter(|(z, _)| !(39e-3..=51e-3).contains(z))
            .map(|(z, value)| (value - slab_field(frequency, mean, z1, z2, z)).abs())
            .fold(0.0, f64::max);
        eprintln!("{frequency:.0e} Hz: off by {worst:.4}");
        assert!(worst < 0.015, "{frequency} Hz: off by {worst}");
    }
}

/// A slab far thinner than the cells gets no lines of its own, yet
/// reflects as the analytic slab, as closely as when it is meshed: the
/// cells it crosses take its share.
#[test]
fn a_thin_slab_between_mesh_lines_reflects_as_the_analytic_slab() {
    let (z1, z2) = (50.03e-3, 50.23e-3);
    let eps = Complex::new(4.0, 0.0);
    for (psi, component) in [("0", 0), ("90", 1)] {
        let mut project = project(("2", "2", "100"), Boundary::Periodic, Boundary::Open);
        let slab = material(&mut project, "4", "0");
        project
            .create_object(ObjectInput::new(
                "film",
                slab,
                cuboid(("0", "0", "50.03"), ("2", "2", "50.23")),
            ))
            .unwrap();
        plane_wave(&mut project, "0", "0", psi);
        for frequency in ["3", "5", "8"] {
            line_monitor(&mut project, frequency, "1", "100");
        }
        let mut errors = Vec::new();
        for thin in ["0", "0.5"] {
            let results = run_setup(
                &mut project,
                full_mesh("fdtd_3d")
                    .with("cells_per_wavelength", "30")
                    .with("min_cell_size", "0.01")
                    .with("thin_layers", thin)
                    .with_choice("stop", "energy_decay")
                    .with("level_db", "-60"),
            )
            .unwrap();
            let nodes: Vec<f64> = along_z(&results, 0, component)
                .iter()
                .map(|&(z, _)| z)
                .collect();
            let smallest = nodes
                .windows(2)
                .map(|pair| pair[1] - pair[0])
                .fold(f64::INFINITY, f64::min);
            assert_eq!(smallest > 0.3e-3, thin != "0", "a cell of {smallest} m");
            let worst = |(index, frequency): (usize, f64)| {
                along_z(&results, index, component)
                    .into_iter()
                    .filter(|(z, _)| !(49e-3..=51e-3).contains(z))
                    .map(|(z, value)| (value - slab_field(frequency, eps, z1, z2, z)).abs())
                    .fold(0.0, f64::max)
            };
            errors.push(
                [3e9, 5e9, 8e9]
                    .into_iter()
                    .enumerate()
                    .map(worst)
                    .collect::<Vec<_>>(),
            );
        }
        for (index, frequency) in [3e9, 5e9, 8e9].into_iter().enumerate() {
            let (meshed, averaged) = (errors[0][index], errors[1][index]);
            // What the slab reflects: what leaving it out would miss.
            let bare = slab_field(frequency, Complex::new(1.0, 0.0), z1, z2, 0.0);
            let reflected = (slab_field(frequency, eps, z1, z2, 0.0) - bare).abs();
            assert!(
                averaged <= (1.25 * meshed).max(0.005) && averaged < 0.5 * reflected,
                "ψ {psi} at {frequency} Hz: off by {averaged}, meshed {meshed}, reflected {reflected}"
            );
        }
    }
}

/// The cells beside a narrow strip, along its normal: as fine as its
/// width asks, rather than the wavelength's.
#[test]
fn cells_beside_a_strip_follow_its_width() {
    use odezva_core::data::{
        geometry::Axis,
        node::{NodeInput, NodeKind},
    };
    let beside = |sheet_cells: &str| {
        let mut project = project(("40", "40", "100"), Boundary::Open, Boundary::Open);
        project
            .create_node(NodeInput::new(
                "strip",
                NodeKind::Sheet {
                    axis: Axis::Z,
                    at: "50".into(),
                    material: Some(PEC),
                    profile: Shape::Box {
                        min: Point::new(Some("19.5".into()), Some("10".into()), None),
                        max: Point::new(Some("20.5".into()), Some("30".into()), None),
                        bevels: Vec::new(),
                    },
                    thickness: None,
                },
            ))
            .unwrap();
        plane_wave(&mut project, "0", "0", "0");
        let setup = project
            .create_setup(SetupInput {
                name: "td".into(),
                setup: full_mesh("fdtd_3d").with("sheet_cells", sheet_cells),
            })
            .unwrap();
        let spec = JobSpec::new(&project, setup, None).unwrap();
        let mesh =
            crate::jobs::solver::mesh_job(&spec, &Fdtd3d.info(), &super::Rectilinear3d).unwrap();
        let along = |name: &str| real(&mesh.arrays[name].array.data).to_vec();
        along("cell_z")
            .into_iter()
            .zip(along("cell_size_z"))
            .filter(|&(z, _)| (z - 50e-3).abs() < 1e-3)
            .map(|(_, size)| size)
            .fold(0.0, f64::max)
    };
    let refined = beside("2");
    assert!(refined > 0.0 && refined <= 0.5e-3 * 1.001, "{refined}");
    assert!(beside("0") > 1.5e-3, "{}", beside("0"));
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
fn sheets_reflect_and_pass_as_their_conductance_says() {
    use odezva_core::data::{
        geometry::Axis,
        material::lossy_metal::LossyMetal,
        node::{NodeInput, NodeKind},
    };
    // A PEC sheet reflects everything; one of σ·t = 1/η₀, far thinner
    // than its skin depth, passes T = 2/(2 + η₀σt) = 2/3 and reflects
    // R = −1/3, for either polarization.
    let eta_0 = super::port::MU_0 * C_0;
    let sigma = 1e4;
    for (resistive, psi) in [(false, "0"), (true, "0"), (true, "90")] {
        let mut project = project(("2", "2", "100"), Boundary::Periodic, Boundary::Open);
        let (material, thickness, r, t) = if resistive {
            let metal = project
                .create_material(MaterialInput {
                    name: "metal".into(),
                    preview_color: None,
                    kind: MaterialKind::LossyMetal(LossyMetal {
                        sigma: sigma.to_string(),
                        mu_r: "1".into(),
                    }),
                })
                .unwrap();
            let thickness = 1e3 / (eta_0 * sigma);
            (metal, Some(thickness.to_string()), -1.0 / 3.0, 2.0 / 3.0)
        } else {
            (PEC, None, -1.0, 0.0)
        };
        project
            .create_node(NodeInput::new(
                "sheet",
                NodeKind::Sheet {
                    axis: Axis::Z,
                    at: "50".into(),
                    material: Some(material),
                    profile: Shape::Box {
                        min: Point::new(Some("0".into()), Some("0".into()), None),
                        max: Point::new(Some("2".into()), Some("2".into()), None),
                        bevels: Vec::new(),
                    },
                    thickness,
                },
            ))
            .unwrap();
        plane_wave(&mut project, "0", "0", psi);
        line_monitor(&mut project, "5", "1", "100");
        let results = run(&mut project, "60");
        let k = 2.0 * PI * 5e9 / C_0;
        let component = if psi == "0" { 0 } else { 1 };
        let worst = along_z(&results, 0, component)
            .into_iter()
            .map(|(z, value)| {
                let expected = if z < 50e-3 {
                    Complex::cis(-k * z) + Complex::cis(-k * (100e-3 - z)) * r
                } else {
                    Complex::cis(-k * z) * t
                };
                (value - expected).abs()
            })
            .fold(0.0, f64::max);
        assert!(
            worst < 0.015,
            "resistive {resistive}, ψ {psi}: off by {worst}"
        );
    }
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
            full_mesh("fdtd_3d")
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
/// sphere in an open box, 2 ns. `CELLS`, `DURATION` (ns), `THREADS` and
/// `PRECISION` change the cells per wavelength, the time, the CPU's
/// threads and precision; `LOAD`, `resistor` or `diode`, puts one across
/// a 2 mm gap beside the sphere.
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
    let load = match std::env::var("LOAD").as_deref() {
        Ok("resistor") => Some(crate::data::element::Circuit::resistor("50")),
        Ok("diode") => Some(crate::data::element::Circuit::Diode(Box::new(
            serde_json::from_value(serde_json::json!({ "angle": "0", "pitch": "1" })).unwrap(),
        ))),
        _ => None,
    };
    if let Some(circuit) = load {
        project
            .create_element(crate::data::element::ElementInput {
                state: None,
                ports: Vec::new(),
                model: None,
                placing: Default::default(),
                name: "load".into(),
                position: point("8", "30", "30"),
                end: Some(point("10", "30", "30")),
                circuit,
            })
            .unwrap();
    }
    let cells = std::env::var("CELLS").unwrap_or_else(|_| "20".into());
    let duration = std::env::var("DURATION").unwrap_or_else(|_| "2".into());
    let setup = full_mesh(id)
        .with("cells_per_wavelength", &cells)
        .with(
            "threads",
            &std::env::var("THREADS").unwrap_or_else(|_| "0".into()),
        )
        .with("min_cell_size", "0.01")
        .with_choice("stop", "duration")
        .with("duration", &duration);
    let setup = match std::env::var("PRECISION") {
        Ok(precision) if id == "fdtd_3d" => setup.with_choice("precision", &precision),
        _ => setup,
    };
    let started = std::time::Instant::now();
    let results = run_on(&mut project, setup, solver).unwrap();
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
    let values = |data: &ArrayData| match data.complex_values() {
        Some(values) => values.iter().flat_map(|c| [c.re, c.im]).collect(),
        None => real(data).to_vec(),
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
            // Compared on its own.
            OutputData::EnergyBalance(_) => Vec::new(),
            other => panic!("unexpected output {other:?}"),
        })
        .collect()
}

/// The GPU, and the CPU in single precision, step every boundary,
/// materials, conductors and plane waves as the CPU does in double, to
/// single precision.
#[test]
fn the_gpu_and_single_precision_step_as_the_cpu_does() {
    let gpu = super::gpu::probe();
    if let Err(why) = &gpu {
        eprintln!("skipped on the GPU: {why}");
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
                "rod",
                PEC,
                Shape::Cylinder {
                    start: point("8", "6", "21"),
                    end: point("8", "14", "21"),
                    radius: "1.7".into(),
                },
            ))
            .unwrap();
        {
            use odezva_core::data::{
                geometry::Axis,
                node::{NodeInput, NodeKind},
            };
            project
                .create_node(NodeInput::new(
                    "wire",
                    NodeKind::Wire {
                        material: PEC,
                        path: vec![
                            point("18", "8", "6").into(),
                            point("18", "14", "6").into(),
                            point("18", "14", "12").into(),
                        ],
                        radius: "0.1".into(),
                        straight: false,
                    },
                ))
                .unwrap();
            project
                .create_node(NodeInput::new(
                    "sheet",
                    NodeKind::Sheet {
                        axis: Axis::Z,
                        at: "18".into(),
                        material: Some(PEC),
                        profile: Shape::Box {
                            min: Point::new(Some("8".into()), Some("8".into()), None),
                            max: Point::new(Some("16".into()), Some("16".into()), None),
                            bevels: Vec::new(),
                        },
                        thickness: None,
                    },
                ))
                .unwrap();
        }
        plane_wave(&mut project, theta, phi, psi);
        probe(&mut project, Component::X, ("12", "12", "8"));
        probe(&mut project, Component::Y, ("3", "20", "27"));
        probe(&mut project, Component::Z, ("0.5", "0.5", "0.5"));
        line_monitor(&mut project, "6", "11", "30");
        project
            .create_output(OutputInput {
                placing: Default::default(),
                name: "E over time".into(),
                kind: OutputKind::FieldMonitor {
                    field: MonitorField::E,
                    at: Sampling::Times {
                        start: "0.2".into(),
                        end: Some("0.6".into()),
                        every: Some("10".into()),
                    },
                    region: None,
                    precision: Default::default(),
                },
            })
            .unwrap();
        let setup = |id: &str| {
            full_mesh(id)
                .with("cells_per_wavelength", "12")
                .with("min_cell_size", "0.01")
                .with_choice("stop", "energy_decay")
                .with("level_db", "-30")
        };
        let cpu = flat(&run_on(&mut project, setup("fdtd_3d"), &Fdtd3d).unwrap());
        let single = setup("fdtd_3d").with_choice("precision", "single");
        let mut others = vec![("single", run_on(&mut project, single, &Fdtd3d).unwrap())];
        if gpu.is_ok() {
            let gpu = run_on(&mut project, setup("fdtd_3d_gpu"), &Fdtd3dGpu).unwrap();
            others.push(("GPU", gpu));
        }
        for (name, other) in others {
            let other = flat(&other);
            assert_eq!(cpu.len(), other.len());
            for (index, (a, b)) in cpu.iter().zip(&other).enumerate() {
                assert_eq!(
                    a.len(),
                    b.len(),
                    "{side:?}, {name}: output {index} differs in length"
                );
                let peak = a.iter().map(|v| v.abs()).fold(0.0, f64::max);
                let worst = a
                    .iter()
                    .zip(b)
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0, f64::max);
                eprintln!(
                    "{side:?}, {name}: output {index}, peak {peak:.3e}, off by {:.2e}",
                    worst / peak
                );
                assert!(peak > 0.0, "{side:?}: output {index} sees nothing");
                assert!(
                    worst < 1e-4 * peak,
                    "{side:?}, {name}: output {index} is off by {worst} of {peak}"
                );
            }
        }
    }
}

/// Between metal walls the waves near the channel's cutoff barely move
/// along the open ends' PML. Without its stretch κ, a scatterer kept them
/// growing long after the pulse had passed: from 2·10⁻⁴ at 12 ns to
/// 1.3·10⁻³ at 40 ns here, where with κ they keep decaying.
/// A lossy block, on a mesh of 1 mm cubes, lit along z with E along x, in a cell periodic along x; along
/// y either a whole period, `periodic`, or its half between magnetic walls
/// on its planes of symmetry y = 0 and y = 24 mm. The probes' signals.
fn block_in_a_cell(periodic: bool, solver: &dyn Solver) -> Vec<Vec<f64>> {
    let height = if periodic { "48" } else { "24" };
    let mut project = project(("24", height, "40"), Boundary::Periodic, Boundary::Open);
    if !periodic {
        project
            .update_domain(DomainPatch {
                boundaries: Some(Faces {
                    x_min: Some(Boundary::Periodic),
                    x_max: Some(Boundary::Periodic),
                    y_min: Some(Boundary::Magnetic),
                    y_max: Some(Boundary::Magnetic),
                    z_min: Boundary::Open,
                    z_max: Boundary::Open,
                }),
                ..Default::default()
            })
            .unwrap();
    }
    let lossy = material(&mut project, "1", "0.5");
    let top = if periodic { "28" } else { "24" };
    project
        .create_object(ObjectInput::new(
            "block",
            lossy,
            cuboid(("8", "20", "16"), ("16", top, "24")),
        ))
        .unwrap();
    plane_wave(&mut project, "0", "0", "0");
    for at in [("12", "12", "8"), ("12", "20", "20"), ("4", "22", "32")] {
        probe(&mut project, Component::X, at);
    }
    let results = run_on(
        &mut project,
        full_mesh(&solver.info().id)
            .with("cells_per_wavelength", "29.5")
            .with_choice("stop", "duration")
            .with("duration", "2"),
        solver,
    )
    .unwrap();
    (0..3).map(|index| signal(&results, index).2).collect()
}

#[test]
fn a_magnetic_wall_on_a_plane_of_symmetry_leaves_the_fields_as_they_were() {
    // Each cell of the whole period's half takes the same update as its
    // image; only the order of sums differs.
    let whole = block_in_a_cell(true, &Fdtd3d);
    let half = block_in_a_cell(false, &Fdtd3d);
    differ_by_at_most(&whole, &half, 1e-12);
    match super::gpu::probe() {
        Ok(_) => differ_by_at_most(&whole, &block_in_a_cell(false, &Fdtd3dGpu), 1e-4),
        Err(why) => eprintln!("skipped: {why}"),
    }
}

fn differ_by_at_most(whole: &[Vec<f64>], half: &[Vec<f64>], share: f64) {
    for (index, (a, b)) in whole.iter().zip(half).enumerate() {
        let peak = a.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
        let worst = a
            .iter()
            .zip(b)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max);
        eprintln!("probe {index}: off by {:.2e} of {peak:.3e}", worst / peak);
        assert!(
            worst < share * peak,
            "probe {index}: off by {}",
            worst / peak
        );
    }
}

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
        full_mesh("fdtd_3d")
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

/// The 2 mm periodic cell of the slab tests, a slab of `slab` from 40 to
/// 50 mm, E at ψ, and monitors along the middle at 3, 5 and 8 GHz.
fn slab_cell(slab: NormalMaterial<String>, psi: &str) -> Project {
    let mut project = project(("2", "2", "100"), Boundary::Periodic, Boundary::Open);
    let slab = named(&mut project, "slab", slab);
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
    project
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
        for (psi, component) in [("0", 0), ("90", 1)] {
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
        let reflected = fixed
            .iter()
            .filter(|(z, _)| *z < 30e-3)
            .map(|(z, value)| {
                (*value - Complex::cis(-2.0 * PI * [3e9, 5e9, 8e9][index] / C_0 * z)).abs()
            })
            .fold(0.0, f64::max);
        assert!(
            reflected > 0.05,
            "monitor {index}: the slab reflects {reflected}"
        );
        assert!(
            worst < 0.005,
            "monitor {index}: fixed and general differ by {worst}"
        );
    }
}

/// E behind 50 mm of χ⁽²⁾ or χ⁽³⁾ (ε_r 1) that a 3 GHz tone burst of 10
/// cycles crosses at normal incidence, E at ψ: `(step, values)`.
fn behind_a_nonlinear_slab(
    chi2: Option<&str>,
    chi3: Option<&str>,
    psi: &str,
    component: Component,
) -> (f64, Vec<f64>) {
    use crate::data::{
        material::Nonlinear,
        signal::{SignalInput, SignalKind},
    };
    let mut project = project(("2", "2", "100"), Boundary::Periodic, Boundary::Open);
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
            cuboid(("0", "0", "20"), ("2", "2", "70")),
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
    plane_wave(&mut project, "0", "0", psi);
    project
        .update_excitation(
            crate::data::excitation::ExcitationId(0),
            crate::data::excitation::ExcitationPatch {
                signal: Some(burst),
                ..Default::default()
            },
        )
        .unwrap();
    probe(&mut project, component, ("1", "1", "90"));
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "40")
            .with("min_cell_size", "0.01")
            .with_choice("stop", "duration")
            .with("duration", "6"),
    )
    .unwrap();
    let (_, step, values) = signal(&results, 0);
    (step, values)
}

#[test]
fn nonlinear_slabs_generate_harmonics_as_the_weak_field_solution_says() {
    for (psi, component) in [("0", Component::X), ("90", Component::Y)] {
        let (step, linear) = behind_a_nonlinear_slab(None, None, psi, component);
        // As in 1D: phase matched in ε_r = 1, a weak nonlinearity adds
        // −(L/2c) d/dt (χ⁽²⁾E² + χ⁽³⁾E³) of the passing wave.
        for (chi2, chi3) in [(Some("1e-3"), None), (None, Some("1e-3"))] {
            let (_, nonlinear) = behind_a_nonlinear_slab(chi2, chi3, psi, component);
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
fn a_sudden_permittivity_switch_splits_a_pulse_as_d_and_b_continuity_say() {
    // As in 1D: ε_r jumps from 1 to 4 at 2 ns in 100–1900 mm while the
    // pulse is inside, so it splits into E_f = (ε₁/ε₂ + n₁/n₂)/2 = 0.375
    // and E_b = (ε₁/ε₂ − n₁/n₂)/2 = −0.125 of the incident E.
    let mut project = project(("2", "2", "2000"), Boundary::Periodic, Boundary::Open);
    let switched = named(
        &mut project,
        "switched",
        normal("2.5 + 1.5 * tanh(($t - 2) / 0.005)"),
    );
    project
        .create_object(ObjectInput::new(
            "switched",
            switched,
            cuboid(("0", "0", "100"), ("2", "2", "1900")),
        ))
        .unwrap();
    plane_wave(&mut project, "0", "0", "0");
    probe(&mut project, Component::X, ("1", "1", "200"));
    probe(&mut project, Component::X, ("1", "1", "800"));
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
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
    assert!((incident - 1.0).abs() < 0.01, "incident peak {incident}");
    let backward = peak(0, 2.5e-9, 4.8e-9) / incident;
    let forward = peak(1, 2.5e-9, 4.8e-9) / incident;
    assert!((forward - 0.375).abs() < 0.01, "forward {forward}");
    assert!((backward - 0.125).abs() < 0.01, "backward {backward}");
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

/// The analytic field along the axis of a perfectly conducting cylinder
/// along y, `radius` m at `center` (x, z), at (x, z) m, for a unit plane
/// wave along +z with phase 0 at z = 0 (e^{jωt}): E_y when E is `along`
/// it, else η H_y.
fn pec_rod_field(
    frequency: f64,
    along: bool,
    radius: f64,
    center: (f64, f64),
    (x, z): (f64, f64),
) -> Complex {
    const TERMS: usize = 24;
    let k = 2.0 * PI * frequency / C_0;
    let (dx, dz) = (x - center.0, z - center.1);
    let rho = dx.hypot(dz);
    let angle = dx.atan2(dz);
    let j = |n: i32, x: f64| bessel_j(n, x);
    let dj = |n: i32, x: f64| (j(n - 1, x) - j(n + 1, x)) / 2.0;
    let ya = bessel_y(TERMS + 2, k * radius);
    let yr = bessel_y(TERMS + 2, k * rho);
    let y_minus = |y: &[f64], n: i32| if n == 0 { -y[1] } else { y[n as usize - 1] };
    let mut total = Complex::new(0.0, 0.0);
    for n in 0..TERMS as i32 {
        let ka = k * radius;
        // The outgoing Hankel function Hₙ⁽²⁾ = Jₙ − j Yₙ at the wall.
        let (value, wall) = if along {
            (j(n, ka), Complex::new(j(n, ka), -ya[n as usize]))
        } else {
            (
                dj(n, ka),
                Complex::new(dj(n, ka), -(y_minus(&ya, n) - ya[n as usize + 1]) / 2.0),
            )
        };
        let a = Complex::new(-value, 0.0) / wall;
        let radial =
            Complex::new(j(n, k * rho), 0.0) + a * Complex::new(j(n, k * rho), -yr[n as usize]);
        let weight = if n == 0 { 1.0 } else { 2.0 };
        total += Complex::cis(-PI / 2.0 * n as f64) * radial * (weight * (n as f64 * angle).cos());
    }
    Complex::cis(-k * center.1) * total
}

/// The largest error of the field along a perfectly conducting cylinder
/// along y, 12 mm across, in a cell periodic along y, against the series,
/// over the lines through its center at 5 GHz: E along the axis
/// (`along`) or in the plane; at `cells` per wavelength with `subpixel`
/// samples.
fn pec_rod_error(along: bool, cells: &str, subpixel: &str) -> f64 {
    let mut project = Project::new(
        "fdtd 3d".into(),
        Dimension::Three,
        Units::default(),
        Interval::new("1".into(), "10".into()),
    )
    .unwrap();
    // Tests set the padding they rely on.
    project
        .update_domain(crate::data::domain::DomainPatch {
            padding: Some(crate::data::domain::Faces::all(
                crate::data::domain::Dimension::Three,
                "0".to_owned(),
            )),
            ..Default::default()
        })
        .unwrap();
    project
        .update_domain(DomainPatch {
            boundaries: Some(Faces {
                x_min: Some(Boundary::Open),
                x_max: Some(Boundary::Open),
                y_min: Some(Boundary::Periodic),
                y_max: Some(Boundary::Periodic),
                z_min: Boundary::Open,
                z_max: Boundary::Open,
            }),
            padding: Some(Faces::all(Dimension::Three, "0".to_owned())),
            ..Default::default()
        })
        .unwrap();
    project
        .create_object(ObjectInput::new(
            "space",
            VACUUM,
            cuboid(("0", "0", "0"), ("60", "2", "60")),
        ))
        .unwrap();
    project
        .create_object(ObjectInput::new(
            "rod",
            PEC,
            Shape::Cylinder {
                start: point("30", "0", "30"),
                end: point("30", "2", "30"),
                radius: "6".into(),
            },
        ))
        .unwrap();
    plane_wave(&mut project, "0", "0", if along { "90" } else { "0" });
    let field = if along {
        MonitorField::E
    } else {
        MonitorField::H
    };
    for (min, max) in [
        (("0", "1", "30"), ("60", "1", "30")),
        (("30", "1", "0"), ("30", "1", "60")),
    ] {
        project
            .create_output(OutputInput {
                placing: Default::default(),
                name: format!("{field:?} from {min:?}"),
                kind: OutputKind::FieldMonitor {
                    field,
                    at: Sampling::Frequency {
                        frequency: "5".into(),
                    },
                    region: Some(Region {
                        min: point(min.0, min.1, min.2),
                        max: point(max.0, max.1, max.2),
                    }),
                    precision: Default::default(),
                },
            })
            .unwrap();
    }
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", cells)
            .with("min_cell_size", "0.01")
            .with("subpixel", subpixel)
            .with_choice("stop", "duration")
            .with("duration", "3"),
    )
    .unwrap();
    let eta = (super::medium::MU_0 / super::medium::EPS_0).sqrt();
    let scale = if along { 1.0 } else { eta };
    let mut worst: f64 = 0.0;
    for index in 0..2 {
        let OutputData::FieldSnapshot(snapshot) = &results.outputs[index].data else {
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
        for (k, value) in values.iter().enumerate() {
            // On the grid line nearest the center.
            let at = if index == 0 {
                (x[k % x.len()], z[0])
            } else {
                (x[0], z[k % z.len()])
            };
            let rho = (at.0 - 30e-3).hypot(at.1 - 30e-3);
            // The wall's neighborhood is interpolated across it, and the
            // open faces' layers reflect a little of what scatters.
            let inside = |v: f64| (8e-3..=52e-3).contains(&v);
            if rho < 7.5e-3 || !inside(at.0) || !inside(at.1) {
                continue;
            }
            let expected = pec_rod_field(5e9, along, 6e-3, (30e-3, 30e-3), at);
            worst = worst.max((*value * scale - expected).abs());
        }
    }
    worst
}

#[test]
fn conducting_cylinders_scatter_as_the_series_says_with_conformal_walls() {
    // H along the axis: the cut faces' contours bring the staircase's 8 %
    // to 2 % and 0.7 % at 15 and 30 cells per wavelength. E along it: 4.9 %
    // and 2.6 %, against the staircase's 14 %, first order as in 2D.
    for (along, coarse_limit, fine_limit) in [(false, 0.025, 0.01), (true, 0.06, 0.035)] {
        let (coarse, fine, staircase) = (
            pec_rod_error(along, "15", "4"),
            pec_rod_error(along, "30", "4"),
            pec_rod_error(along, "30", "1"),
        );
        assert!(
            coarse < coarse_limit && fine < fine_limit,
            "E along the axis {along}: {coarse} and {fine}"
        );
        assert!(
            staircase > 4.0 * fine,
            "E along the axis {along}: the staircase's {staircase}"
        );
    }
}

fn lossy_metal(project: &mut Project, sigma: &str) -> MaterialId {
    project
        .create_material(MaterialInput {
            name: format!("metal {sigma}"),
            preview_color: None,
            kind: MaterialKind::LossyMetal(crate::data::material::lossy_metal::LossyMetal {
                sigma: sigma.into(),
                mu_r: "1".into(),
            }),
        })
        .unwrap()
}

#[test]
fn a_lossy_metal_plate_reflects_what_its_surface_impedance_says() {
    // σ = 100 S/m: |R| is 0.92–0.97 over the band, so a perfect
    // conductor's standing wave would be off by several percent.
    let eta = (super::medium::MU_0 / super::medium::EPS_0).sqrt();
    for (psi, component) in [("0", 0), ("90", 1)] {
        let mut project = project(("2", "2", "60"), Boundary::Periodic, Boundary::Open);
        let metal = lossy_metal(&mut project, "100");
        project
            .create_object(ObjectInput::new(
                "plate",
                metal,
                cuboid(("0", "0", "40"), ("2", "2", "50")),
            ))
            .unwrap();
        plane_wave(&mut project, "0", "0", psi);
        for frequency in ["3", "5", "8"] {
            line_monitor(&mut project, frequency, "1", "60");
        }
        energy_balance(&mut project);
        let results = run(&mut project, "60");
        // What the metal's walls absorb is what the plate does not
        // reflect.
        let balance = balance_of(&results);
        let incident = real(&balance.incident.data);
        let absorbed = row(&balance.materials, 0);
        let residual = real(&balance.residual.data);
        let mut off: f64 = 0.0;
        for (k, &frequency) in real(&balance.frequencies.data).iter().enumerate() {
            if !(2e9..=9e9).contains(&frequency) {
                continue;
            }
            let z = crate::data::material::lossy_metal::surface_impedance(100.0, 1.0, frequency);
            let r = (z - Complex::new(eta, 0.0)) / (z + Complex::new(eta, 0.0));
            off = off
                .max((absorbed[k] / incident[k] - (1.0 - r.abs().powi(2))).abs())
                .max((residual[k] / incident[k]).abs());
        }
        eprintln!("ψ {psi}: the metal's balance is off by up to {off:.2e}");
        assert!(
            off < 2e-3,
            "ψ {psi}: the metal's balance is off by up to {off}"
        );
        for (index, frequency) in [3e9, 5e9, 8e9].into_iter().enumerate() {
            let k = 2.0 * PI * frequency / C_0;
            let z = crate::data::material::lossy_metal::surface_impedance(100.0, 1.0, frequency);
            let r = (z - Complex::new(eta, 0.0)) / (z + Complex::new(eta, 0.0));
            let worst = along_z(&results, index, component)
                .into_iter()
                .filter(|(z, _)| *z < 39e-3)
                .map(|(z, value)| {
                    let expected = Complex::cis(-k * z) + r * Complex::cis(-k * (80e-3 - z));
                    (value - expected).abs()
                })
                .fold(0.0, f64::max);
            assert!(worst < 0.015, "ψ {psi} at {frequency} Hz: off by {worst}");
        }
    }
}

#[test]
fn a_lossy_metal_face_another_object_cuts_keeps_its_loss() {
    // The plate's lit face at z = 40 mm belongs to the air box placed
    // after it, as overlapping solids leave it. Its wall must absorb and
    // reflect as the plate drawn alone does, conformal and on the
    // staircase, where it must not move a cell into the metal either; the
    // conformal one as the surface impedance says.
    let eta = (super::medium::MU_0 / super::medium::EPS_0).sqrt();
    for subpixel in ["4", "1"] {
        let mut runs = Vec::new();
        for cut in [false, true] {
            let mut project = project(("2", "2", "60"), Boundary::Periodic, Boundary::Open);
            let metal = lossy_metal(&mut project, "100");
            let air = material(&mut project, "1", "0");
            let objects = if cut {
                vec![("block", metal, "30", "50"), ("cut", air, "20", "40")]
            } else {
                vec![("plate", metal, "40", "50")]
            };
            for (name, material, from, to) in objects {
                project
                    .create_object(ObjectInput::new(
                        name,
                        material,
                        cuboid(("0", "0", from), ("2", "2", to)),
                    ))
                    .unwrap();
            }
            plane_wave(&mut project, "0", "0", "0");
            line_monitor(&mut project, "5", "1", "60");
            energy_balance(&mut project);
            let results = run_setup(
                &mut project,
                full_mesh("fdtd_3d")
                    .with("cells_per_wavelength", "60")
                    .with("min_cell_size", "0.01")
                    .with("subpixel", subpixel)
                    .with_choice("stop", "energy_decay")
                    .with("level_db", "-60"),
            )
            .unwrap();
            let balance = balance_of(&results);
            let frequencies = real(&balance.frequencies.data).to_vec();
            let incident = real(&balance.incident.data);
            let absorbed: Vec<f64> = row(&balance.materials, 0)
                .iter()
                .zip(incident)
                .map(|(a, i)| a / i)
                .collect();
            // The standing wave before the face at 5 GHz, off the one a
            // wall at 40 mm makes.
            let k = 2.0 * PI * 5e9 / C_0;
            let z = crate::data::material::lossy_metal::surface_impedance(100.0, 1.0, 5e9);
            let r = (z - Complex::new(eta, 0.0)) / (z + Complex::new(eta, 0.0));
            let field = along_z(&results, 0, 0)
                .into_iter()
                .filter(|(z, _)| (21e-3..39e-3).contains(z))
                .map(|(z, value)| {
                    let expected = Complex::cis(-k * z) + r * Complex::cis(-k * (80e-3 - z));
                    (value - expected).abs()
                })
                .fold(0.0, f64::max);
            runs.push((frequencies, absorbed, field));
        }
        let ((frequencies, alone, alone_field), (_, cut, cut_field)) = (&runs[0], &runs[1]);
        let mut apart: f64 = 0.0;
        let mut analytic: f64 = 0.0;
        for (k, &frequency) in frequencies.iter().enumerate() {
            if !(2e9..=9e9).contains(&frequency) {
                continue;
            }
            let z = crate::data::material::lossy_metal::surface_impedance(100.0, 1.0, frequency);
            let r = (z - Complex::new(eta, 0.0)) / (z + Complex::new(eta, 0.0));
            apart = apart.max((cut[k] - alone[k]).abs());
            analytic = analytic.max((cut[k] - (1.0 - r.abs().powi(2))).abs());
        }
        eprintln!(
            "subpixel {subpixel}: absorption {apart:.2e} from the plate alone's, {analytic:.2e} \
             from the analytic; the field {cut_field:.2e} from a wall at 40 mm, the plate \
             alone's {alone_field:.2e}"
        );
        // The cut adds mesh lines, so the two staircases differ a little.
        assert!(
            apart < 2e-3,
            "subpixel {subpixel}: absorption {apart} apart"
        );
        assert!(
            *cut_field < 0.015,
            "subpixel {subpixel}: the field {cut_field} off"
        );
        if subpixel == "4" {
            assert!(analytic < 2e-3, "absorption {analytic} from the analytic");
        }
    }
}

#[test]
fn curved_walls_stay_stable_over_a_long_run() {
    // A perfectly conducting and a lossy metal sphere cut faces at every
    // share; their floors keep the uncut time step. Over some 3·10⁴ steps
    // the field decays and never grows back.
    let mut project = project(("12", "12", "40"), Boundary::Periodic, Boundary::Open);
    let metal = lossy_metal(&mut project, "1e4");
    for (name, material, z) in [("pec", PEC, "12"), ("metal", metal, "28")] {
        project
            .create_object(ObjectInput::new(
                name,
                material,
                Shape::Sphere {
                    center: point("6", "6", z),
                    radius: "4.3".into(),
                },
            ))
            .unwrap();
    }
    plane_wave(&mut project, "0", "0", "40");
    probe(&mut project, Component::X, ("2", "3", "20"));
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "30")
            .with("min_cell_size", "0.01")
            .with_choice("stop", "duration")
            .with("duration", "50"),
    )
    .unwrap();
    let (_, _, values) = signal(&results, 0);
    let peak = values.iter().fold(0.0f64, |p, v| p.max(v.abs()));
    let tail = values[values.len() * 9 / 10..]
        .iter()
        .fold(0.0f64, |p, v| p.max(v.abs()));
    assert!(
        tail < 1e-5 * peak,
        "the tail is {} of the peak",
        tail / peak
    );
}

#[test]
fn a_conductor_in_a_dispersive_medium_runs_and_stays_stable() {
    // A conductor's small faces borrow area only from neighbors whose E
    // all take the main update: a dispersive medium's E steps its own,
    // which the borrowed terms cannot join. Such a sphere was refused.
    use crate::data::material::DispersionTerm;
    let mut project = project(("12", "12", "40"), Boundary::Periodic, Boundary::Open);
    let lorentz = named(
        &mut project,
        "lorentz",
        NormalMaterial {
            electric_dispersion: vec![DispersionTerm::Lorentz {
                delta: "1".into(),
                resonance_frequency: "12".into(),
                damping: "1".into(),
            }],
            ..normal("2")
        },
    );
    project
        .create_object(ObjectInput::new(
            "slab",
            lorentz,
            cuboid(("0", "0", "16"), ("12", "12", "24")),
        ))
        .unwrap();
    project
        .create_object(ObjectInput::new(
            "pec",
            PEC,
            Shape::Sphere {
                center: point("6", "6", "16"),
                radius: "4.3".into(),
            },
        ))
        .unwrap();
    plane_wave(&mut project, "0", "0", "40");
    probe(&mut project, Component::X, ("2", "3", "30"));
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "30")
            .with("min_cell_size", "0.01")
            .with_choice("stop", "duration")
            .with("duration", "25"),
    )
    .unwrap();
    let (_, _, values) = signal(&results, 0);
    let peak = values.iter().fold(0.0f64, |p, v| p.max(v.abs()));
    let tail = values[values.len() * 9 / 10..]
        .iter()
        .fold(0.0f64, |p, v| p.max(v.abs()));
    eprintln!("the tail is {:.1e} of the peak", tail / peak);
    assert!(
        tail < 1e-4 * peak,
        "the tail is {} of the peak",
        tail / peak
    );
}

#[test]
fn general_materials_step_on_the_gpu_as_on_the_cpu() {
    use crate::data::material::{DispersionTerm, Nonlinear};
    if let Err(why) = super::gpu::probe() {
        eprintln!("skipped: {why}");
        return;
    }
    // A graded Lorentz slab whose term varies in time, a Drude sphere
    // with magnetic Debye terms whose ε_r and σ_m switch, and a χ⁽³⁾
    // block, crossed obliquely in an open box.
    let mut project = project(("24", "24", "30"), Boundary::Open, Boundary::Open);
    let lorentz = named(
        &mut project,
        "lorentz",
        NormalMaterial {
            electric_dispersion: vec![DispersionTerm::Lorentz {
                delta: "1 + ($z - 6) / 4 + 0.3 * sin(20 * $t)".into(),
                resonance_frequency: "7".into(),
                damping: "1".into(),
            }],
            ..normal("2")
        },
    );
    let drude = named(
        &mut project,
        "drude",
        NormalMaterial {
            electric_dispersion: vec![DispersionTerm::Drude {
                plasma_frequency: "6".into(),
                collision_frequency: "2".into(),
            }],
            magnetic_dispersion: vec![DispersionTerm::Debye {
                delta: "1".into(),
                relaxation_time: "0.03".into(),
            }],
            sigma_m: "1000 + 1000 * tanh(($t - 0.7) / 0.05)".into(),
            ..normal("3 + 0.5 * tanh(($t - 0.5) / 0.1)")
        },
    );
    let kerr = named(
        &mut project,
        "kerr",
        NormalMaterial {
            nonlinear: Some(Nonlinear {
                chi2: Some("0.02".into()),
                chi3: Some("0.05".into()),
            }),
            ..normal("1.5")
        },
    );
    project
        .create_object(ObjectInput::new(
            "slab",
            lorentz,
            cuboid(("8", "8", "6"), ("16", "16", "10")),
        ))
        .unwrap();
    project
        .create_object(ObjectInput::new(
            "sphere",
            drude,
            Shape::Sphere {
                center: point("12", "12", "16"),
                radius: "3".into(),
            },
        ))
        .unwrap();
    project
        .create_object(ObjectInput::new(
            "block",
            kerr,
            cuboid(("6", "6", "21"), ("18", "18", "25")),
        ))
        .unwrap();
    plane_wave(&mut project, "25", "30", "60");
    probe(&mut project, Component::X, ("12", "12", "27"));
    probe(&mut project, Component::Y, ("8", "15", "13"));
    line_monitor(&mut project, "6", "11", "30");
    let setup = |id: &str| {
        full_mesh(id)
            .with("cells_per_wavelength", "12")
            .with("min_cell_size", "0.01")
            .with_choice("stop", "duration")
            .with("duration", "1.5")
    };
    let cpu = run_on(&mut project, setup("fdtd_3d"), &Fdtd3d).unwrap();
    let gpu = run_on(&mut project, setup("fdtd_3d_gpu"), &Fdtd3dGpu).unwrap();
    for (index, (a, b)) in flat(&cpu).iter().zip(&flat(&gpu)).enumerate() {
        let peak = a.iter().map(|v| v.abs()).fold(0.0, f64::max);
        let worst = a
            .iter()
            .zip(b)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max);
        eprintln!(
            "output {index}, peak {peak:.3e}, off by {:.2e}",
            worst / peak
        );
        assert!(peak > 0.0, "output {index} sees nothing");
        assert!(
            worst < 1e-4 * peak,
            "output {index} is off by {worst} of {peak}"
        );
    }
}

/// A port on `face` with eigenmodes `numbers`, over the whole face.
fn eigen_port(project: &mut Project, name: &str, face: Face, numbers: &[u32]) {
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: name.into(),
            signal: None,
            kind: ExcitationKind::WaveguidePort {
                direction: None,
                face,
                region: None,
                modes: numbers
                    .iter()
                    .map(|&number| Mode::Eigenmode {
                        voltage: None,
                        current: None,
                        system: None,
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

/// A mesh diagnostic's number.
fn mesh_number(results: &Results<Array>, name: &str) -> f64 {
    let diagnostic = results
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.id == "mesh")
        .expect("a mesh diagnostic");
    match &diagnostic.values[name] {
        crate::jobs::results::DiagnosticValue::Number { value, .. } => *value,
        _ => panic!("{name} is not a number"),
    }
}

/// A guide of vacuum from the origin to `size` mm between electric walls
/// along x and y, open along z, over `band` GHz.
fn guide(size: (&str, &str, &str), band: (&str, &str)) -> Project {
    let mut project = Project::new(
        "guide".into(),
        Dimension::Three,
        Units::default(),
        Interval::new(band.0.into(), band.1.into()),
    )
    .unwrap();
    // Tests set the padding they rely on.
    project
        .update_domain(crate::data::domain::DomainPatch {
            padding: Some(crate::data::domain::Faces::all(
                crate::data::domain::Dimension::Three,
                "0".to_owned(),
            )),
            ..Default::default()
        })
        .unwrap();
    project
        .update_domain(DomainPatch {
            boundaries: Some(Faces {
                x_min: Some(Boundary::Electric),
                x_max: Some(Boundary::Electric),
                y_min: Some(Boundary::Electric),
                y_max: Some(Boundary::Electric),
                z_min: Boundary::Open,
                z_max: Boundary::Open,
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

/// A port run at `cells` per wavelength with a 24-cell PML, to −50 dB.
fn port_run(project: &mut Project, cells: &str) -> Results<Array> {
    port_run_with(project, cells, "4")
}

fn port_run_with(project: &mut Project, cells: &str, subpixel: &str) -> Results<Array> {
    let results = run_setup(
        project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", cells)
            .with("pml_cells", "24")
            .with("subpixel", subpixel)
            .with("min_cell_size", "0.01")
            .with("frequency_points", "31")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-50")
            .with_diagnostic("mesh"),
    )
    .unwrap();
    for warning in &results.warnings {
        eprintln!("warning: {warning}");
    }
    results
}

#[test]
fn a_straight_rectangular_guide_transmits_te10_with_the_grids_phase() {
    // 20 × 10 mm, 40 mm long, 9–12 GHz: TE10 cuts off at 7.49 GHz, the
    // next modes at 15 GHz. Its plane waves meet the PML at up to 50°,
    // where 12 cells of 2 mm reflect 1 %: the run takes 24.
    let mut project = guide(("20", "10", "40"), ("9", "12"));
    eigen_port(&mut project, "in", Face::ZMin, &[1]);
    eigen_port(&mut project, "out", Face::ZMax, &[1]);
    s_parameters(&mut project);
    let results = port_run(&mut project, "12");
    let (frequencies, n, s) = s_matrix(&results);
    assert_eq!(n, 2);
    // The grid's own TE10: κ² = ω̃²/c² − (2/Δx · sin(πΔx/2a))², β from κ.
    let dt = mesh_number(&results, "dt");
    let cell = |axis: &str| {
        let diagnostic = results
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.id == "mesh")
            .expect("a mesh diagnostic");
        let sizes = real(&diagnostic.arrays[&format!("cell_size_{axis}")].array.data);
        sizes[sizes.len() / 2]
    };
    let (dx, dz) = (cell("x"), cell("z"));
    let (mut reflected, mut magnitude, mut phase): (f64, f64, f64) = (0.0, 0.0, 0.0);
    for (k, &f) in frequencies.iter().enumerate() {
        let at = |i: usize, j: usize| s[(k * n + i) * n + j];
        let omega = 2.0 / dt * (PI * f * dt).sin();
        let kc = 2.0 / dx * (PI * dx / 40e-3).sin();
        let kappa = ((omega / C_0).powi(2) - kc * kc).sqrt();
        let beta = 2.0 / dz * (kappa * dz / 2.0).asin();
        reflected = reflected.max(at(0, 0).abs());
        magnitude = magnitude.max((at(1, 0).abs() - 1.0).abs());
        phase = phase.max((at(1, 0) * Complex::cis(beta * 40e-3)).arg().abs());
    }
    eprintln!("|S11| ≤ {reflected:.2e}, ||S21| − 1| ≤ {magnitude:.2e}, phase ≤ {phase:.2e}");
    assert!(reflected < 2e-4, "|S11| up to {reflected}");
    assert!(magnitude < 2e-4, "|S21| off by up to {magnitude}");
    assert!(phase < 2e-4, "S21's phase off by up to {phase}");
}

/// S11 and S21 of a metal post across a WR-90 guide, 0.3 mm in radius,
/// at 8 to 12 GHz, with `thin_cylinders` as given; and the mesh's cells.
fn post_in_a_guide(thin_cylinders: &str) -> (Vec<Complex>, Vec<Complex>, f64, Vec<String>) {
    post_in_a_guide_at(thin_cylinders, "15", "0.3")
}

fn post_in_a_guide_at(
    thin_cylinders: &str,
    cells: &str,
    radius: &str,
) -> (Vec<Complex>, Vec<Complex>, f64, Vec<String>) {
    let mut project = guide(("22.86", "10.16", "40"), ("8", "12"));
    project
        .create_object(ObjectInput::new(
            "post",
            PEC,
            Shape::Cylinder {
                start: point("11.43", "0", "20"),
                end: point("11.43", "10.16", "20"),
                radius: radius.into(),
            },
        ))
        .unwrap();
    eigen_port(&mut project, "in", Face::ZMin, &[1]);
    eigen_port(&mut project, "out", Face::ZMax, &[1]);
    s_parameters(&mut project);
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", cells)
            .with("thin_cylinders", thin_cylinders)
            .with("pml_cells", "24")
            .with("frequency_points", "21")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-50")
            .with_diagnostic("mesh"),
    )
    .unwrap();
    let (_, n, s) = s_matrix(&results);
    let entry = |i: usize, j: usize| {
        s.chunks(n * n)
            .map(|matrix| matrix[i * n + j])
            .collect::<Vec<_>>()
    };
    let cells = mesh_number(&results, "cells");
    (entry(0, 0), entry(1, 0), cells, results.warnings.clone())
}

/// |S11| of a centered metal post of radius `radius` (m) across WR-90 at
/// `frequency`, as a shunt reactance (Marcuvitz, Waveguide Handbook 5.11).
fn marcuvitz_post(radius: f64, frequency: f64) -> f64 {
    let a = 22.86e-3;
    let lambda = C_0 / frequency;
    let guided = lambda / (1.0 - (lambda / (2.0 * a)).powi(2)).sqrt();
    let sum: f64 = (3..2001)
        .step_by(2)
        .map(|n| {
            let n = n as f64;
            1.0 / (n * n - (2.0 * a / lambda).powi(2)).sqrt() - 1.0 / n
        })
        .sum();
    let s = (4.0 * a / (PI * 2.0 * radius)).ln() - 2.0 + 2.0 * sum;
    let x = a / (2.0 * guided) * s;
    1.0 / (1.0 + 4.0 * x * x).sqrt()
}

#[test]
fn a_thin_wire_post_reflects_as_its_radius_says() {
    // 0.1 mm against cells of 0.8 mm: as the bare edges' 2/ln(Δ/r) had
    // it, the post read as 0.15 mm, |S11| up to 0.05 high.
    let (s11, _, _, warnings) = post_in_a_guide_at("0.3", "30", "0.1");
    assert!(warnings.iter().any(|w| w.contains("thin wire")));
    let worst = s11
        .iter()
        .enumerate()
        .map(|(k, s)| (s.abs() - marcuvitz_post(0.1e-3, 8e9 + 0.2e9 * k as f64)).abs())
        .fold(0.0, f64::max);
    eprintln!("||S11| − Marcuvitz's| ≤ {worst:.4}");
    assert!(worst < 0.01, "|S11| off by up to {worst}");
}

#[test]
fn a_thin_post_among_fine_cells_is_meshed_as_a_solid() {
    // A 1 mm post asks for 0.25 mm cells, which reach a 0.15 mm post
    // 0.6 mm from it: finer than a wire of that radius takes.
    let mut project = guide(("22.86", "10.16", "40"), ("8", "12"));
    for (name, x, radius) in [("thick", "11.43", "1"), ("thin", "13.18", "0.15")] {
        project
            .create_object(ObjectInput::new(
                name,
                PEC,
                Shape::Cylinder {
                    start: point(x, "0", "20"),
                    end: point(x, "10.16", "20"),
                    radius: radius.into(),
                },
            ))
            .unwrap();
    }
    eigen_port(&mut project, "in", Face::ZMin, &[1]);
    eigen_port(&mut project, "out", Face::ZMax, &[1]);
    s_parameters(&mut project);
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "15")
            .with("pml_cells", "12")
            .with("frequency_points", "5")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-30"),
    )
    .unwrap();
    assert!(
        !results.warnings.iter().any(|w| w.contains("thin wire")),
        "{:?}",
        results.warnings
    );
}

#[test]
fn a_thin_post_runs_as_a_wire_and_scatters_as_the_meshed_post() {
    let (s11_meshed, s21_meshed, meshed_cells, _) = post_in_a_guide("0");
    let (s11_wire, s21_wire, wire_cells, warnings) = post_in_a_guide("0.3");
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("'post' runs as a thin wire")),
        "{warnings:?}"
    );
    let differ = |a: &[Complex], b: &[Complex]| {
        a.iter()
            .zip(b)
            .map(|(a, b)| (*a - *b).abs())
            .fold(0.0, f64::max)
    };
    let (d11, d21) = (
        differ(&s11_meshed, &s11_wire),
        differ(&s21_meshed, &s21_wire),
    );
    eprintln!(
        "cells {meshed_cells} meshed, {wire_cells} as a wire; |ΔS11| ≤ {d11:.3}, |ΔS21| ≤ {d21:.3}; \
         |S11| {:.3} to {:.3}",
        s11_meshed[0].abs(),
        s11_meshed.last().unwrap().abs()
    );
    assert!(wire_cells < meshed_cells / 2.0);
    assert!(d11 < 0.01 && d21 < 0.01);
}

#[test]
fn port_modes_are_surveyed_without_a_run() {
    // 20 × 10 mm at 9–12 GHz: TE10 cuts off at 7.49 GHz, the rest at 15 GHz
    // and above.
    let mut project = guide(("20", "10", "40"), ("9", "12"));
    eigen_port(&mut project, "in", Face::ZMin, &[1]);
    let setup = project
        .create_setup(SetupInput {
            name: "td".into(),
            setup: full_mesh("fdtd_3d").with("cells_per_wavelength", "12"),
        })
        .unwrap();
    let spec = JobSpec::new(&project, setup, None).unwrap();
    let survey = crate::jobs::solver::port_modes_job(&spec, &Fdtd3d)
        .unwrap()
        .expect("the 3D FDTD solves port modes");
    let frequency = match &survey.values["mode_frequency"] {
        crate::jobs::results::DiagnosticValue::Number { value, .. } => *value,
        _ => panic!("no mode frequency"),
    };
    let n_eff = real(&survey.arrays["0.n_eff"].array.data).to_vec();
    let cutoff = real(&survey.arrays["0.cutoff"].array.data).to_vec();
    assert_eq!(n_eff.len(), 1 + 4);
    let analytic = (1.0 - (7.4948e9 / frequency).powi(2)).sqrt();
    assert!(
        (n_eff[0] - analytic).abs() < 0.02,
        "{n_eff:?} against {analytic}"
    );
    assert!(n_eff[1..].iter().all(|&n| n == 0.0), "{n_eff:?}");
    assert!((cutoff[0] / 7.4948e9 - 1.0).abs() < 0.02, "{cutoff:?}");
    // TE10's E is along y, the face's v, peaking in the middle of x.
    let (e_u, e_v) = (&survey.arrays["0.e_u"].array, &survey.arrays["0.e_v"].array);
    let (nu, nv) = (e_u.shape[1], e_u.shape[2]);
    let (e_u, e_v) = (real(&e_u.data), real(&e_v.data));
    let peak = |e: &[f64]| e[..nu * nv].iter().fold(0.0_f64, |m, v| m.max(v.abs()));
    assert!(
        peak(e_u) < 1e-6 * peak(e_v),
        "E_u {} against E_v {}",
        peak(e_u),
        peak(e_v)
    );
    let middle = e_v[(nu / 2) * nv + nv / 2].abs();
    assert!(middle > 0.95 * peak(e_v), "{middle} against {}", peak(e_v));
}

#[test]
fn a_square_guide_turns_its_degenerate_pair_to_the_axes_and_tem_along_its_angle() {
    // 16 × 16 mm, 30 mm long, 10.5–12.5 GHz: TE10 and TE01 cut off at
    // 9.37 GHz, TE11 at 13.25 GHz. The TEM pick at 45° launches both.
    let mut project = guide(("16", "16", "30"), ("10.5", "12.5"));
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "in".into(),
            signal: None,
            kind: ExcitationKind::WaveguidePort {
                direction: None,
                face: Face::ZMin,
                region: None,
                modes: vec![Mode::Tem {
                    voltage: None,
                    current: None,
                    polarization: Polarization { angle: "45".into() },
                }],
                reference_impedance: None,
                reference_plane: None,
            },
        })
        .unwrap();
    eigen_port(&mut project, "out", Face::ZMax, &[1, 2]);
    s_parameters(&mut project);
    let results = port_run(&mut project, "12");
    let (frequencies, n, s) = s_matrix(&results);
    assert_eq!(n, 3);
    let (mut reflected, mut split, mut lost): (f64, f64, f64) = (0.0, 0.0, 0.0);
    for k in 0..frequencies.len() {
        let at = |i: usize, j: usize| s[(k * n + i) * n + j];
        reflected = reflected.max(at(0, 0).abs());
        let (x, y) = (at(1, 0).abs(), at(2, 0).abs());
        split = split
            .max((x - 0.5f64.sqrt()).abs())
            .max((y - 0.5f64.sqrt()).abs());
        lost = lost.max((x * x + y * y - 1.0).abs());
        // The pair out is apart: each mode crosses to itself alone.
        split = split.max(at(2, 1).abs()).max(at(1, 2).abs());
    }
    eprintln!("|S11| ≤ {reflected:.2e}, split off by {split:.2e}, power off by {lost:.2e}");
    assert!(reflected < 1e-3, "|S11| up to {reflected}");
    assert!(split < 1e-3, "the split is off by up to {split}");
    assert!(lost < 1e-3, "the power is off by up to {lost}");
}

#[test]
fn a_filled_stretch_of_guide_reflects_as_the_matched_lines_say() {
    // 20 × 10 mm, 50 mm long, filled with εr 2 from 20 to 30 mm, 9–12 GHz.
    let mut project = guide(("20", "10", "50"), ("9", "12"));
    let filling = material(&mut project, "2", "0");
    project
        .create_object(ObjectInput::new(
            "filling",
            filling,
            cuboid(("0", "0", "20"), ("20", "10", "30")),
        ))
        .unwrap();
    eigen_port(&mut project, "in", Face::ZMin, &[1]);
    eigen_port(&mut project, "out", Face::ZMax, &[1]);
    s_parameters(&mut project);
    let results = port_run(&mut project, "16");
    let (frequencies, n, s) = s_matrix(&results);
    // The grid's own TE10 in each stretch, with its cells there.
    let diagnostic = results
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.id == "mesh")
        .expect("a mesh diagnostic");
    let cell_at = |axis: &str, at: f64| {
        let centers = real(&diagnostic.arrays[&format!("cell_{axis}")].array.data);
        let sizes = real(&diagnostic.arrays[&format!("cell_size_{axis}")].array.data);
        let k = (0..centers.len())
            .min_by(|&a, &b| (centers[a] - at).abs().total_cmp(&(centers[b] - at).abs()))
            .expect("cells");
        sizes[k]
    };
    let (dx, dz) = (cell_at("x", 10e-3), cell_at("z", 25e-3));
    let dt = mesh_number(&results, "dt");
    let (mut balance, mut off): (f64, f64) = (0.0, 0.0);
    for (k, &f) in frequencies.iter().enumerate() {
        let at = |i: usize, j: usize| s[(k * n + i) * n + j];
        let (r, t) = (at(0, 0).abs(), at(1, 0).abs());
        balance = balance.max((r * r + t * t - 1.0).abs());
        // TE10's impedance is ω̃μ/κ: Γ at each face, and the stretch's
        // round trip between them.
        let omega = 2.0 / dt * (PI * f * dt).sin();
        let kc = 2.0 / dx * (PI * dx / 40e-3).sin();
        let kappa = |eps: f64| (eps * (omega / C_0).powi(2) - kc * kc).sqrt();
        let (k1, k2) = (kappa(1.0), kappa(2.0));
        let beta2 = 2.0 / dz * (k2 * dz / 2.0).asin();
        let gamma = (k1 - k2) / (k1 + k2);
        let trip = Complex::cis(-2.0 * beta2 * 10e-3);
        let one = Complex::new(1.0, 0.0);
        let expected = (Complex::new(gamma, 0.0) * (one - trip)
            / (one - Complex::new(gamma * gamma, 0.0) * trip))
            .abs();
        off = off.max((r - expected).abs());
    }
    eprintln!("power off by {balance:.2e}, |S11| off by {off:.2e}");
    assert!(balance < 1e-3, "|S11|² + |S21|² off by up to {balance}");
    // The averaged faces of the stretch shift it at first order in the
    // cell: 3 % here, 1.3 % at twice the cells.
    assert!(off < 4e-2, "|S11| off the analytic value by up to {off}");
}

/// |S11|, the power's and S21's phase's largest errors in a coaxial line:
/// an inner conductor of 3 mm and an outer of 10 mm radius, 30 mm long,
/// 2–6 GHz, where only the TEM mode propagates.
fn coaxial_line(subpixel: &str) -> (f64, f64, f64, f64) {
    filled_coaxial_line(subpixel, "1")
}

/// [`coaxial_line`] filled with a dielectric of `epsilon_r` up to its ports.
fn filled_coaxial_line(subpixel: &str, epsilon_r: &str) -> (f64, f64, f64, f64) {
    let mut project = guide(("24", "24", "30"), ("2", "6"));
    let filling = if epsilon_r == "1" {
        VACUUM
    } else {
        material(&mut project, epsilon_r, "0")
    };
    project
        .create_object(ObjectInput::new(
            "outer",
            PEC,
            cuboid(("0", "0", "0"), ("24", "24", "30")),
        ))
        .unwrap();
    let cylinder = |radius: &str| Shape::Cylinder {
        start: point("12", "12", "0"),
        end: point("12", "12", "30"),
        radius: radius.into(),
    };
    project
        .create_object(ObjectInput::new("dielectric", filling, cylinder("10")))
        .unwrap();
    project
        .create_object(ObjectInput::new("inner", PEC, cylinder("3")))
        .unwrap();
    eigen_port(&mut project, "in", Face::ZMin, &[1]);
    eigen_port(&mut project, "out", Face::ZMax, &[1]);
    s_parameters(&mut project);
    energy_balance(&mut project);
    let results = port_run_with(&mut project, "40", subpixel);
    let (frequencies, n, s) = s_matrix(&results);
    let balance = balance_of(&results);
    let residual = real(&balance.residual.data)
        .iter()
        .zip(real(&balance.incident.data))
        .map(|(residual, incident)| (residual / incident).abs())
        .fold(0.0, f64::max);
    let dz = {
        let diagnostic = results
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.id == "mesh")
            .expect("a mesh diagnostic");
        let sizes = real(&diagnostic.arrays["cell_size_z"].array.data).to_vec();
        sizes[sizes.len() / 2]
    };
    let dt = mesh_number(&results, "dt");
    let (mut reflected, mut balance, mut phase): (f64, f64, f64) = (0.0, 0.0, 0.0);
    for (k, &f) in frequencies.iter().enumerate() {
        let at = |i: usize, j: usize| s[(k * n + i) * n + j];
        let (r, t) = (at(0, 0).abs(), at(1, 0).abs());
        reflected = reflected.max(r);
        balance = balance.max((r * r + t * t - 1.0).abs());
        let omega = 2.0 / dt * (PI * f * dt).sin();
        let speed = C_0 / epsilon_r.parse::<f64>().unwrap().sqrt();
        let beta = 2.0 / dz * (omega * dz / (2.0 * speed)).asin();
        phase = phase.max((at(1, 0) * Complex::cis(beta * 30e-3)).arg().abs());
    }
    eprintln!(
        "subpixel {subpixel}: |S11| ≤ {reflected:.2e}, power off by {balance:.2e}, phase ≤ \
         {phase:.2e}, energy off by {residual:.2e}"
    );
    (reflected, balance, phase, residual)
}

/// What a copper WR-90's walls absorb of its TE10 at 10 GHz, the guide
/// cut out of a block and turned `angle` degrees about its axis.
fn turned_copper_guide(angle: &str) -> f64 {
    use crate::data::{geometry::Axis, node::NodeInput, transform::Transform};

    // The band starts above the TE10 cutoff, 6.56 GHz: what is under it
    // rings on for long and adds nothing at 10 GHz.
    let mut project = guide(("28", "28", "50"), ("8", "12.4"));
    let copper = lossy_metal(&mut project, "5.8e7");
    project
        .create_object(ObjectInput::new(
            "block",
            copper,
            cuboid(("0", "0", "0"), ("28", "28", "50")),
        ))
        .unwrap();
    project
        .create_node(
            NodeInput::object(
                "bore",
                VACUUM,
                cuboid(("2.57", "8.92", "0"), ("25.43", "19.08", "50")),
            )
            .with_transform(Transform {
                rotate: Some(angle.into()),
                axis: Some(Axis::Z),
                origin: Some(point("14", "14", "25")),
                ..Default::default()
            }),
        )
        .unwrap();
    eigen_port(&mut project, "in", Face::ZMin, &[1]);
    eigen_port(&mut project, "out", Face::ZMax, &[1]);
    energy_balance(&mut project);
    let results = port_run_with(&mut project, "30", "4");
    let balance = balance_of(&results);
    let frequencies = real(&balance.frequencies.data);
    let k = (0..frequencies.len())
        .min_by(|&a, &b| {
            (frequencies[a] - 10e9)
                .abs()
                .total_cmp(&(frequencies[b] - 10e9).abs())
        })
        .unwrap();
    row(&balance.materials, 0)[k] / real(&balance.incident.data)[k]
}

/// A lossy wall at an angle to the grid takes the loss it takes square to
/// it. Each H component once counted only the share of the wall its faces
/// cross, √(1 − n_u²) for the wall's normal n: the guide turned 30° lost
/// 9 % less.
#[test]
fn a_turned_lossy_guide_absorbs_as_the_straight_one() {
    let straight = turned_copper_guide("0");
    let turned = turned_copper_guide("30");
    eprintln!("absorbed {straight:.4e} straight, {turned:.4e} turned 30°");
    assert!(
        (turned / straight - 1.0).abs() < 0.02,
        "{turned} against {straight}"
    );
}

/// A port on `face` with eigenmode 1, its line along `direction`.
fn line_port(project: &mut Project, name: &str, face: Face, direction: Option<[f64; 3]>) {
    use crate::data::excitation::LineDirection;

    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: name.into(),
            signal: None,
            kind: ExcitationKind::WaveguidePort {
                direction: direction.map(|[x, y, z]| LineDirection {
                    x: x.to_string(),
                    y: y.to_string(),
                    z: z.to_string(),
                }),
                face,
                region: None,
                modes: vec![Mode::Eigenmode {
                    voltage: None,
                    current: None,
                    system: None,
                    number: 1,
                }],
                reference_impedance: None,
                reference_plane: None,
            },
        })
        .unwrap();
}

/// A solid of `shape` clipped to the box from the origin to `size` mm.
fn clipped(
    project: &mut Project,
    name: &str,
    material: MaterialId,
    shape: crate::data::node::NodeInput,
    size: (&str, &str, &str),
) {
    use crate::data::node::{NodeInput, Operation};

    project
        .create_node(NodeInput::boolean(
            name,
            Operation::Intersect,
            material,
            vec![
                shape,
                NodeInput::operand("domain", cuboid(("0", "0", "0"), size)),
            ],
        ))
        .unwrap();
}

/// |S11|, ||S21| − 1| and S21's phase against e^{−jβL} at worst over a
/// two-port run, for β(f) and L in m.
fn line_errors(results: &Results<Array>, beta: impl Fn(f64) -> f64, length: f64) -> [f64; 3] {
    let (frequencies, n, s) = s_matrix(results);
    assert_eq!(n, 2);
    let mut worst = [0.0f64; 3];
    for (k, &f) in frequencies.iter().enumerate() {
        let at = |i: usize, j: usize| s[(k * n + i) * n + j];
        worst[0] = worst[0].max(at(0, 0).abs());
        worst[1] = worst[1].max((at(1, 0).abs() - 1.0).abs());
        worst[2] = worst[2].max((at(1, 0) * Complex::cis(beta(f) * length)).arg().abs());
    }
    eprintln!(
        "|S11| ≤ {:.2e}, ||S21| − 1| ≤ {:.2e}, phase ≤ {:.2e}",
        worst[0], worst[1], worst[2]
    );
    worst
}

/// The coaxial line of [`coaxial_line`] leaning 30° from z towards x,
/// 30 mm deep, between ports along it or, with `straight`, normal ones.
fn tilted_coaxial_line(straight: bool) -> Result<Results<Array>, JobError> {
    // The line drifts along x as it goes on into the PML: it takes room.
    let size = ("72", "24", "30");
    let mut project = guide(size, ("2", "6"));
    project
        .create_object(ObjectInput::new(
            "outer",
            PEC,
            cuboid(("0", "0", "0"), size),
        ))
        .unwrap();
    let t = 30f64.to_radians().tan();
    let cylinder = |radius: &str| {
        crate::data::node::NodeInput::operand(
            "line",
            Shape::Cylinder {
                start: point(&(27.0 - 10.0 * t).to_string(), "12", "-10"),
                end: point(&(27.0 + 40.0 * t).to_string(), "12", "40"),
                radius: radius.into(),
            },
        )
    };
    clipped(&mut project, "dielectric", VACUUM, cylinder("10"), size);
    clipped(&mut project, "inner", PEC, cylinder("3"), size);
    let direction = (!straight).then(|| [30f64.to_radians().sin(), 0.0, 30f64.to_radians().cos()]);
    line_port(&mut project, "in", Face::ZMin, direction);
    line_port(&mut project, "out", Face::ZMax, direction);
    s_parameters(&mut project);
    run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "40")
            .with("pml_cells", "24")
            .with("subpixel", "4")
            .with("min_cell_size", "0.01")
            .with("frequency_points", "31")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-50"),
    )
}

#[test]
fn a_coaxial_line_at_30_degrees_passes_between_ports_along_it() {
    // The TEM mode's β is ω/c; the planes across the line through the
    // faces' middles lie 30 cos 30° mm apart.
    let results = tilted_coaxial_line(false).unwrap();
    let beta = |f: f64| 2.0 * PI * f / C_0;
    let [reflected, magnitude, phase] =
        line_errors(&results, beta, 30e-3 * 30f64.to_radians().cos());
    // A staircase slows the slanted line a little, more as f rises.
    assert!(reflected < 0.07, "|S11| up to {reflected}");
    assert!(magnitude < 0.05, "|S21| off by up to {magnitude}");
    assert!(phase < 0.07, "S21's phase off by up to {phase}");
    // Ports normal to the faces see the line move across their measuring
    // plane, and refuse it.
    let error = tilted_coaxial_line(true)
        .err()
        .map(|error| format!("{error:?}"));
    assert!(
        error
            .as_deref()
            .is_some_and(|error| error.contains("structure changes")),
        "{error:?}"
    );
}

#[test]
fn a_rectangular_guide_at_30_degrees_passes_te10_between_ports_along_it() {
    // 20 × 10 mm at 9–12 GHz, as the straight guide, leaning 30° from z
    // towards x, 40 mm deep.
    use crate::data::{geometry::Axis, transform::Transform};

    let angle = 30f64;
    let size = ("78", "10", "40");
    let mut project = guide(size, ("9", "12"));
    project
        .create_object(ObjectInput::new(
            "outer",
            PEC,
            cuboid(("0", "0", "0"), size),
        ))
        .unwrap();
    let center = 27.0 + 20.0 * angle.to_radians().tan();
    let x = |offset: f64| (center + offset).to_string();
    let guide = crate::data::node::NodeInput::operand(
        "line",
        cuboid((&x(-10.0), "0", "-20"), (&x(10.0), "10", "60")),
    )
    .with_transform(Transform {
        rotate: Some((-angle).to_string()),
        axis: Some(Axis::Y),
        origin: Some(point(&x(0.0), "5", "20")),
        ..Default::default()
    });
    clipped(&mut project, "guide", VACUUM, guide, size);
    let direction = [angle.to_radians().sin(), 0.0, angle.to_radians().cos()];
    line_port(&mut project, "in", Face::ZMin, Some(direction));
    line_port(&mut project, "out", Face::ZMax, Some(direction));
    s_parameters(&mut project);
    let results = port_run_with(&mut project, "40", "1");
    let beta = |f: f64| {
        let k = 2.0 * PI * f / C_0;
        (k * k - (PI / 20e-3).powi(2)).sqrt()
    };
    let [reflected, magnitude, phase] =
        line_errors(&results, beta, 40e-3 * angle.to_radians().cos());
    // The staircased walls set the guide's width to a fraction of a cell,
    // which tells most near cutoff: the phase there moves between 0.13
    // and 0.18 with the count of cells across the guide (17 or 16–18).
    assert!(reflected < 0.12, "|S11| up to {reflected}");
    assert!(magnitude < 0.05, "|S21| off by up to {magnitude}");
    assert!(phase < 0.19, "S21's phase off by up to {phase}");
}

#[test]
fn a_port_along_its_normal_is_a_straight_port() {
    let run = |direction: Option<[f64; 3]>| {
        let mut project = guide(("20", "10", "40"), ("9", "12"));
        line_port(&mut project, "in", Face::ZMin, direction);
        line_port(&mut project, "out", Face::ZMax, direction);
        s_parameters(&mut project);
        port_run(&mut project, "12")
    };
    let (straight, along) = (run(None), run(Some([0.0, 0.0, -2.0])));
    assert_eq!(s_matrix(&straight).2, s_matrix(&along).2);
}

#[test]
fn a_port_leaning_past_60_degrees_is_refused() {
    let mut project = guide(("20", "10", "40"), ("9", "12"));
    line_port(&mut project, "in", Face::ZMin, Some([1.0, 0.0, 0.5]));
    line_port(&mut project, "out", Face::ZMax, None);
    s_parameters(&mut project);
    let setup = project
        .create_setup(SetupInput {
            name: "td".into(),
            setup: full_mesh("fdtd_3d"),
        })
        .unwrap();
    let error = JobSpec::new(&project, setup, None)
        .map(|_| ())
        .err()
        .map(|error| format!("{error:?}"))
        .unwrap_or_default();
    assert!(
        error.contains("60°") || error.contains("direction"),
        "{error}"
    );
}

#[test]
fn a_coaxial_line_meshes_with_cut_cells_against_its_outer_walls() {
    // The default mesh puts cells the dielectric cuts beside the metal
    // walls at x and y's high ends, where an edge has faces on one side
    // only.
    let mut project = guide(("24", "24", "30"), ("2", "6"));
    project
        .create_object(ObjectInput::new(
            "outer",
            PEC,
            cuboid(("0", "0", "0"), ("24", "24", "30")),
        ))
        .unwrap();
    let cylinder = |radius: &str| Shape::Cylinder {
        start: point("12", "12", "0"),
        end: point("12", "12", "30"),
        radius: radius.into(),
    };
    project
        .create_object(ObjectInput::new("dielectric", VACUUM, cylinder("10")))
        .unwrap();
    project
        .create_object(ObjectInput::new("inner", PEC, cylinder("3")))
        .unwrap();
    eigen_port(&mut project, "in", Face::ZMin, &[1]);
    eigen_port(&mut project, "out", Face::ZMax, &[1]);
    let setup = project
        .create_setup(SetupInput {
            name: "td".into(),
            setup: full_mesh("fdtd_3d"),
        })
        .unwrap();
    let spec = JobSpec::new(&project, setup, None).unwrap();
    let mesh = crate::jobs::solver::mesh_job(&spec, &Fdtd3d.info(), &super::Rectilinear3d).unwrap();
    assert!(mesh.arrays.contains_key("x"));
}

#[test]
fn a_staircased_coaxial_line_carries_its_tem_mode_unchanged() {
    // Every held edge joins nodes in a conductor: without that the inner
    // conductor's surface nodes held no charge, and the line no TEM mode.
    let (reflected, balance, phase, _) = coaxial_line("1");
    assert!(reflected < 1e-4, "|S11| up to {reflected}");
    assert!(balance < 1e-4, "|S11|² + |S21|² off by up to {balance}");
    assert!(phase < 1e-4, "S21's phase off by up to {phase}");
}

#[test]
fn a_coaxial_line_carries_its_tem_mode_past_conformal_walls() {
    // The ports' modes see the walls' media, and the strips along the line
    // keep their areas, so the conformal line's TEM mode is as exact as the
    // staircase's, and the walls keep the energy.
    let (reflected, balance, phase, residual) = coaxial_line("4");
    assert!(reflected < 1e-4, "|S11| up to {reflected}");
    assert!(balance < 1e-4, "|S11|² + |S21|² off by up to {balance}");
    assert!(phase < 1e-4, "S21's phase off by up to {phase}");
    assert!(residual < 1e-4, "the energy off by up to {residual}");
}

#[test]
fn a_filled_coaxial_line_crosses_its_ports() {
    // A dielectric up to the faces left the held edges inside the conductors
    // with another medium on the face than inside, which the ports' check
    // took for a changing structure.
    let (reflected, balance, phase, residual) = filled_coaxial_line("4", "2.1");
    assert!(reflected < 1e-4, "|S11| up to {reflected}");
    assert!(balance < 1e-4, "|S11|² + |S21|² off by up to {balance}");
    assert!(phase < 1e-4, "S21's phase off by up to {phase}");
    assert!(residual < 1e-4, "the energy off by up to {residual}");
}

#[test]
fn ports_run_on_the_gpu_as_on_the_cpu() {
    if let Err(why) = super::gpu::probe() {
        eprintln!("skipped: {why}");
        return;
    }
    // A lossy filled stretch of guide, driven from both ends.
    let mut project = guide(("20", "10", "50"), ("9", "12"));
    let filling = material(&mut project, "2", "0.05");
    project
        .create_object(ObjectInput::new(
            "filling",
            filling,
            cuboid(("0", "0", "20"), ("20", "10", "30")),
        ))
        .unwrap();
    eigen_port(&mut project, "in", Face::ZMin, &[1]);
    eigen_port(&mut project, "out", Face::ZMax, &[1]);
    s_parameters(&mut project);
    energy_balance(&mut project);
    let setup = |id: &str| {
        full_mesh(id)
            .with("cells_per_wavelength", "16")
            .with("pml_cells", "24")
            .with("min_cell_size", "0.01")
            .with("frequency_points", "31")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-50")
    };
    let cpu = run_on(&mut project, setup("fdtd_3d"), &Fdtd3d).unwrap();
    let gpu = run_on(&mut project, setup("fdtd_3d_gpu"), &Fdtd3dGpu).unwrap();
    let ((_, n, a), (_, _, b)) = (s_matrix(&cpu), s_matrix(&gpu));
    assert_eq!(n, 2);
    let worst = a
        .iter()
        .zip(&b)
        .map(|(a, b)| (*a - *b).abs())
        .fold(0.0, f64::max);
    eprintln!("S off by up to {worst:.2e}");
    assert!(worst < 1e-3, "S on the GPU is off by up to {worst}");
    let (a, b) = (balance_of(&cpu), balance_of(&gpu));
    let incident = real(&a.incident.data);
    let peak = incident.iter().fold(0.0f64, |m, &x| m.max(x));
    let mut worst: f64 = 0.0;
    for (table_a, table_b) in [(&a.ports, &b.ports), (&a.materials, &b.materials)] {
        for (x, y) in real(&table_a.data).iter().zip(real(&table_b.data)) {
            worst = worst.max((x - y).abs() / peak);
        }
    }
    eprintln!("the balance off by up to {worst:.2e}");
    assert!(
        worst < 1e-3,
        "the balance on the GPU is off by up to {worst}"
    );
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

/// The first energy balance of a run's results.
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
    let sqrt = |z: Complex| Complex::cis(z.arg() / 2.0) * z.abs().sqrt();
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
    for psi in ["0", "90"] {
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
        energy_balance(&mut project);
        let results = run(&mut project, "60");
        let balance = balance_of(&results);
        let frequencies = real(&balance.frequencies.data);
        let incident = real(&balance.incident.data);
        let faces = &balance.face_names;
        let face = |face: Face| {
            row(
                &balance.faces,
                faces.iter().position(|f| *f == face).unwrap(),
            )
        };
        let (reflected, transmitted) = (face(Face::ZMin), face(Face::ZMax));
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
        eprintln!("ψ {psi}: the balance is off by up to {worst:.2e}");
        assert!(worst < 0.01, "ψ {psi}: the balance is off by {worst}");
        let totals = balance.totals.as_ref().unwrap();
        assert!(
            totals.residual.abs() < 0.01 * totals.injected,
            "ψ {psi}: totals {totals:?}"
        );
    }
}

#[test]
fn a_plane_wave_through_an_empty_open_box_leaves_as_it_came() {
    let mut project = project(("30", "30", "30"), Boundary::Open, Boundary::Open);
    plane_wave(&mut project, "40", "30", "60");
    energy_balance(&mut project);
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "12")
            .with("min_cell_size", "0.01")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-50"),
    )
    .unwrap();
    let balance = balance_of(&results);
    let incident = real(&balance.incident.data);
    let residual = real(&balance.residual.data);
    let scattered = real(&balance.scattered.as_ref().unwrap().data);
    let frequencies = real(&balance.frequencies.data);
    let (mut left, mut spread): (f64, f64) = (0.0, 0.0);
    for k in 0..incident.len() {
        if !(2e9..=9e9).contains(&frequencies[k]) {
            continue;
        }
        left = left.max((residual[k] / incident[k]).abs());
        spread = spread.max((scattered[k] / incident[k]).abs());
    }
    eprintln!("residual ≤ {left:.2e}, scattered ≤ {spread:.2e} of the incident");
    assert!(left < 1e-3, "the residual is up to {left} of the incident");
    assert!(
        spread < 1e-3,
        "the scattered power is up to {spread} of the incident"
    );
}

#[test]
fn a_conformal_sphere_scatters_what_it_meets_and_keeps_the_energy() {
    // A perfect sphere, cut conformally across every axis: the walls'
    // shares and areas hold the update's energy, so all that leaves is
    // what came in.
    let mut project = project(("30", "30", "30"), Boundary::Open, Boundary::Open);
    project
        .create_object(ObjectInput::new(
            "sphere",
            PEC,
            Shape::Sphere {
                center: point("15", "15", "15"),
                radius: "6.3".into(),
            },
        ))
        .unwrap();
    plane_wave(&mut project, "40", "30", "60");
    energy_balance(&mut project);
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "12")
            .with("min_cell_size", "0.01")
            .with("subpixel", "4")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-50"),
    )
    .unwrap();
    let balance = balance_of(&results);
    let incident = real(&balance.incident.data);
    let residual = real(&balance.residual.data);
    let scattered = real(&balance.scattered.as_ref().unwrap().data);
    let frequencies = real(&balance.frequencies.data);
    let (mut left, mut least): (f64, f64) = (0.0, f64::INFINITY);
    for k in 0..incident.len() {
        if !(2e9..=9e9).contains(&frequencies[k]) {
            continue;
        }
        left = left.max((residual[k] / incident[k]).abs());
        least = least.min((scattered[k] / incident[k]).abs());
    }
    eprintln!("residual ≤ {left:.2e}, scattered ≥ {least:.2e} of the incident");
    assert!(left < 1e-3, "the residual is up to {left} of the incident");
    assert!(
        least > 1e-3,
        "the sphere scatters only {least} of the incident"
    );
}

#[test]
fn a_lossy_stretch_of_guide_takes_what_the_ports_miss() {
    // The filled stretch of guide, lossy: what neither port takes back,
    // the filling absorbs.
    let mut project = guide(("20", "10", "50"), ("9", "12"));
    let filling = material(&mut project, "2", "0.05");
    project
        .create_object(ObjectInput::new(
            "filling",
            filling,
            cuboid(("0", "0", "20"), ("20", "10", "30")),
        ))
        .unwrap();
    eigen_port(&mut project, "in", Face::ZMin, &[1]);
    eigen_port(&mut project, "out", Face::ZMax, &[1]);
    s_parameters(&mut project);
    energy_balance(&mut project);
    let results = port_run(&mut project, "12");
    let (frequencies, n, s) = s_matrix(&results);
    let balance = balance_of(&results);
    let at_balance = real(&balance.frequencies.data);
    let incident = real(&balance.incident.data);
    let absorbed = row(&balance.materials, 0);
    let residual = real(&balance.residual.data);
    let (mut left, mut off): (f64, f64) = (0.0, 0.0);
    for (k, &f) in at_balance.iter().enumerate() {
        let j = frequencies
            .iter()
            .position(|&g| (g - f).abs() < 1.0)
            .expect("a balance frequency among the S-parameters'");
        let at = |i: usize, m: usize| s[(j * n + i) * n + m];
        let missed = 1.0 - at(0, 0).abs().powi(2) - at(1, 0).abs().powi(2);
        // The launch's flux is ½|a|² and what it leaks back out of its
        // face away from the mode frequency; ½|a|² is |b₂|²/2 over |S21|².
        let half_a2 = row(&balance.ports, 1)[k] / at(1, 0).abs().powi(2);
        left = left.max((residual[k] / incident[k]).abs());
        off = off.max((absorbed[k] / half_a2 - missed).abs());
    }
    eprintln!("residual ≤ {left:.2e}, absorbed off by {off:.2e}");
    assert!(left < 2e-3, "the residual is up to {left} of the incident");
    assert!(off < 2e-3, "the absorbed power is off by up to {off}");
}

#[test]
fn port_signals_follow_the_mode_through_a_straight_guide() {
    // TE10 passes the guide unchanged: what leaves the far port is what
    // came in, a group delay later.
    let mut project = guide(("20", "10", "40"), ("9", "12"));
    eigen_port(&mut project, "in", Face::ZMin, &[1]);
    eigen_port(&mut project, "out", Face::ZMax, &[1]);
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "12")
            .with("pml_cells", "24")
            .with("min_cell_size", "0.01")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-50")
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
    let incident = array("incident");
    let peak = |values: &[f64]| values.iter().fold(0.0f64, |m, x| m.max(x.abs()));
    let through = arrays
        .keys()
        .filter(|key| key.starts_with("outgoing."))
        .map(|key| peak(&array(key)))
        .fold(0.0f64, f64::max);
    // A modulated pulse's envelope keeps its peak through a dispersive
    // guide to within its spread.
    let ratio = through / peak(&incident);
    eprintln!("the outgoing peak is {ratio:.4} of the incident");
    assert!((ratio - 1.0).abs() < 0.05, "the peak's ratio is {ratio}");
}

const ETA_0: f64 = 376.730_313_412;

/// A parallel-plate line one 1 mm cell wide and one high: plates at x = 0
/// and 1 mm, periodic across y, along z over 60 mm with open ends, at
/// 1–3 GHz. Its fields are uniform across, so its characteristic impedance
/// is η₀ Δx/Δy = η₀.
fn strip_line() -> Project {
    let mut project = Project::new(
        "strip".into(),
        Dimension::Three,
        Units::default(),
        Interval::new("1".into(), "3".into()),
    )
    .unwrap();
    // Tests set the padding they rely on.
    project
        .update_domain(crate::data::domain::DomainPatch {
            padding: Some(crate::data::domain::Faces::all(
                crate::data::domain::Dimension::Three,
                "0".to_owned(),
            )),
            ..Default::default()
        })
        .unwrap();
    project
        .update_domain(DomainPatch {
            boundaries: Some(Faces {
                x_min: Some(Boundary::Electric),
                x_max: Some(Boundary::Electric),
                y_min: Some(Boundary::Periodic),
                y_max: Some(Boundary::Periodic),
                z_min: Boundary::Open,
                z_max: Boundary::Open,
            }),
            padding: Some(Faces::all(Dimension::Three, "0".to_owned())),
            ..Default::default()
        })
        .unwrap();
    project
        .create_object(ObjectInput::new(
            "space",
            VACUUM,
            cuboid(("0", "0", "0"), ("1", "1", "60")),
        ))
        .unwrap();
    project
}

/// An element across the strip line's gap at z = 30 mm, on the near face
/// of its periodic y.
fn across(project: &mut Project, name: &str, circuit: crate::data::element::Circuit<String>) {
    project
        .create_element(crate::data::element::ElementInput {
            state: None,
            ports: Vec::new(),
            model: None,
            placing: Default::default(),
            name: name.into(),
            position: point("0", "0", "30"),
            end: Some(point("1", "0", "30")),
            circuit,
        })
        .unwrap();
}

/// A strip-line run at 30 cells per wavelength with a 24-cell PML, to
/// −80 dB or 200 ns: a line that carries DC keeps a slow tail near −60 dB,
/// which its PML barely takes, and an element's resonance with a port rings
/// into it.
fn strip_run(project: &mut Project) -> Results<Array> {
    let results = run_setup(
        project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "30")
            .with("pml_cells", "24")
            .with("frequency_points", "11")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-80")
            .with_choice("time_limit", "set")
            .with("max_time", "200"),
    )
    .unwrap();
    for warning in &results.warnings {
        eprintln!("warning: {warning}");
    }
    results
}

#[test]
fn a_part_from_pad_center_to_pad_center_feeds_across_the_gap() {
    // A long pad and a short one along z with a 1 mm gap: the port's
    // path from the long pad's foot to the short one's center has its
    // middle edge in the long pad, and its one free edge in the gap.
    let mut project = Project::new(
        "pads".into(),
        Dimension::Three,
        Units::default(),
        Interval::new("1".into(), "3".into()),
    )
    .unwrap();
    // Tests set the padding they rely on.
    project
        .update_domain(crate::data::domain::DomainPatch {
            padding: Some(crate::data::domain::Faces::all(
                crate::data::domain::Dimension::Three,
                "0".to_owned(),
            )),
            ..Default::default()
        })
        .unwrap();
    project
        .create_object(ObjectInput::new(
            "space",
            VACUUM,
            cuboid(("0", "0", "0"), ("4", "4", "24")),
        ))
        .unwrap();
    for (name, from, to) in [("long", "4", "14"), ("short", "15", "17")] {
        project
            .create_object(ObjectInput::new(
                name,
                PEC,
                cuboid(("1", "1", from), ("3", "3", to)),
            ))
            .unwrap();
    }
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "feed".into(),
            signal: None,
            kind: ExcitationKind::DiscretePort {
                position: point("2", "2", "4"),
                end: Some(point("2", "2", "16")),
                modes: vec![Mode::Tem {
                    voltage: None,
                    current: None,
                    polarization: Polarization { angle: "0".into() },
                }],
                impedance: Some("50".into()),
                load: None,
            },
        })
        .unwrap();
    run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "30")
            .with_choice("time_limit", "set")
            .with("max_time", "0.1"),
    )
    .expect("the device takes the edge across the gap");
}

#[test]
fn a_discrete_port_across_a_strip_line_sees_both_halves() {
    for resistance in [50.0, 300.0] {
        let mut project = strip_line();
        project
            .create_excitation(ExcitationInput {
                placing: Default::default(),
                name: "feed".into(),
                signal: None,
                kind: ExcitationKind::DiscretePort {
                    position: point("0", "0", "30"),
                    end: Some(point("1", "0", "30")),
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
        let results = strip_run(&mut project);
        let (frequencies, n, s) = s_matrix(&results);
        assert_eq!(n, 1);
        let expected = (ETA_0 / 2.0 - resistance) / (ETA_0 / 2.0 + resistance);
        let worst = s
            .iter()
            .map(|s| (*s - Complex::new(expected, 0.0)).abs())
            .fold(0.0, f64::max);
        eprintln!("{resistance} Ω: S11 off by up to {worst:.2e} over {frequencies:?}");
        assert!(worst < 5e-3, "{resistance} Ω: S11 off by up to {worst}");
    }
}

#[test]
fn a_resistor_and_a_capacitor_on_a_strip_line_load_its_port_as_the_line_model_says() {
    use crate::data::element::{Circuit, Topology};
    // A 50 Ω port at z = 20 mm sees the matched left half in parallel with
    // 20 mm of line to the load at 30 mm, which the matched right half
    // shunts.
    // Each load and its admittance at a frequency.
    type Load = (Circuit<String>, fn(f64) -> Complex);
    let cases: [Load; 2] = [
        (Circuit::resistor("200"), |_| Complex::new(1.0 / 200.0, 0.0)),
        (
            Circuit::Rlc {
                topology: Topology::Parallel,
                resistance: None,
                inductance: None,
                capacitance: Some("0.5".into()),
            },
            |f| Complex::new(0.0, 2.0 * PI * f * 0.5e-12),
        ),
    ];
    let one = Complex::new(1.0, 0.0);
    let z0 = Complex::new(ETA_0, 0.0);
    for (circuit, admittance) in cases {
        let mut project = strip_line();
        project
            .create_excitation(ExcitationInput {
                placing: Default::default(),
                name: "feed".into(),
                signal: None,
                kind: ExcitationKind::DiscretePort {
                    position: point("0", "0", "20"),
                    end: Some(point("1", "0", "20")),
                    modes: vec![Mode::Tem {
                        voltage: None,
                        current: None,
                        polarization: Polarization { angle: "0".into() },
                    }],
                    impedance: Some("50".into()),
                    load: None,
                },
            })
            .unwrap();
        s_parameters(&mut project);
        energy_balance(&mut project);
        across(&mut project, "load", circuit);
        let results = strip_run(&mut project);
        let (frequencies, n, s) = s_matrix(&results);
        assert_eq!(n, 1);
        let mut worst: f64 = 0.0;
        for (k, &f) in frequencies.iter().enumerate() {
            let load = one / (admittance(f) + one / z0);
            let t = Complex::new(0.0, (2.0 * PI * f / C_0 * 0.01).tan());
            let right = z0 * (load + z0 * t) / (z0 + load * t);
            let seen = one / (one / z0 + one / right);
            let fifty = Complex::new(50.0, 0.0);
            let expected = (seen - fifty) / (seen + fifty);
            worst = worst.max((s[k] - expected).abs());
        }
        let balance = balance_of(&results);
        let incident = real(&balance.incident.data);
        let residual = real(&balance.residual.data);
        let leftover = residual
            .iter()
            .zip(incident)
            .map(|(residual, incident)| (residual / incident).abs())
            .fold(0.0, f64::max);
        eprintln!("S11 off by up to {worst:.2e}, the balance's residual up to {leftover:.2e}");
        assert!(worst < 5e-3, "S11 off by up to {worst}");
        assert!(leftover < 5e-3, "the balance's residual up to {leftover}");
    }
}

/// Y of the two-port block the strip-line tests use: 200 Ω and 0.5 pF across
/// each port, and 10 nH from port 1 to port 2, S.
fn bridged_pair(frequency: f64) -> [Complex; 4] {
    let s = Complex::new(0.0, 2.0 * PI * frequency);
    let one = Complex::new(1.0, 0.0);
    let series = one / (s * 10e-9);
    let shunt = one * (1.0 / 200.0) + s * 0.5e-12 + series;
    [shunt, Complex::ZERO - series, Complex::ZERO - series, shunt]
}

/// The strip line with 50 Ω discrete ports across it at z = 20 and 40 mm
/// and the bridged pair, given as Y, across it at 25 and 35 mm.
fn strip_with_block() -> Project {
    use crate::data::{
        element::{Circuit, ElementInput, ElementPort},
        touchstone_block::{BlockParameter, TouchstoneBlock},
    };
    let mut project = strip_line();
    for (name, z) in [("feed1", "20"), ("feed2", "40")] {
        project
            .create_excitation(ExcitationInput {
                placing: Default::default(),
                name: name.into(),
                signal: None,
                kind: ExcitationKind::DiscretePort {
                    position: point("0", "0", z),
                    end: Some(point("1", "0", z)),
                    modes: vec![Mode::Tem {
                        voltage: None,
                        current: None,
                        polarization: Polarization { angle: "0".into() },
                    }],
                    impedance: Some("50".into()),
                    load: None,
                },
            })
            .unwrap();
    }
    let frequencies: Vec<f64> = (0..61).map(|k| 0.5e9 + k as f64 * 0.05e9).collect();
    project
        .create_element(ElementInput {
            state: None,
            name: "pair".into(),
            position: point("0", "0", "25"),
            end: Some(point("1", "0", "25")),
            ports: vec![ElementPort {
                position: point("0", "0", "35"),
                end: point("1", "0", "35"),
            }],
            circuit: Circuit::Touchstone(Box::new(TouchstoneBlock {
                parameter: BlockParameter::Y,
                reference_impedance: 50.0,
                ports: 2,
                values: frequencies.iter().flat_map(|&f| bridged_pair(f)).collect(),
                frequencies,
                max_order: 10,
                error_limit: 1e-4,
                source: None,
                port_names: Vec::new(),
            })),
            model: None,
            placing: Default::default(),
        })
        .unwrap();
    project
}

#[test]
fn a_two_port_block_on_a_strip_line_gives_the_line_models_s_matrix() {
    let mut project = strip_with_block();
    s_parameters(&mut project);
    energy_balance(&mut project);
    let fit = project.update_model().elements[0]
        .block_fit
        .clone()
        .unwrap();
    eprintln!(
        "the block's fit: order {}, error {:.1e}",
        fit.order, fit.error
    );
    let results = strip_run(&mut project);
    let (frequencies, n, s) = s_matrix(&results);
    assert_eq!(n, 2);
    let one = Complex::new(1.0, 0.0);
    let zero = Complex::ZERO;
    let mut worst: f64 = 0.0;
    for (k, &f) in frequencies.iter().enumerate() {
        // Nodes at 20, 25, 35 and 40 mm: line sections between them, the
        // matched halves past the ends, and the block across 25 and 35.
        let mut y = [[zero; 4]; 4];
        let beta = 2.0 * PI * f / C_0;
        for (a, b, length) in [(0, 1, 0.005), (1, 2, 0.01), (2, 3, 0.005)] {
            let theta = beta * length;
            let own = Complex::new(0.0, -1.0 / (theta.tan() * ETA_0));
            let mutual = Complex::new(0.0, 1.0 / (theta.sin() * ETA_0));
            y[a][a] += own;
            y[b][b] += own;
            y[a][b] += mutual;
            y[b][a] += mutual;
        }
        y[0][0] += one * (1.0 / ETA_0);
        y[3][3] += one * (1.0 / ETA_0);
        let block = bridged_pair(f);
        y[1][1] += block[0];
        y[1][2] += block[1];
        y[2][1] += block[2];
        y[2][2] += block[3];
        // Seen from the ports: Yₚ = Y_pp − Y_pi Y_ii⁻¹ Y_ip.
        let det = y[1][1] * y[2][2] - y[1][2] * y[2][1];
        let inner = [
            [y[2][2] / det, zero - y[1][2] / det],
            [zero - y[2][1] / det, y[1][1] / det],
        ];
        let ports = [0, 3];
        let mut seen = [[zero; 2]; 2];
        for (i, &p) in ports.iter().enumerate() {
            for (j, &q) in ports.iter().enumerate() {
                let mut v = y[p][q];
                for a in 0..2 {
                    for b in 0..2 {
                        v = v - y[p][a + 1] * inner[a][b] * y[b + 1][q];
                    }
                }
                seen[i][j] = v;
            }
        }
        // S = (I − 50 Yₚ)(I + 50 Yₚ)⁻¹.
        let m = |i: usize, j: usize, sign: f64| {
            Complex::new(if i == j { 1.0 } else { 0.0 }, 0.0) + seen[i][j] * (50.0 * sign)
        };
        let det = m(0, 0, 1.0) * m(1, 1, 1.0) - m(0, 1, 1.0) * m(1, 0, 1.0);
        let inverse = [
            [m(1, 1, 1.0) / det, zero - m(0, 1, 1.0) / det],
            [zero - m(1, 0, 1.0) / det, m(0, 0, 1.0) / det],
        ];
        for i in 0..2 {
            for j in 0..2 {
                let expected = m(i, 0, -1.0) * inverse[0][j] + m(i, 1, -1.0) * inverse[1][j];
                let got = s[(k * n + i) * n + j];
                worst = worst.max((got - expected).abs());
            }
        }
    }
    let balance = balance_of(&results);
    let incident = real(&balance.incident.data);
    let residual = real(&balance.residual.data);
    let leftover = residual
        .iter()
        .zip(incident)
        .map(|(residual, incident)| (residual / incident).abs())
        .fold(0.0, f64::max);
    eprintln!("S off by up to {worst:.2e}, the balance's residual up to {leftover:.2e}");
    assert!(worst < 5e-3, "S off by up to {worst}");
    assert!(leftover < 5e-3, "the balance's residual up to {leftover}");
}

#[test]
fn a_two_port_block_runs_on_the_gpu_as_on_the_cpu() {
    if let Err(why) = super::gpu::probe() {
        eprintln!("skipped: {why}");
        return;
    }
    let mut project = strip_with_block();
    probe(&mut project, Component::X, ("0.5", "0", "10"));
    probe(&mut project, Component::X, ("0.5", "0", "50"));
    energy_balance(&mut project);
    let (cpu, gpu) = strip_both_until(&mut project, "20");
    for index in 0..2 {
        let (_, _, a) = signal(&cpu, index);
        let (_, _, b) = signal(&gpu, index);
        let peak = a.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
        let worst = a
            .iter()
            .zip(&b)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max);
        eprintln!("probe {index}: off by {:.2e} of {peak:.3e}", worst / peak);
        assert!(
            worst < 1e-4 * peak,
            "probe {index}: off by {}",
            worst / peak
        );
    }
    let balance = balances_differ(&cpu, &gpu);
    eprintln!("the balance off by {balance:.2e}");
    assert!(
        balance < 1e-3,
        "the balance on the GPU is off by up to {balance}"
    );
}

/// A discrete port at the middle of a path along z, from `z0` to `z1` mm at
/// (x, y): a center-fed dipole whose arms are the path's wire edges.
fn dipole(project: &mut Project, name: &str, (x, y): (&str, &str), (z0, z1): (&str, &str)) {
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: name.into(),
            signal: None,
            kind: ExcitationKind::DiscretePort {
                position: point(x, y, z0),
                end: Some(point(x, y, z1)),
                modes: vec![Mode::Tem {
                    voltage: None,
                    current: None,
                    polarization: Polarization { angle: "0".into() },
                }],
                impedance: Some("50".into()),
                load: None,
            },
        })
        .unwrap();
}

/// The first frequency (Hz) where the port's reactance turns from
/// negative to positive: a dipole's first resonance.
fn first_resonance(results: &Results<Array>) -> f64 {
    let (frequencies, n, s) = s_matrix(results);
    assert_eq!(n, 1);
    let reactance = |k: usize| {
        let one = Complex::new(1.0, 0.0);
        ((one + s[k]) / (one - s[k]) * Complex::new(50.0, 0.0)).im
    };
    (1..frequencies.len())
        .find(|&k| reactance(k - 1) < 0.0 && reactance(k) >= 0.0)
        .map(|k| {
            let (x0, x1) = (reactance(k - 1), reactance(k));
            frequencies[k - 1] + (frequencies[k] - frequencies[k - 1]) * x0 / (x0 - x1)
        })
        .expect("a resonance")
}

/// The first resonance of a 150 mm wire dipole of `radius` mm, fed at its
/// middle, at `cells` per wavelength.
fn wire_dipole(radius: &str, cells: &str) -> f64 {
    use odezva_core::data::node::{NodeInput, NodeKind};
    let mut project = project_in(
        ("200", "200", "300"),
        Boundary::Open,
        Boundary::Open,
        ("0.6", "1.4"),
    );
    project
        .create_node(NodeInput::new(
            "dipole",
            NodeKind::Wire {
                material: PEC,
                path: vec![
                    point("100", "100", "75").into(),
                    point("100", "100", "225").into(),
                ],
                radius: radius.into(),
                straight: false,
            },
        ))
        .unwrap();
    dipole(&mut project, "feed", ("100", "100"), ("149", "151"));
    s_parameters(&mut project);
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", cells)
            .with("frequency_points", "401")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-50"),
    )
    .unwrap();
    first_resonance(&results) / (C_0 / 0.3)
}

#[test]
fn a_thin_wire_dipole_resonates_by_its_length_and_radius() {
    // The 150 mm dipole's first resonance against a moment method's
    // (Pocklington, exact kernel, delta gap): 0.9604, 0.9448 and 0.9415 of
    // c/2L at radii 0.1, 0.5 and 1.5 mm. A free end's dual cell once held
    // charge half a cell past it, so the wire rang as though half a cell
    // longer at each end: 3 to 4 % low, and rising as the cells shrank.
    let (thin, medium, thick) = (
        wire_dipole("0.1", "40"),
        wire_dipole("0.5", "40"),
        wire_dipole("1.5", "40"),
    );
    let finer = wire_dipole("0.5", "60");
    eprintln!("of c/2L: {thin:.4}, {medium:.4}, {thick:.4}; finer {finer:.4}");
    for (f, reference) in [
        (thin, 0.9604),
        (medium, 0.9448),
        (thick, 0.9415),
        (finer, 0.9448),
    ] {
        assert!(
            (f / reference - 1.0).abs() < 0.02,
            "{f} of c/2L against {reference}"
        );
    }
    assert!(thin > medium && medium > thick, "{thin} {medium} {thick}");
    assert!(
        (finer / medium - 1.0).abs() < 0.005,
        "{finer} against {medium}"
    );
}

/// The backscattering resonance (Hz) of the wires `paths` (mm) of radius
/// 0.5 mm, in an open box 200 × 200 × 300 mm (× 150 with an electric
/// z_min), under a plane wave along y with E at `tilt`° from z towards x:
/// the peak of the backscatter over 0.85 to 1.05 GHz, a parabola through
/// its three highest points.
fn backscatter_resonance(paths: &[Vec<[f64; 3]>], straight: bool, tilt: f64, ground: bool) -> f64 {
    use odezva_core::data::node::{NodeInput, NodeKind};
    let height = if ground { "150" } else { "300" };
    let mut project = project_in(
        ("200", "200", height),
        Boundary::Open,
        Boundary::Open,
        ("0.6", "1.4"),
    );
    if ground {
        project
            .update_domain(DomainPatch {
                boundaries: Some(Faces {
                    x_min: Some(Boundary::Open),
                    x_max: Some(Boundary::Open),
                    y_min: Some(Boundary::Open),
                    y_max: Some(Boundary::Open),
                    z_min: Boundary::Electric,
                    z_max: Boundary::Open,
                }),
                ..Default::default()
            })
            .unwrap();
    }
    for (k, path) in paths.iter().enumerate() {
        let path = path
            .iter()
            .map(|p| point(&p[0].to_string(), &p[1].to_string(), &p[2].to_string()).into())
            .collect();
        project
            .create_node(NodeInput::new(
                format!("wire {k}"),
                NodeKind::Wire {
                    material: PEC,
                    path,
                    radius: "0.5".into(),
                    straight,
                },
            ))
            .unwrap();
    }
    plane_wave(&mut project, "90", "90", &format!("{tilt}"));
    let frequencies: Vec<f64> = (0..9).map(|k| 0.85 + 0.025 * k as f64).collect();
    for f in &frequencies {
        far_field(&mut project, &format!("{f}"), "10");
    }
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "40")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-60"),
    )
    .unwrap();
    let backscatter: Vec<f64> = results
        .outputs
        .iter()
        .filter_map(|result| match &result.data {
            OutputData::FarField(far) => {
                let rcs = real(&far.rcs.as_ref().expect("an RCS").data);
                let columns = far.phi.shape[0];
                Some(rcs[9 * columns + 27])
            }
            _ => None,
        })
        .collect();
    let k = (1..backscatter.len() - 1)
        .max_by(|&a, &b| backscatter[a].total_cmp(&backscatter[b]))
        .expect("a peak");
    let (y0, y1, y2) = (backscatter[k - 1], backscatter[k], backscatter[k + 1]);
    let shift = 0.5 * (y0 - y2) / (y0 - 2.0 * y1 + y2);
    (frequencies[k] + 0.025 * shift) * 1e9
}

/// A straight 150 mm wire, its middle at (100 + `offset`, 100, 150) mm,
/// tilted by `tilt`° from z towards x: its two ends.
fn tilted(tilt: f64, offset: f64) -> Vec<[f64; 3]> {
    let (sin, cos) = tilt.to_radians().sin_cos();
    [-1.0, 1.0]
        .map(|sign| {
            [
                100.0 + offset + sign * 75.0 * sin,
                100.0,
                150.0 + sign * 75.0 * cos,
            ]
        })
        .to_vec()
}

#[test]
fn straight_wires_scatter_as_a_moment_method_says_at_any_angle() {
    // The free 150 mm wire of radius 0.5 mm, broadside: its backscatter
    // peaks at 0.930 GHz by a moment method (mixed potentials, triangle
    // basis, reduced kernel; 0.9305 and 0.9291 GHz with 150 and 300
    // segments, and its fed dipole resonates at 0.944 GHz, as the thin
    // wire test's reference). Tilted, off the mesh lines, drawn as two
    // wires that join, or as a monopole on an electric face, it is the
    // same wire. With a current spread over the edges as the wire runs
    // (not charge-conserving), the grid held spurious charge along a
    // slanted wire, which rang 0.9 % high at 30° and 1.2 % low at 45°.
    let reference = 0.930e9;
    let found: Vec<(&str, f64)> = vec![
        (
            "along z",
            backscatter_resonance(&[tilted(0.0, 0.0)], true, 0.0, false),
        ),
        (
            "off the lines",
            backscatter_resonance(&[tilted(0.0, 2.7)], true, 0.0, false),
        ),
        (
            "at 30°",
            backscatter_resonance(&[tilted(30.0, 0.0)], true, 30.0, false),
        ),
        (
            "at 45°",
            backscatter_resonance(&[tilted(45.0, 1.3)], true, 45.0, false),
        ),
        (
            "in two",
            backscatter_resonance(
                &[
                    vec![[100.0, 100.0, 75.0], [100.0, 100.0, 150.0]],
                    vec![[100.0, 100.0, 150.0], [100.0, 100.0, 225.0]],
                ],
                true,
                0.0,
                false,
            ),
        ),
        (
            "monopole",
            backscatter_resonance(
                &[vec![[100.0, 100.0, 0.0], [100.0, 100.0, 75.0]]],
                true,
                0.0,
                true,
            ),
        ),
    ];
    eprintln!("backscatter resonances {found:?} Hz against {reference}");
    let along = found[0].1;
    for &(what, f) in &found {
        assert!(
            (f / reference - 1.0).abs() < 0.01,
            "{what}: {f} Hz against {reference}"
        );
        assert!(
            (f / along - 1.0).abs() < 0.004,
            "{what}: {f} Hz against {along} along z"
        );
    }
}

/// The first resonance, of c/2L for L = 150 mm, of a dipole of straight
/// wires `paths` (mm) of radius 0.5 mm fed by a port from (100, 100, 149)
/// to (100, 100, 151), at `cells` per wavelength.
fn straight_dipole(paths: &[Vec<[f64; 3]>], cells: &str) -> f64 {
    use odezva_core::data::node::{NodeInput, NodeKind};
    let mut project = project_in(
        ("200", "200", "300"),
        Boundary::Open,
        Boundary::Open,
        ("0.6", "1.4"),
    );
    for (k, path) in paths.iter().enumerate() {
        let path = path
            .iter()
            .map(|p| point(&p[0].to_string(), &p[1].to_string(), &p[2].to_string()).into())
            .collect();
        project
            .create_node(NodeInput::new(
                format!("arm {k}"),
                NodeKind::Wire {
                    material: PEC,
                    path,
                    radius: "0.5".into(),
                    straight: true,
                },
            ))
            .unwrap();
    }
    dipole(&mut project, "feed", ("100", "100"), ("149", "151"));
    s_parameters(&mut project);
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", cells)
            .with("frequency_points", "401")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-50"),
    )
    .unwrap();
    first_resonance(&results) / (C_0 / 0.3)
}

#[test]
fn a_port_feeds_a_dipole_of_straight_wires_at_any_angle() {
    // The moment method's 0.9448 of c/2L (as for the wire along the
    // axes): with its arms ending on the port's ends, drawn as one wire
    // the port takes its middle from, and with its arms tilted by 30°.
    // The arms converge on it from above, about at second order: 0.9751,
    // 0.9549, 0.9490, 0.9465 at 20, 40, 60, 80 cells per wavelength.
    let (sin, cos) = 30f64.to_radians().sin_cos();
    let tilted = |from: [f64; 3], sign: f64| {
        let to = [
            from[0] + sign * 74.0 * sin,
            from[1],
            from[2] + sign * 74.0 * cos,
        ];
        if sign < 0.0 {
            vec![to, from]
        } else {
            vec![from, to]
        }
    };
    let found = [
        (
            "arms",
            straight_dipole(
                &[
                    vec![[100.0, 100.0, 75.0], [100.0, 100.0, 149.0]],
                    vec![[100.0, 100.0, 151.0], [100.0, 100.0, 225.0]],
                ],
                "40",
            ),
        ),
        (
            "one wire",
            straight_dipole(&[vec![[100.0, 100.0, 75.0], [100.0, 100.0, 225.0]]], "40"),
        ),
        (
            "at 30°",
            straight_dipole(
                &[
                    tilted([100.0, 100.0, 149.0], -1.0),
                    tilted([100.0, 100.0, 151.0], 1.0),
                ],
                "40",
            ),
        ),
    ];
    let finer = straight_dipole(
        &[
            vec![[100.0, 100.0, 75.0], [100.0, 100.0, 149.0]],
            vec![[100.0, 100.0, 151.0], [100.0, 100.0, 225.0]],
        ],
        "80",
    );
    eprintln!("of c/2L: {found:?}; finer {finer}");
    assert!(
        (finer / 0.9448 - 1.0).abs() < 0.004,
        "{finer} of c/2L at 80 cells"
    );
    for (what, f) in found {
        assert!((f / 0.9448 - 1.0).abs() < 0.015, "{what}: {f} of c/2L");
        assert!(
            (f / found[0].1 - 1.0).abs() < 0.005,
            "{what}: {f} against {}",
            found[0].1
        );
    }
}

#[test]
fn straight_wires_step_on_the_gpu_as_on_the_cpu() {
    // A dipole of arms tilted by 30°, ending on a port's ends, beside a
    // wire along z broken by a 100 Ω resistor: its segments' taps across
    // the staggered lattices, its joints to the port and to the element,
    // and its energy in the balance.
    use crate::data::element::{Circuit, ElementInput, Topology};
    use odezva_core::data::node::{NodeInput, NodeKind};
    if let Err(why) = super::gpu::probe() {
        eprintln!("skipped: {why}");
        return;
    }
    let mut project = project_in(
        ("200", "200", "300"),
        Boundary::Open,
        Boundary::Open,
        ("0.6", "1.4"),
    );
    let (sin, cos) = 30f64.to_radians().sin_cos();
    let arm = |from: [f64; 3], sign: f64| {
        let to = [
            from[0] + sign * 74.0 * sin,
            from[1],
            from[2] + sign * 74.0 * cos,
        ];
        if sign < 0.0 { [to, from] } else { [from, to] }
    };
    let wires = [
        arm([100.0, 100.0, 149.0], -1.0),
        arm([100.0, 100.0, 151.0], 1.0),
        [[130.0, 100.0, 90.0], [130.0, 100.0, 210.0]],
    ];
    for (k, path) in wires.iter().enumerate() {
        let path = path
            .iter()
            .map(|p| point(&p[0].to_string(), &p[1].to_string(), &p[2].to_string()).into())
            .collect();
        project
            .create_node(NodeInput::new(
                format!("wire {k}"),
                NodeKind::Wire {
                    material: PEC,
                    path,
                    radius: "0.5".into(),
                    straight: true,
                },
            ))
            .unwrap();
    }
    dipole(&mut project, "feed", ("100", "100"), ("149", "151"));
    project
        .create_element(ElementInput {
            state: None,
            ports: Vec::new(),
            model: None,
            placing: Default::default(),
            name: "load".into(),
            position: point("130", "100", "149"),
            end: Some(point("130", "100", "151")),
            circuit: Circuit::Rlc {
                topology: Topology::Series,
                resistance: Some("100".into()),
                inductance: None,
                capacitance: None,
            },
        })
        .unwrap();
    s_parameters(&mut project);
    energy_balance(&mut project);
    let setup = |solver: &str| {
        full_mesh(solver)
            .with("cells_per_wavelength", "20")
            .with("frequency_points", "41")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-50")
    };
    let cpu = run_on(&mut project, setup("fdtd_3d"), &Fdtd3d).unwrap();
    let gpu = run_on(&mut project, setup("fdtd_3d_gpu"), &Fdtd3dGpu).unwrap();
    let ((_, n, a), (_, _, b)) = (s_matrix(&cpu), s_matrix(&gpu));
    assert_eq!(n, 1);
    let worst = a
        .iter()
        .zip(&b)
        .map(|(a, b)| (*a - *b).abs())
        .fold(0.0, f64::max);
    let balance = balances_differ(&cpu, &gpu);
    let resonances = (first_resonance(&cpu), first_resonance(&gpu));
    eprintln!("S11 off by up to {worst:.2e}, the balance by {balance:.2e}; {resonances:?}");
    assert!(worst < 1e-3, "S11 on the GPU is off by up to {worst}");
    assert!(
        balance < 1e-3,
        "the balance on the GPU is off by up to {balance}"
    );
}

/// The first resonance (of c/2L, L = 150 mm) of a dipole of wires
/// `pieces` (straight or along the axes, each its points in mm) of radius
/// 0.5 mm fed by a port from (100, 100, 149) to (100, 100, 151), at 40
/// cells per wavelength.
fn joined_dipole(pieces: &[(bool, Vec<[f64; 3]>)]) -> f64 {
    use odezva_core::data::node::{NodeInput, NodeKind};
    let mut project = project_in(
        ("200", "200", "300"),
        Boundary::Open,
        Boundary::Open,
        ("0.6", "1.4"),
    );
    for (k, (straight, path)) in pieces.iter().enumerate() {
        let path = path
            .iter()
            .map(|p| point(&p[0].to_string(), &p[1].to_string(), &p[2].to_string()).into())
            .collect();
        project
            .create_node(NodeInput::new(
                format!("piece {k}"),
                NodeKind::Wire {
                    material: PEC,
                    path,
                    radius: "0.5".into(),
                    straight: *straight,
                },
            ))
            .unwrap();
    }
    dipole(&mut project, "feed", ("100", "100"), ("149", "151"));
    s_parameters(&mut project);
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "40")
            .with("frequency_points", "401")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-50"),
    )
    .unwrap();
    first_resonance(&results) / (C_0 / 0.3)
}

#[test]
fn straight_wires_join_wires_along_the_axes() {
    // A dipole's upper arm half along the axes and half straight, joined
    // end to end at 190 mm. The two models differ a little per length, so
    // the arm is a stepped line and either order swings the resonance
    // its own way (±2.2 % at 40 cells per wavelength, ±1.4 % at 80); the
    // two orders' mean is the arm's, between the dipole with that arm all
    // along the axes and all straight, where a fault in the joint would
    // move both alike. Without its outer half the arm is short; a
    // straight stub off the middle of an arm along the axes lowers the
    // resonance.
    let z = |a: f64, b: f64| vec![[100.0, 100.0, a], [100.0, 100.0, b]];
    let lower = (true, z(75.0, 149.0));
    let straight = joined_dipole(&[lower.clone(), (true, z(151.0, 225.0))]);
    let upper_along = joined_dipole(&[lower.clone(), (false, z(151.0, 225.0))]);
    let inner_along = joined_dipole(&[
        lower.clone(),
        (false, z(151.0, 190.0)),
        (true, z(190.0, 225.0)),
    ]);
    let inner_straight = joined_dipole(&[
        lower.clone(),
        (true, z(151.0, 190.0)),
        (false, z(190.0, 225.0)),
    ]);
    let short = joined_dipole(&[lower, (false, z(151.0, 190.0))]);
    let along = joined_dipole(&[(false, z(75.0, 149.0)), (false, z(151.0, 225.0))]);
    let stub = joined_dipole(&[
        (false, z(75.0, 149.0)),
        (false, z(151.0, 225.0)),
        (true, vec![[100.0, 100.0, 190.0], [120.0, 100.0, 190.0]]),
    ]);
    let mean = (inner_along + inner_straight) / 2.0;
    eprintln!(
        "of c/2L: upper arm straight {straight:.4}, along the axes {upper_along:.4}; joined \
         {inner_along:.4} and {inner_straight:.4}, mean {mean:.4}; short {short:.4}; all \
         along the axes {along:.4}, with a stub {stub:.4}"
    );
    let (low, high) = (straight.min(upper_along), straight.max(upper_along));
    assert!(
        mean > low * 0.998 && mean < high * 1.002,
        "the joined arms' mean {mean} is not within {low}–{high}"
    );
    assert!(short > high * 1.1, "without its outer half: {short}");
    assert!(stub < along * 0.995, "with a stub: {stub} against {along}");
}

/// A line of a straight wire of radius 0.1 mm, 4 mm over an electric
/// z_min, 200 mm long, of lossy metal of conductivity `sigma` (S/m): fed
/// by a port from the ground to its start and ended in its impedance by a
/// resistor, at 1 mm cells, on `solver`. Its impedance 60 acosh(h/a), Ω.
fn lossy_wire_line(sigma: &str, solver: &str) -> (Results<Array>, f64) {
    use crate::data::element::{Circuit, ElementInput, Topology};
    use odezva_core::data::node::{NodeInput, NodeKind};
    let mut project = project_in(
        ("240", "40", "30"),
        Boundary::Open,
        Boundary::Open,
        ("0.5", "1.5"),
    );
    project
        .update_domain(DomainPatch {
            boundaries: Some(Faces {
                x_min: Some(Boundary::Open),
                x_max: Some(Boundary::Open),
                y_min: Some(Boundary::Open),
                y_max: Some(Boundary::Open),
                z_min: Boundary::Electric,
                z_max: Boundary::Open,
            }),
            ..Default::default()
        })
        .unwrap();
    let metal = lossy_metal(&mut project, sigma);
    project
        .create_node(NodeInput::new(
            "line",
            NodeKind::Wire {
                material: metal,
                path: vec![
                    point("20", "20", "4").into(),
                    point("220", "20", "4").into(),
                ],
                radius: "0.1".into(),
                straight: true,
            },
        ))
        .unwrap();
    let impedance = 60.0 * 40f64.acosh();
    dipole(&mut project, "feed", ("20", "20"), ("0", "4"));
    project
        .create_element(ElementInput {
            state: None,
            ports: Vec::new(),
            model: None,
            placing: Default::default(),
            name: "end".into(),
            position: point("220", "20", "0"),
            end: Some(point("220", "20", "4")),
            circuit: Circuit::Rlc {
                topology: Topology::Series,
                resistance: Some(impedance.to_string()),
                inductance: None,
                capacitance: None,
            },
        })
        .unwrap();
    s_parameters(&mut project);
    energy_balance(&mut project);
    let setup = full_mesh(solver)
        .with("cells_per_wavelength", "200")
        .with("frequency_points", "101")
        .with_choice("stop", "energy_decay")
        .with("level_db", "-50");
    let results = match solver {
        "fdtd_3d_gpu" => run_on(&mut project, setup, &Fdtd3dGpu),
        _ => run_on(&mut project, setup, &Fdtd3d),
    }
    .unwrap();
    (results, impedance)
}

#[test]
fn a_lossy_straight_wire_loses_what_its_surface_resistance_says() {
    // σ = 5·10⁶ S/m: the skin depth at 1 GHz is 7 µm, a fourteenth of the
    // radius, and R' = Rs/2πa about 45 Ω/m. On a line ended in its
    // impedance the current is the same all along, so the wire takes
    // R' ℓ / Z of the power the line carries in, some 3.4 %.
    let (results, impedance) = lossy_wire_line("5e6", "fdtd_3d");
    let balance = balance_of(&results);
    let own = real(&balance.frequencies.data);
    let count = own.len();
    let row = |table: &Array, r: usize, k: usize| real(&table.data)[r * count + k];
    let mut worst: f64 = 0.0;
    for k in (0..count).filter(|&k| own[k] >= 0.7e9 && own[k] <= 1.3e9) {
        let f = own[k];
        let accepted = real(&balance.incident.data)[k] - row(&balance.ports, 0, k);
        let share = row(&balance.materials, 0, k) / accepted;
        let rs = (std::f64::consts::PI * f * super::medium::MU_0 / 5e6).sqrt();
        let expected = rs / (2.0 * std::f64::consts::PI * 0.1e-3) * 0.2 / impedance;
        let residual = real(&balance.residual.data)[k] / accepted;
        eprintln!(
            "{f:.3e} Hz: the wire takes {share:.5} of the accepted, R' ℓ/Z {expected:.5}; \
             residual {residual:.1e}"
        );
        worst = worst.max((share / expected - 1.0).abs());
        assert!(
            residual.abs() < 0.01,
            "the balance is off by {residual} at {f} Hz"
        );
    }
    assert!(
        worst < 0.04,
        "the wire's loss is off R' ℓ/Z by up to {worst}"
    );
    if let Err(why) = super::gpu::probe() {
        eprintln!("skipped: {why}");
        return;
    }
    let (gpu, _) = lossy_wire_line("5e6", "fdtd_3d_gpu");
    let ((_, _, a), (_, _, b)) = (s_matrix(&results), s_matrix(&gpu));
    let off = a
        .iter()
        .zip(&b)
        .map(|(a, b)| (*a - *b).abs())
        .fold(0.0, f64::max);
    let differ = balances_differ(&results, &gpu);
    eprintln!("on the GPU S11 off by up to {off:.2e}, the balance by {differ:.2e}");
    assert!(off < 1e-3, "S11 on the GPU is off by up to {off}");
    assert!(
        differ < 1e-3,
        "the balance on the GPU is off by up to {differ}"
    );
}

#[test]
fn a_wire_monopole_on_an_electric_face_resonates_as_its_dipole() {
    // Half of the 150 mm dipole on an electric z_min with no padding, fed
    // across its lowest 1 mm: by its image it resonates as the dipole.
    // The wire's radius once reached past its foot, so the domain, and the
    // wall, began 0.5 mm below it, and the feed met the wall across a gap.
    use odezva_core::data::node::{NodeInput, NodeKind};
    let mut project = project_in(
        ("200", "200", "150"),
        Boundary::Open,
        Boundary::Open,
        ("0.6", "1.4"),
    );
    project
        .update_domain(DomainPatch {
            boundaries: Some(Faces {
                x_min: Some(Boundary::Open),
                x_max: Some(Boundary::Open),
                y_min: Some(Boundary::Open),
                y_max: Some(Boundary::Open),
                z_min: Boundary::Electric,
                z_max: Boundary::Open,
            }),
            ..Default::default()
        })
        .unwrap();
    project
        .create_node(NodeInput::new(
            "monopole",
            NodeKind::Wire {
                material: PEC,
                path: vec![
                    point("100", "100", "0").into(),
                    point("100", "100", "75").into(),
                ],
                radius: "0.5".into(),
                straight: false,
            },
        ))
        .unwrap();
    dipole(&mut project, "feed", ("100", "100"), ("0", "1"));
    s_parameters(&mut project);
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "40")
            .with("frequency_points", "401")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-50"),
    )
    .unwrap();
    let monopole = first_resonance(&results) / (C_0 / 0.3);
    let dipole = wire_dipole("0.5", "40");
    eprintln!("of c/2L: the monopole {monopole:.4}, the dipole {dipole:.4}");
    assert!(
        (monopole / dipole - 1.0).abs() < 0.01,
        "{monopole} against {dipole}"
    );
}

/// The 150 mm monopole on an electric z_min, fed across its lowest 1 mm,
/// whose wire runs through the feed or starts where the feed ends:
/// the first resonance (of c/2L) at 40 cells per wavelength.
fn fed_monopole(through: bool) -> f64 {
    use odezva_core::data::node::{NodeInput, NodeKind};
    let mut project = project_in(
        ("200", "200", "150"),
        Boundary::Open,
        Boundary::Open,
        ("0.6", "1.4"),
    );
    project
        .update_domain(DomainPatch {
            boundaries: Some(Faces {
                x_min: Some(Boundary::Open),
                x_max: Some(Boundary::Open),
                y_min: Some(Boundary::Open),
                y_max: Some(Boundary::Open),
                z_min: Boundary::Electric,
                z_max: Boundary::Open,
            }),
            ..Default::default()
        })
        .unwrap();
    let foot = if through { "0" } else { "1" };
    project
        .create_node(NodeInput::new(
            "monopole",
            NodeKind::Wire {
                material: PEC,
                path: vec![
                    point("100", "100", foot).into(),
                    point("100", "100", "75").into(),
                ],
                radius: "0.5".into(),
                straight: false,
            },
        ))
        .unwrap();
    dipole(&mut project, "feed", ("100", "100"), ("0", "1"));
    s_parameters(&mut project);
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "40")
            .with("frequency_points", "401")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-50"),
    )
    .unwrap();
    first_resonance(&results) / (C_0 / 0.3)
}

#[test]
fn a_wire_that_starts_at_its_feed_resonates_as_one_through_it() {
    // A wire's end is free, and its dual cell's half past it taken away,
    // unless something joins it there: a feed that ends on it must leave
    // its charge whole, as when the wire runs on through the feed.
    let (through, joined) = (fed_monopole(true), fed_monopole(false));
    eprintln!("of c/2L: through the feed {through:.4}, starting at it {joined:.4}");
    assert!(
        (joined / through - 1.0).abs() < 0.001,
        "{joined} against {through}"
    );
}

/// A thin wire of radius 0.01 mm staircased through uneven cells in a
/// closed PEC box, rung by a current pulse at its foot, to `max_time` ns:
/// the largest E at a probe over the run's last quarter, over that over
/// its second.
fn closed_staircase(max_time: &str) -> f64 {
    use odezva_core::data::node::{NodeInput, NodeKind};
    let mut project = project_in(
        ("16", "16", "16"),
        Boundary::Electric,
        Boundary::Electric,
        ("4", "12"),
    );
    // Uneven steps put mesh lines at uneven spacings around the wire.
    let at = |base: f64, value: f64| format!("{:.3}", base + value);
    let path = (0..=8)
        .map(|k| {
            let k = k as f64;
            point(
                &at(8.0, 0.7 * k + 0.25 * (1.7 * k).sin()),
                &at(8.0, 0.5 * k + 0.2 * (2.3 * k).cos() - 0.2),
                &at(3.0, 0.6 * k + 0.13 * k.sin()),
            )
            .into()
        })
        .collect();
    project
        .create_node(NodeInput::new(
            "wire",
            NodeKind::Wire {
                material: PEC,
                path,
                radius: "0.01".into(),
                straight: false,
            },
        ))
        .unwrap();
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "drive".into(),
            signal: None,
            kind: ExcitationKind::CurrentSource {
                position: point("8", "8", "2"),
                end: Some(point("8", "8", "3")),
                polarization: Polarization { angle: "0".into() },
                pitch: "1".into(),
                current: "0.01".into(),
            },
        })
        .unwrap();
    probe(&mut project, Component::Z, ("11", "6", "9"));
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "20")
            .with("frequency_points", "11")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-300")
            .with_choice("time_limit", "set")
            .with("max_time", max_time),
    )
    .unwrap();
    let (_, _, values) = signal(&results, 0);
    let n = values.len();
    let peak =
        |range: std::ops::Range<usize>| values[range].iter().fold(0.0_f64, |m, v| m.max(v.abs()));
    peak(3 * n / 4..n) / peak(n / 4..n / 2)
}

#[test]
fn a_staircased_wire_in_a_closed_box_keeps_its_energy() {
    // Umashankar's thin wire weighed a face's edge along the wire alone,
    // which left the update lopsided: through uneven cells and around
    // bends, where the faces' weights differ, it grew, here 10⁷ times
    // over 60 ns. Scaling ε and μ around the wire keeps the update
    // symmetric, and the box, lossless, rings on as it was.
    let growth = closed_staircase("60");
    eprintln!("growth over 60 ns: {growth:.4}");
    assert!((growth - 1.0).abs() < 0.1, "grew {growth} times");
}

#[test]
fn two_dipoles_couple_reciprocally_and_keep_the_balance() {
    let mut project = project(("40", "40", "60"), Boundary::Open, Boundary::Open);
    dipole(&mut project, "a", ("12", "20"), ("20", "40"));
    // Shorter and off the first's planes, so no symmetry makes S₂₁ = S₁₂.
    dipole(&mut project, "b", ("26", "24"), ("24", "38"));
    s_parameters(&mut project);
    energy_balance(&mut project);
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "15")
            .with("frequency_points", "10")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-60"),
    )
    .unwrap();
    for warning in &results.warnings {
        eprintln!("warning: {warning}");
    }
    let (frequencies, n, s) = s_matrix(&results);
    assert_eq!(n, 2);
    let (mut asymmetry, mut coupling): (f64, f64) = (0.0, 0.0);
    for k in 0..frequencies.len() {
        let at = |i: usize, j: usize| s[(k * n + i) * n + j];
        asymmetry = asymmetry.max((at(1, 0) - at(0, 1)).abs());
        coupling = coupling.max(at(1, 0).abs());
        // Lossless around them: neither port gets back more than it sent.
        let power = at(0, 0).abs().powi(2) + at(1, 0).abs().powi(2);
        assert!(power < 1.0 + 1e-3, "|S11|² + |S21|² = {power}");
    }
    let balance = balance_of(&results);
    let leftover = real(&balance.residual.data)
        .iter()
        .zip(real(&balance.incident.data))
        .map(|(residual, incident)| (residual / incident).abs())
        .fold(0.0, f64::max);
    eprintln!(
        "|S21| up to {coupling:.3}, |S21 − S12| up to {asymmetry:.2e}, the balance's residual \
         up to {leftover:.2e}"
    );
    assert!(coupling > 0.05, "the dipoles hardly couple: {coupling}");
    assert!(asymmetry < 1e-3, "|S21 − S12| up to {asymmetry}");
    assert!(leftover < 5e-3, "the balance's residual up to {leftover}");
}

#[test]
fn a_voltage_source_across_a_strip_line_launches_its_voltage_both_ways() {
    // 2 V across the 1 mm gap, whatever the pitch, which a 3D source
    // does not use: a wave of 2 V, 2000 V/m, each way.
    let mut project = strip_line();
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "drive".into(),
            signal: None,
            kind: ExcitationKind::VoltageSource {
                position: point("0", "0", "30"),
                end: Some(point("1", "0", "30")),
                polarization: Polarization { angle: "0".into() },
                pitch: "7".into(),
                voltage: "2".into(),
            },
        })
        .unwrap();
    probe(&mut project, Component::X, ("0.5", "0", "15"));
    probe(&mut project, Component::X, ("0.5", "0", "45"));
    let results = strip_run(&mut project);
    for index in 0..2 {
        let (_, _, values) = signal(&results, index);
        let peak = values.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
        assert!(
            (peak / 2000.0 - 1.0).abs() < 1e-2,
            "probe {index} peaks at {peak} V/m"
        );
    }
}

/// |R|² of a lossless slab of `eps` and `thickness` m at `frequency`, for
/// a wave at sin θ = `sine`, E along the slab (`te`) or in the plane of
/// incidence.
fn oblique_slab(frequency: f64, eps: f64, thickness: f64, sine: f64, te: bool) -> f64 {
    let one = Complex::new(1.0, 0.0);
    let cosine = (1.0 - sine * sine).sqrt();
    let q = (eps - sine * sine).sqrt();
    // The ratio of the slab's wave admittance along z to vacuum's.
    let ratio = Complex::new(if te { q / cosine } else { eps / q * cosine }, 0.0);
    let r12 = (one - ratio) / (one + ratio);
    let delta = 2.0 * PI * frequency / C_0 * thickness * q;
    let phase = Complex::cis(-2.0 * delta);
    (r12 * (one - phase) / (one - r12 * r12 * phase))
        .abs()
        .powi(2)
}

#[test]
fn an_oblique_slab_in_a_bloch_cell_reflects_as_fresnel_says_at_each_frequencys_angle() {
    // The wavenumber along the faces is kept at the center frequency,
    // 6.5 GHz, at 20° and φ = 30°, so that it crosses both periodic axes:
    // at f the wave crosses at sin θ = sin 20° · 6.5 GHz / f.
    for psi in ["90", "0"] {
        let mut project = project_in(
            ("10", "10", "100"),
            Boundary::Periodic,
            Boundary::Open,
            ("4", "9"),
        );
        let slab = material(&mut project, "4", "0");
        project
            .create_object(ObjectInput::new(
                "slab",
                slab,
                cuboid(("0", "0", "40"), ("10", "10", "50")),
            ))
            .unwrap();
        plane_wave(&mut project, "20", "30", psi);
        energy_balance(&mut project);
        // The mesh bounds the error: at normal incidence the slab is off as
        // much. At −50 dB it is off as at −60, in half the time.
        let results = run_setup(
            &mut project,
            full_mesh("fdtd_3d")
                .with("cells_per_wavelength", "45")
                .with("min_cell_size", "0.01")
                .with_choice("stop", "energy_decay")
                .with("level_db", "-50"),
        )
        .unwrap();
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
            let r2 = oblique_slab(frequency, 4.0, 10e-3, sine, psi == "90");
            let (r, t) = (reflected[k] / incident[k], transmitted[k] / incident[k]);
            worst = worst.max((r - r2).abs()).max((t - (1.0 - r2)).abs());
        }
        eprintln!("ψ {psi}: off by up to {worst:.2e}");
        assert!(worst < 0.015, "ψ {psi}: off by {worst}");
    }
}

#[test]
fn a_bloch_cell_split_by_band_holds_its_angle_in_each_slice() {
    // As the oblique slab above, in three slices of 4–9 GHz as a band
    // split runs them: each keeps the wavenumber of its own center, so the
    // angle spans some 7° around 20° at most, where the whole band ran
    // from 33.8° to 14.6°.
    let mut project = project_in(
        ("10", "10", "100"),
        Boundary::Periodic,
        Boundary::Open,
        ("4", "9"),
    );
    let slab = material(&mut project, "4", "0");
    project
        .create_object(ObjectInput::new(
            "slab",
            slab,
            cuboid(("0", "0", "40"), ("10", "10", "50")),
        ))
        .unwrap();
    plane_wave(&mut project, "20", "30", "90");
    energy_balance(&mut project);
    let setup = project
        .create_setup(SetupInput {
            name: "td".into(),
            setup: full_mesh("fdtd_3d")
                .with("cells_per_wavelength", "45")
                .with("min_cell_size", "0.01")
                .with_choice("stop", "energy_decay")
                .with("level_db", "-60"),
        })
        .unwrap();
    let whole = JobSpec::new(&project, setup, None).unwrap();
    let slices = [(4.0e9, 5.6e9), (5.7e9, 7.3e9), (7.4e9, 9.0e9)];
    // Side by side, as a split runs them; the grid is too small to take
    // every thread alone.
    let runs: Vec<Results<Array>> = std::thread::scope(|scope| {
        let handles: Vec<_> = slices
            .iter()
            .map(|&(start, end)| {
                let spec = whole
                    .band_part(crate::jobs::BandSlice {
                        start,
                        end,
                        points: 17,
                        mesh_frequency: 9.0e9,
                    })
                    .unwrap();
                scope.spawn(move || run_job(&spec, &Fdtd3d, &mut RunContext::detached()).unwrap())
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect()
    });
    for (&(start, end), results) in slices.iter().zip(runs) {
        let center = (start + end) / 2.0;
        let angle = |frequency: f64| {
            (20f64.to_radians().sin() * center / frequency)
                .asin()
                .to_degrees()
        };
        assert!(
            (angle(start) - angle(end)).abs() < 8.0,
            "{} to {}",
            angle(start),
            angle(end)
        );
        let balance = balance_of(&results);
        let frequencies = real(&balance.frequencies.data);
        assert_eq!(frequencies.len(), 17);
        assert!((frequencies[0] - start).abs() < 1.0 && (frequencies[16] - end).abs() < 1.0);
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
            let sine = 20f64.to_radians().sin() * center / frequency;
            let r2 = oblique_slab(frequency, 4.0, 10e-3, sine, true);
            let (r, t) = (reflected[k] / incident[k], transmitted[k] / incident[k]);
            worst = worst.max((r - r2).abs()).max((t - (1.0 - r2)).abs());
        }
        eprintln!(
            "{:.1}–{:.1} GHz, {:.1}° to {:.1}°: off by {worst:.4}",
            start / 1e9,
            end / 1e9,
            angle(start),
            angle(end)
        );
        assert!(worst < 0.015, "{start}–{end} Hz: off by {worst}");
    }
}

/// A far field at `frequency` GHz, every `step` degrees.
fn far_field(project: &mut Project, frequency: &str, step: &str) {
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: format!("far field {frequency}"),
            kind: OutputKind::FarField {
                frequency: frequency.into(),
                region: None,
                step: Some(step.into()),
            },
        })
        .unwrap();
}

fn far_of(results: &Results<Array>) -> &crate::jobs::results::FarField<Array> {
    results
        .outputs
        .iter()
        .find_map(|result| match &result.data {
            OutputData::FarField(far) => Some(far),
            _ => None,
        })
        .expect("a far field")
}

/// The Mie series' backscattering cross section of a perfectly conducting
/// sphere of radius `a` at wavenumber `k`, m².
fn mie_backscatter(k: f64, a: f64) -> f64 {
    let x = k * a;
    // Riccati–Bessel ψ_n = x j_n(x) and χ_n = −x y_n(x), upwards.
    let terms = (x + 4.0 * x.cbrt() + 4.0) as usize;
    let mut psi = vec![x.sin(), x.sin() / x - x.cos()];
    let mut chi = vec![x.cos(), x.cos() / x + x.sin()];
    for n in 1..terms {
        let f = (2 * n + 1) as f64 / x;
        psi.push(f * psi[n] - psi[n - 1]);
        chi.push(f * chi[n] - chi[n - 1]);
    }
    let xi = |n: usize| Complex::new(psi[n], -chi[n]);
    let mut sum = Complex::ZERO;
    for n in 1..terms {
        let nf = n as f64;
        let d_psi = psi[n - 1] - nf * psi[n] / x;
        let d_xi = xi(n - 1) - xi(n) * (nf / x);
        let a_n = Complex::new(d_psi, 0.0) / d_xi;
        let b_n = Complex::new(psi[n], 0.0) / xi(n);
        let sign = if n % 2 == 0 { 1.0 } else { -1.0 };
        sum += (a_n - b_n) * (sign * (2 * n + 1) as f64);
    }
    PI * a * a * sum.abs().powi(2) / (x * x)
}

#[test]
fn the_mie_series_backscatters_as_rayleigh_says_for_small_spheres() {
    let (k, a) = (1.0, 0.02);
    let expected = 9.0 * PI * a * a * (k * a).powi(4);
    assert!((mie_backscatter(k, a) / expected - 1.0).abs() < 1e-3);
}

#[test]
fn a_conducting_sphere_scatters_back_as_the_mie_series_says() {
    let mut project = project(("40", "40", "40"), Boundary::Open, Boundary::Open);
    project
        .create_object(ObjectInput::new(
            "sphere",
            PEC,
            Shape::Sphere {
                center: point("20", "20", "20"),
                radius: "7".into(),
            },
        ))
        .unwrap();
    plane_wave(&mut project, "0", "0", "0");
    far_field(&mut project, "6", "10");
    let results = run(&mut project, "25");
    for warning in &results.warnings {
        eprintln!("warning: {warning}");
    }
    let far = far_of(&results);
    let rcs = real(&far.rcs.as_ref().expect("an RCS").data);
    let columns = far.phi.shape[0];
    // Travelling along +z, it comes back at θ = 180°.
    let back = rcs[rcs.len() - columns];
    let k = 2.0 * PI * 6e9 / C_0;
    let expected = mie_backscatter(k, 7e-3);
    eprintln!("backscatter {back:.4e} m², the Mie series {expected:.4e} m²");
    assert!((back / expected - 1.0).abs() < 0.1, "{back} vs {expected}");
    assert!(far.gain.is_none() && far.realized_gain.is_none());
    if super::gpu::probe().is_ok() {
        let results = run_on(
            &mut project,
            full_mesh("fdtd_3d_gpu")
                .with("cells_per_wavelength", "25")
                .with("min_cell_size", "0.01")
                .with_choice("stop", "energy_decay")
                .with("level_db", "-60"),
            &Fdtd3dGpu,
        )
        .unwrap();
        let far = far_of(&results);
        let gpu = real(&far.rcs.as_ref().expect("an RCS").data)[rcs.len() - columns];
        eprintln!("on the GPU {gpu:.4e} m²");
        assert!((gpu / back - 1.0).abs() < 1e-3, "the GPU's {gpu} vs {back}");
    }
}

#[test]
fn a_dipole_radiates_with_its_gain_as_directivity_and_its_realized_gain_mismatched() {
    let mut project = project(("40", "40", "60"), Boundary::Open, Boundary::Open);
    dipole(&mut project, "dipole", ("20", "20"), ("20", "40"));
    s_parameters(&mut project);
    far_field(&mut project, "3", "5");
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "15")
            .with("frequency_points", "10")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-60"),
    )
    .unwrap();
    let far = far_of(&results);
    let directivity = real(&far.directivity.data);
    let gain = real(&far.gain.as_ref().expect("a gain").data);
    let realized = real(&far.realized_gain.as_ref().expect("a realized gain").data);
    let peak = directivity.iter().copied().fold(0.0, f64::max);
    let (frequencies, _, s) = s_matrix(&results);
    let at = frequencies
        .iter()
        .position(|&f| (f - 3e9).abs() < 1.0)
        .unwrap();
    let mismatch = 1.0 - s[at].abs().powi(2);
    let top = directivity.iter().position(|&value| value == peak).unwrap();
    eprintln!(
        "directivity {peak:.4}, gain {:.4}, realized {:.4}, 1 − |S11|² {mismatch:.4}",
        gain[top], realized[top]
    );
    // A dipole a fifth of a wavelength long: 1.5 when short, 1.64 at half.
    assert!((1.49..1.56).contains(&peak), "directivity {peak}");
    // Lossless, but the short dipole takes 1.5% of what reaches it at
    // 50 Ω: what it accepts is a small difference of two large powers.
    assert!((gain[top] / peak - 1.0).abs() < 0.03, "gain {}", gain[top]);
    assert!(
        (realized[top] / gain[top] - mismatch).abs() < 0.02 * mismatch,
        "realized gain {}",
        realized[top]
    );
}

#[test]
fn a_monopole_on_a_ground_plane_has_twice_the_dipoles_directivity_above_it() {
    let mut project = project(("40", "40", "30"), Boundary::Open, Boundary::Open);
    project
        .update_domain(DomainPatch {
            boundaries: Some(Faces {
                x_min: Some(Boundary::Open),
                x_max: Some(Boundary::Open),
                y_min: Some(Boundary::Open),
                y_max: Some(Boundary::Open),
                z_min: Boundary::Electric,
                z_max: Boundary::Open,
            }),
            ..Default::default()
        })
        .unwrap();
    dipole(&mut project, "monopole", ("20", "20"), ("0", "10"));
    far_field(&mut project, "3", "5");
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "15")
            .with("frequency_points", "10")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-60"),
    )
    .unwrap();
    let far = far_of(&results);
    let directivity = real(&far.directivity.data);
    let columns = far.phi.shape[0];
    let rows = far.theta.shape[0];
    let peak = directivity.iter().copied().fold(0.0, f64::max);
    let below = directivity[(rows - 2) * columns..]
        .iter()
        .copied()
        .fold(0.0, f64::max);
    eprintln!("directivity {peak:.4}");
    assert!((2.98..3.12).contains(&peak), "directivity {peak}");
    assert_eq!(below, 0.0, "a field behind the ground plane");
}

/// A rectangular guide of metal walls in an open domain, its ports over
/// the openings in its ends: a port's region inside a conductor, as a
/// horn's feed has. The guide is 20 × 10 mm inside (TE10 from 7.5 GHz).
fn walled_guide() -> Project {
    let mut project = project_in(
        ("40", "30", "60"),
        Boundary::Open,
        Boundary::Open,
        ("8.5", "12"),
    );
    project
        .create_object(ObjectInput::new(
            "walls",
            PEC,
            cuboid(("8", "8", "0"), ("32", "22", "60")),
        ))
        .unwrap();
    project
        .create_object(ObjectInput::new(
            "inside",
            VACUUM,
            cuboid(("10", "10", "0"), ("30", "20", "60")),
        ))
        .unwrap();
    let opening = |name: &str, face: Face| ExcitationInput {
        placing: Default::default(),
        name: name.into(),
        signal: None,
        kind: ExcitationKind::WaveguidePort {
            direction: None,
            face,
            region: Some(crate::data::excitation::PortRegion::Rectangle(Region {
                min: Point {
                    anchor: None,
                    x: Some("10".into()),
                    y: Some("10".into()),
                    z: None,
                },
                max: Point {
                    anchor: None,
                    x: Some("30".into()),
                    y: Some("20".into()),
                    z: None,
                },
            })),
            modes: vec![Mode::Eigenmode {
                voltage: None,
                current: None,
                system: None,
                number: 1,
            }],
            reference_impedance: None,
            reference_plane: None,
        },
    };
    project
        .create_excitation(opening("in", Face::ZMin))
        .unwrap();
    project
        .create_excitation(opening("out", Face::ZMax))
        .unwrap();
    s_parameters(&mut project);
    energy_balance(&mut project);
    project
}

#[test]
fn a_port_inside_a_metal_guide_launches_its_mode_whole() {
    for subpixel in ["4", "1"] {
        let mut project = walled_guide();
        let results = run_setup(
            &mut project,
            full_mesh("fdtd_3d")
                .with("cells_per_wavelength", "15")
                .with("subpixel", subpixel)
                .with_choice("stop", "energy_decay")
                .with("level_db", "-50"),
        )
        .unwrap_or_else(|error| panic!("subpixel {subpixel}: {error:?}"));
        let (frequencies, n, s) = s_matrix(&results);
        let balance = balance_of(&results);
        let incident = real(&balance.incident.data);
        let residual = real(&balance.residual.data);
        let (mut reflected, mut passed, mut unbalanced): (f64, f64, f64) = (0.0, 1.0, 0.0);
        for (k, _) in frequencies.iter().enumerate() {
            reflected = reflected.max(s[k * n * n].abs());
            passed = passed.min(s[k * n * n + n].abs());
        }
        for (k, value) in residual.iter().enumerate() {
            unbalanced = unbalanced.max((value / incident[k]).abs());
        }
        eprintln!(
            "subpixel {subpixel}: |S11| up to {reflected:.2e}, |S21| from {passed:.4}, \
             incident {:.4} W, residual up to {unbalanced:.2e}, warnings {:?}",
            incident[incident.len() / 2],
            results.warnings
        );
        assert!(reflected < 0.03, "subpixel {subpixel}: |S11| {reflected}");
        assert!(passed > 0.98, "subpixel {subpixel}: |S21| {passed}");
        assert!(
            unbalanced < 0.02,
            "subpixel {subpixel}: residual {unbalanced}"
        );
    }
}

/// A guide with a stretch of εr 60 between its ports: a cavity that rings
/// long after the pulse, run to −100 dB, or stopped once the extrapolated
/// spectra settle to −60 dB, with the checks' budget lifted.
fn ringing_guide_run(extrapolate: bool, solver: &str) -> Results<Array> {
    super::CHECK_SHARE.with(|share| share.set(f64::INFINITY));
    let mut project = guide(("20", "10", "50"), ("9", "12"));
    let filling = material(&mut project, "60", "0");
    project
        .create_object(ObjectInput::new(
            "filling",
            filling,
            cuboid(("0", "0", "20"), ("20", "10", "30")),
        ))
        .unwrap();
    eigen_port(&mut project, "in", Face::ZMin, &[1]);
    eigen_port(&mut project, "out", Face::ZMax, &[1]);
    probe(&mut project, Component::Y, ("10", "5", "25"));
    s_parameters(&mut project);
    let setup = full_mesh(solver)
        .with("cells_per_wavelength", "10")
        .with("min_cell_size", "0.01")
        .with("frequency_points", "31")
        .with_choice("stop", "energy_decay")
        .with("level_db", "-100");
    let setup = match extrapolate {
        true => setup
            .with_choice("extrapolate", "on")
            .with("extrapolation_db", "-60"),
        false => setup,
    };
    match solver {
        "fdtd_3d_gpu" => run_on(&mut project, setup, &Fdtd3dGpu),
        _ => run_on(&mut project, setup, &Fdtd3d),
    }
    .unwrap()
}

/// The largest difference between two runs' S-parameters.
fn s_moved(a: &Results<Array>, b: &Results<Array>) -> f64 {
    let ((_, n, expected), (_, m, found)) = (s_matrix(a), s_matrix(b));
    assert_eq!((n, m), (2, 2));
    expected
        .iter()
        .zip(&found)
        .map(|(a, b)| (*a - *b).abs())
        .fold(0.0, f64::max)
}

/// The run to −100 dB, some 32 000 steps, runs on the GPU; both solvers'
/// extrapolated runs are held to it.
#[test]
fn extrapolation_stops_a_ringing_guide_early_with_the_same_spectra() {
    if let Err(why) = super::gpu::probe() {
        eprintln!("skipped: {why}");
        return;
    }
    let full = ringing_guide_run(false, "fdtd_3d_gpu");
    let long = signal(&full, 0).2.len();
    for solver in ["fdtd_3d_gpu", "fdtd_3d"] {
        let short = ringing_guide_run(true, solver);
        // The guide mirrors, so its runs step less and say so.
        let warnings: Vec<_> = short
            .warnings
            .iter()
            .filter(|warning| {
                !warning.contains("stepped half the grid") && !warning.contains("mirror parts")
            })
            .collect();
        assert!(warnings.is_empty(), "{solver}: {warnings:?}");
        let brief = signal(&short, 0).2.len();
        let moved = s_moved(&full, &short);
        eprintln!("{solver}: stopped after {brief} of {long} samples, S moved by {moved:.2e}");
        assert!(
            brief * 2 < long,
            "{solver}: stopped after {brief} of {long} samples"
        );
        assert!(moved < 1e-3, "{solver}: the S-parameters moved by {moved}");
    }
}

/// A frequency monitor at `frequency` GHz over the box `min`–`max` mm.
fn region_monitor(
    project: &mut Project,
    frequency: &str,
    min: (&str, &str, &str),
    max: (&str, &str, &str),
) {
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: format!("E at {frequency} over {min:?}–{max:?}"),
            kind: OutputKind::FieldMonitor {
                field: MonitorField::E,
                at: Sampling::Frequency {
                    frequency: frequency.into(),
                },
                region: Some(Region {
                    min: point(min.0, min.1, min.2),
                    max: point(max.0, max.1, max.2),
                }),
                precision: Default::default(),
            },
        })
        .unwrap();
}

/// A frequency monitor's nodes: `(position, material id, [Ex, Ey, Ez])`.
fn nodes(results: &Results<Array>, index: usize) -> Vec<([f64; 3], f64, [Complex; 3])> {
    let OutputData::FieldSnapshot(snapshot) = &results.outputs[index].data else {
        panic!("field snapshot expected");
    };
    let Grid::Rectilinear {
        x: Some(x),
        y: Some(y),
        z: Some(z),
        materials: Some(materials),
    } = &snapshot.grid
    else {
        panic!("a rectilinear grid with materials expected");
    };
    let (x, y, z) = (real(&x.data), real(&y.data), real(&z.data));
    let materials = real(&materials.data);
    let values = [&snapshot.x, &snapshot.y, &snapshot.z].map(|array| complex(&array.data));
    let mut out = Vec::new();
    for (i, &px) in x.iter().enumerate() {
        for (j, &py) in y.iter().enumerate() {
            for (k, &pz) in z.iter().enumerate() {
                let at = (i * y.len() + j) * z.len() + k;
                out.push(([px, py, pz], materials[at], values.map(|v| v[at])));
            }
        }
    }
    out
}

#[test]
fn monitors_keep_the_normal_field_jump_at_a_dielectric_interface() {
    // Half the periodic cell, x < 1 mm, of εr 4; the wave along z with E
    // along x, normal to the interface, where εE (D) is continuous.
    let mut project = project(("2", "2", "100"), Boundary::Periodic, Boundary::Open);
    let dielectric = material(&mut project, "4", "0");
    project
        .create_object(ObjectInput::new(
            "half",
            dielectric,
            cuboid(("0", "0", "40"), ("1", "2", "60")),
        ))
        .unwrap();
    plane_wave(&mut project, "0", "0", "0");
    region_monitor(&mut project, "5", ("0", "1", "50"), ("2", "1", "50"));
    let results = run(&mut project, "60");
    let line = nodes(&results, 0);
    let id = dielectric.0 as f64;
    // The nodes on either side of the interface, and the one on it.
    let below = line.iter().rfind(|(at, ..)| at[0] < 1e-3 - 1e-9).unwrap();
    let above = line.iter().find(|(at, ..)| at[0] > 1e-3 + 1e-9).unwrap();
    let on = line
        .iter()
        .find(|(at, ..)| (at[0] - 1e-3).abs() < 1e-9)
        .unwrap();
    assert_eq!(below.1, id);
    assert_ne!(above.1, id);
    let ratio = above.2[0].abs() / below.2[0].abs();
    assert!((ratio - 4.0).abs() < 0.2, "Ex jumps by {ratio}");
    // The node on the interface takes its own material's side whole,
    // not an average of both.
    let side = if on.1 == id { below } else { above };
    let off = (on.2[0] - side.2[0]).abs() / side.2[0].abs();
    assert!(off < 0.02, "the interface node is {off} off its side");
}

#[test]
fn monitors_hold_no_field_in_a_perfect_conductor_and_the_surface_field_outside() {
    // A sphere small against the wavelength at 1 GHz: the static field of
    // a conducting sphere in a uniform E0 along x is 3 E0 at its poles.
    let mut project = project(("40", "40", "40"), Boundary::Open, Boundary::Open);
    project
        .create_object(ObjectInput::new(
            "sphere",
            PEC,
            Shape::Sphere {
                center: point("20", "20", "20"),
                radius: "5".into(),
            },
        ))
        .unwrap();
    plane_wave(&mut project, "0", "0", "0");
    region_monitor(&mut project, "1", ("13", "13", "13"), ("27", "27", "27"));
    let results = run(&mut project, "30");
    let all = nodes(&results, 0);
    let pec = PEC.0 as f64;
    let inside: Vec<_> = all.iter().filter(|(_, m, _)| *m == pec).collect();
    assert!(inside.len() > 100, "{} nodes in the sphere", inside.len());
    for (at, _, values) in &inside {
        assert!(
            values.iter().all(|v| v.abs() == 0.0),
            "E at {at:?}: {values:?}"
        );
    }
    for (at, material, _) in &all {
        let r =
            ((at[0] - 20e-3).powi(2) + (at[1] - 20e-3).powi(2) + (at[2] - 20e-3).powi(2)).sqrt();
        if r < 4.5e-3 {
            assert_eq!(*material, pec, "{at:?} is inside");
        }
    }
    // The poles: on the grid line nearest the x axis through the center,
    // the nodes nearest the surface, outside it.
    let nearest = |axis: usize| {
        all.iter()
            .map(|(at, ..)| at[axis])
            .min_by(|a, b| (a - 20e-3).abs().total_cmp(&(b - 20e-3).abs()))
            .unwrap()
    };
    let (y, z) = (nearest(1), nearest(2));
    let distance = |at: &[f64]| at.iter().map(|x| (x - 20e-3).powi(2)).sum::<f64>().sqrt();
    for sign in [-1.0, 1.0] {
        let (at, _, values) = all
            .iter()
            .filter(|(at, m, _)| *m != pec && at[1] == y && at[2] == z)
            .filter(|(at, ..)| sign * (at[0] - 20e-3) > 0.0)
            .filter(|(at, ..)| distance(at) > 5e-3 * (1.0 + 1e-6))
            .min_by(|a, b| (a.0[0] - 20e-3).abs().total_cmp(&(b.0[0] - 20e-3).abs()))
            .unwrap();
        // Off the surface the static field falls as E0 (1 + 2 a³ / r³). A
        // node on the surface itself, as at a pole on a line through the
        // center, averages an edge in the metal, so the node is the next
        // one out.
        let r = distance(at);
        let expected = 1.0 + 2.0 * (5e-3 / r).powi(3);
        let pole = values[0].abs();
        assert!(
            (pole - expected).abs() < 0.25,
            "Ex at the {sign} pole: {pole}, {expected} expected at {r}"
        );
    }
}

/// A surface monitor of `field` at `frequency` GHz inside `region`.
fn surface_monitor(
    project: &mut Project,
    field: MonitorField,
    frequency: &str,
    region: Option<Region<String>>,
) {
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: format!("{field:?} at {frequency}"),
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

/// A surface result's facets: (point, normal, area, material) and the
/// values, three per facet for a vector, one for a scalar.
struct SurfaceValues {
    centroids: Vec<[f64; 3]>,
    normals: Vec<[f64; 3]>,
    areas: Vec<f64>,
    materials: Vec<f64>,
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
        normals,
        areas,
        materials,
        ..
    } = grid
    else {
        panic!("a surface grid expected");
    };
    let vertices = real(&vertices.data);
    let centroids = vertices
        .chunks(9)
        .map(|v| std::array::from_fn(|i| (v[i] + v[3 + i] + v[6 + i]) / 3.0))
        .collect();
    SurfaceValues {
        centroids,
        normals: real(&normals.data)
            .chunks(3)
            .map(|n| [n[0], n[1], n[2]])
            .collect(),
        areas: real(&areas.data).to_vec(),
        materials: real(&materials.data).to_vec(),
        values,
    }
}

/// A plate (thick, or a tenth of a cell) across a periodic cell under a
/// normal plane wave: J_s = 2 n × H_inc on its lit face, none behind.
fn plate_current(thickness: &str) {
    let mut project = project(("2", "2", "100"), Boundary::Periodic, Boundary::Open);
    if thickness == "0" {
        use odezva_core::data::{
            geometry::Axis,
            node::{NodeInput, NodeKind},
        };
        project
            .create_node(NodeInput::new(
                "plate",
                NodeKind::Sheet {
                    axis: Axis::Z,
                    at: "50".into(),
                    material: Some(PEC),
                    profile: Shape::Box {
                        min: Point::new(Some("0".into()), Some("0".into()), None),
                        max: Point::new(Some("2".into()), Some("2".into()), None),
                        bevels: Vec::new(),
                    },
                    thickness: None,
                },
            ))
            .unwrap();
    } else {
        let top = format!("{}", 50.0 + thickness.parse::<f64>().unwrap());
        project
            .create_object(ObjectInput::new(
                "plate",
                PEC,
                cuboid(("0", "0", "50"), ("2", "2", &top)),
            ))
            .unwrap();
    }
    plane_wave(&mut project, "0", "0", "0");
    surface_monitor(&mut project, MonitorField::SurfaceCurrent, "5", None);
    let results = run(&mut project, "60");
    let surface = surface_of(&results, 0);
    let k = 2.0 * PI * 5e9 / C_0;
    let eta = 376.730_313_412;
    let lit = Complex::cis(-k * 50e-3) * (2.0 / eta);
    let (mut lit_area, mut dark_area) = (0.0, 0.0);
    let mut worst: f64 = 0.0;
    for (i, normal) in surface.normals.iter().enumerate() {
        let j = [0, 1, 2].map(|c| surface.values[c][i]);
        let area = surface.areas[i];
        assert!(
            normal[2].abs() > 1.0 - 1e-9,
            "a side face at {:?}",
            surface.centroids[i]
        );
        if normal[2] < 0.0 {
            lit_area += area;
            worst = worst.max((j[0] - lit).abs() / lit.abs());
            worst = worst.max((j[1].abs() + j[2].abs()) / lit.abs());
        } else {
            dark_area += area;
            let dark = j.iter().map(|v| v.abs()).fold(0.0, f64::max);
            assert!(dark < 0.01 * lit.abs(), "{dark} behind the plate");
        }
    }
    assert!((lit_area - 4e-6).abs() < 1e-12, "lit area {lit_area}");
    assert!((dark_area - 4e-6).abs() < 1e-12, "dark area {dark_area}");
    eprintln!("plate {thickness} mm: J_s off by {worst:.2e}");
    assert!(worst < 0.02, "J_s off by {worst}");
}

#[test]
fn a_conducting_plate_carries_twice_the_incident_current_on_its_lit_face() {
    plate_current("10");
}

#[test]
fn a_thin_sheet_keeps_both_faces() {
    plate_current("0.1");
}

#[test]
fn a_sheet_of_no_thickness_carries_its_current_on_both_faces() {
    plate_current("0");
}

/// A coaxial line at 4 GHz, matched at both ends: per length, the inner
/// conductor's current and charge from J_s and ρ_s over a stretch of it,
/// and the outer's; I = c Q′ for a TEM wave, and the outer carries the
/// opposite. Returns (I inner, I outer, c Q′ inner, c Q′ outer).
fn coax_surface(solver: &dyn crate::jobs::solver::Solver, id: &str) -> [Complex; 4] {
    let mut project = guide(("24", "24", "30"), ("2", "6"));
    project
        .create_object(ObjectInput::new(
            "outer",
            PEC,
            cuboid(("0", "0", "0"), ("24", "24", "30")),
        ))
        .unwrap();
    let cylinder = |radius: &str| Shape::Cylinder {
        start: point("12", "12", "0"),
        end: point("12", "12", "30"),
        radius: radius.into(),
    };
    project
        .create_object(ObjectInput::new("dielectric", VACUUM, cylinder("10")))
        .unwrap();
    project
        .create_object(ObjectInput::new("inner", PEC, cylinder("3")))
        .unwrap();
    eigen_port(&mut project, "in", Face::ZMin, &[1]);
    eigen_port(&mut project, "out", Face::ZMax, &[1]);
    let stretch = Region {
        min: point("0", "0", "10"),
        max: point("24", "24", "20"),
    };
    surface_monitor(
        &mut project,
        MonitorField::SurfaceCurrent,
        "4",
        Some(stretch.clone()),
    );
    surface_monitor(
        &mut project,
        MonitorField::SurfaceCharge,
        "4",
        Some(stretch),
    );
    let results = run_on(
        &mut project,
        full_mesh(id)
            .with("cells_per_wavelength", "40")
            .with("pml_cells", "24")
            .with("subpixel", "4")
            .with("min_cell_size", "0.01")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-50"),
        solver,
    )
    .unwrap();
    let current = surface_of(&results, 0);
    let charge = surface_of(&results, 1);
    // Per length: the area-weighted mean times the circumference, as the
    // region keeps whole triangles past its ends.
    let radius = |at: &[f64; 3]| (at[0] - 12e-3).hypot(at[1] - 12e-3);
    let mut sums = [Complex::ZERO; 4];
    let mut areas = [0.0; 4];
    for (i, at) in current.centroids.iter().enumerate() {
        let outer = usize::from(radius(at) > 6e-3);
        assert!(current.normals[i][2].abs() < 1e-9, "a cap at {at:?}");
        sums[outer] += current.values[2][i] * current.areas[i];
        areas[outer] += current.areas[i];
    }
    for (i, at) in charge.centroids.iter().enumerate() {
        let outer = usize::from(radius(at) > 6e-3);
        sums[2 + outer] += charge.values[0][i] * (charge.areas[i] * C_0);
        areas[2 + outer] += charge.areas[i];
    }
    for k in 0..4 {
        let circumference = 2.0 * PI * if k % 2 == 0 { 3e-3 } else { 10e-3 };
        sums[k] = sums[k] * (circumference / areas[k]);
    }
    // Every facet lies on the inner conductor or the bore: its corners'
    // centroid within a chord's depth of the radius.
    for at in &current.centroids {
        let r = radius(at);
        assert!(
            (r - 3e-3).abs() < 0.03 * 3e-3 || (r - 10e-3).abs() < 0.03 * 10e-3,
            "a facet at r = {r}"
        );
    }
    eprintln!(
        "coax: I {:.4e} / {:.4e}, c Q′ {:.4e} / {:.4e}",
        sums[0].abs(),
        sums[1].abs(),
        sums[2].abs(),
        sums[3].abs()
    );
    sums
}

#[test]
fn a_coaxial_lines_surface_current_and_charge_agree_and_balance() {
    // The inner conductor, 2.4 cells in radius, carries 3 % less than the
    // outer at 40 cells per wavelength, 1.5 % at 80: the mesh's error,
    // first order. I = c Q′ holds within 0.1 % at both.
    let [inner, outer, q_inner, q_outer] = coax_surface(&super::Fdtd3d, "fdtd_3d");
    let scale = inner.abs();
    assert!(scale > 0.0);
    let off = |a: Complex, b: Complex| (a - b).abs() / scale;
    let (outer, q_outer) = (outer * -1.0, q_outer * -1.0);
    assert!(
        off(inner, outer) < 0.04,
        "outer current off by {}",
        off(inner, outer)
    );
    assert!(
        off(inner, q_inner) < 0.002,
        "I against c Q′ off by {}",
        off(inner, q_inner)
    );
    assert!(
        off(q_inner, q_outer) < 0.04,
        "outer charge off by {}",
        off(q_inner, q_outer)
    );
}

#[test]
fn surfaces_record_on_the_gpu_as_on_the_cpu() {
    if let Err(why) = super::gpu::probe() {
        eprintln!("skipped: {why}");
        return;
    }
    let cpu = coax_surface(&super::Fdtd3d, "fdtd_3d");
    let gpu = coax_surface(&Fdtd3dGpu, "fdtd_3d_gpu");
    for (a, b) in cpu.iter().zip(&gpu) {
        let off = (*a - *b).abs() / cpu[0].abs();
        assert!(off < 1e-3, "GPU off by {off}");
    }
}

#[test]
fn each_conductor_surface_is_taken_once() {
    // A metal block with a vacuum box inside it, and a dielectric box on
    // the block's top: the cavity's six walls, the block's faces in the
    // grid but under the dielectric, and the dielectric's face where it
    // overhangs nothing.
    let mut project = project(("40", "40", "40"), Boundary::Open, Boundary::Open);
    project
        .create_object(ObjectInput::new(
            "block",
            PEC,
            cuboid(("10", "10", "10"), ("30", "30", "30")),
        ))
        .unwrap();
    project
        .create_object(ObjectInput::new(
            "cavity",
            VACUUM,
            cuboid(("15", "15", "15"), ("25", "25", "25")),
        ))
        .unwrap();
    let glass = material(&mut project, "4", "0");
    project
        .create_object(ObjectInput::new(
            "glass",
            glass,
            cuboid(("10", "10", "30"), ("30", "30", "35")),
        ))
        .unwrap();
    plane_wave(&mut project, "0", "0", "0");
    surface_monitor(&mut project, MonitorField::SurfaceCurrent, "5", None);
    let results = run(&mut project, "20");
    let surface = surface_of(&results, 0);
    let total: f64 = surface.areas.iter().sum();
    // The block's outside, 6 faces of 20 × 20 mm, and the cavity's, 6 of
    // 10 × 10; the glass on top neither adds nor takes any.
    let expected = 6.0 * 400e-6 + 6.0 * 100e-6;
    assert!(
        (total - expected).abs() < 1e-9,
        "area {total} of {expected}"
    );
    assert!(surface.materials.iter().all(|&m| m == PEC.0 as f64));
    // Normals out of the metal: into the cavity there, out of the block
    // elsewhere.
    for (at, n) in surface.centroids.iter().zip(&surface.normals) {
        let from_center: f64 = (0..3).map(|i| (at[i] - 20e-3) * n[i]).sum();
        let in_cavity = (0..3).all(|i| (at[i] - 20e-3).abs() <= 5e-3 + 1e-9);
        assert_eq!(from_center < 0.0, in_cavity, "normal {n:?} at {at:?}");
    }
}

#[test]
fn a_lossy_plates_surface_current_takes_what_the_balance_says() {
    // The power the surface impedance takes from J_s, Re(Z_s) |J_s|² / 2
    // over the face, against the metal's share in the energy balance.
    let eta = (super::medium::MU_0 / super::medium::EPS_0).sqrt();
    let mut project = project(("2", "2", "60"), Boundary::Periodic, Boundary::Open);
    let metal = lossy_metal(&mut project, "100");
    project
        .create_object(ObjectInput::new(
            "plate",
            metal,
            cuboid(("0", "0", "40"), ("2", "2", "50")),
        ))
        .unwrap();
    plane_wave(&mut project, "0", "0", "0");
    surface_monitor(&mut project, MonitorField::SurfaceCurrent, "5", None);
    energy_balance(&mut project);
    let results = run(&mut project, "60");
    let surface = surface_of(&results, 0);
    let z = crate::data::material::lossy_metal::surface_impedance(100.0, 1.0, 5e9);
    let taken: f64 = (0..surface.areas.len())
        .map(|i| {
            let j2: f64 = (0..3).map(|c| surface.values[c][i].abs().powi(2)).sum();
            z.re * j2 / 2.0 * surface.areas[i]
        })
        .sum();
    let incident = 4e-6 / (2.0 * eta);
    let balance = balance_of(&results);
    let frequencies = real(&balance.frequencies.data);
    let share: Vec<f64> = row(&balance.materials, 0)
        .iter()
        .zip(real(&balance.incident.data))
        .map(|(absorbed, incident)| absorbed / incident)
        .collect();
    let k = frequencies.partition_point(|&f| f < 5e9);
    let t = (5e9 - frequencies[k - 1]) / (frequencies[k] - frequencies[k - 1]);
    let expected = share[k - 1] + t * (share[k] - share[k - 1]);
    let off = (taken / incident - expected).abs() / expected;
    eprintln!(
        "lossy plate: {:.4} of {:.4}, off by {off:.2e}",
        taken / incident,
        expected
    );
    assert!(off < 0.02, "the surface's loss off by {off}");
}

/// A coaxial line, 3 mm inside 10 mm, matched at both ends: the voltage
/// from the inner conductor to the outer along x, and the current around
/// the inner, as spectra between 2 and 6 GHz, with their frequencies.
fn coax_voltage_current(solver: &dyn Solver, id: &str) -> (Vec<f64>, [Vec<Complex>; 2]) {
    let mut project = guide(("24", "24", "30"), ("2", "6"));
    project
        .create_object(ObjectInput::new(
            "outer",
            PEC,
            cuboid(("0", "0", "0"), ("24", "24", "30")),
        ))
        .unwrap();
    let cylinder = |radius: &str| Shape::Cylinder {
        start: point("12", "12", "0"),
        end: point("12", "12", "30"),
        radius: radius.into(),
    };
    project
        .create_object(ObjectInput::new("dielectric", VACUUM, cylinder("10")))
        .unwrap();
    project
        .create_object(ObjectInput::new("inner", PEC, cylinder("3")))
        .unwrap();
    eigen_port(&mut project, "in", Face::ZMin, &[1]);
    eigen_port(&mut project, "out", Face::ZMax, &[1]);
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: "V".into(),
            kind: OutputKind::Voltage {
                position: point("15", "12", "15"),
                end: point("22", "12", "15"),
                band: None,
                conversion: None,
            },
        })
        .unwrap();
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: "I".into(),
            kind: OutputKind::Current {
                region: Region {
                    min: point("7", "7", "15"),
                    max: point("17", "17", "15"),
                },
                band: None,
                conversion: None,
            },
        })
        .unwrap();
    let results = run_on(
        &mut project,
        full_mesh(id)
            .with("cells_per_wavelength", "40")
            .with("pml_cells", "24")
            .with("subpixel", "4")
            .with("min_cell_size", "0.01")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-50"),
        solver,
    )
    .unwrap();
    let spectrum = |index: usize| {
        let OutputData::TimeSignal(signal) = &results.outputs[index].data else {
            panic!("time signal expected");
        };
        signal.spectrum.clone().expect("a spectrum")
    };
    let frequencies = spectrum(0)
        .frequencies
        .data
        .real_values()
        .expect("real frequencies")
        .to_vec();
    let values = [0, 1].map(|index| {
        spectrum(index)
            .values
            .data
            .complex_values()
            .expect("complex values")
            .to_vec()
    });
    (frequencies, values)
}

#[test]
fn a_coaxial_lines_voltage_over_its_current_is_its_impedance() {
    // |V / I| is Z₀ within 0.25 %. The loop lies on cell centers, half a
    // cell along z past the path's node, so the current lags by the time
    // the wave takes there: a phase linear in frequency, 1.9 ps.
    let (frequencies, [voltage, current]) = coax_voltage_current(&Fdtd3d, "fdtd_3d");
    let z0 = 60.0 * (10.0f64 / 3.0).ln();
    let (mut size, mut delays) = (0.0f64, Vec::new());
    for ((v, i), f) in voltage.iter().zip(&current).zip(&frequencies) {
        let z = *v / *i;
        size = size.max((z.abs() - z0).abs() / z0);
        delays.push(-z.im.atan2(z.re) / (2.0 * PI * f));
    }
    let (low, high) = delays
        .iter()
        .fold((f64::INFINITY, 0.0f64), |(l, h), d| (l.min(*d), h.max(*d)));
    eprintln!(
        "|V / I| off Z₀ = {z0:.2} Ω by {size:.2e}; the current lags {:.3} to {:.3} ps",
        low * 1e12,
        high * 1e12
    );
    assert!(size < 0.01, "|V / I| off Z₀ by {size}");
    assert!(
        high - low < 0.02 * high,
        "the lag varies: {low} to {high} s"
    );
    // Within the 1.2 mm cells along z.
    assert!(
        low > 0.0 && high * C_0 < 1.2e-3,
        "the current lags {high} s"
    );
}

#[test]
fn voltages_and_currents_record_on_the_gpu_as_on_the_cpu() {
    if let Err(why) = super::gpu::probe() {
        eprintln!("skipped: {why}");
        return;
    }
    let (_, cpu) = coax_voltage_current(&Fdtd3d, "fdtd_3d");
    let (_, gpu) = coax_voltage_current(&Fdtd3dGpu, "fdtd_3d_gpu");
    for (a, b) in cpu.iter().zip(&gpu) {
        let scale = a.iter().fold(0.0f64, |m, v| m.max(v.abs()));
        let off = a
            .iter()
            .zip(b)
            .map(|(x, y)| (*x - *y).abs())
            .fold(0.0, f64::max)
            / scale;
        assert!(off < 1e-3, "GPU off by {off}");
    }
}

/// A coaxial line, 3 mm inside 10 mm and 30 mm long, between ports whose
/// TEM mode has the path from the inner conductor to the outer along x,
/// the loop around the inner, or both, referred to `reference`.
fn coax_with_lines(
    path: bool,
    current: bool,
    reference: Option<&str>,
    band: (&str, &str),
) -> Project {
    use crate::data::excitation::ModeVoltage;
    let mut project = guide(("24", "24", "30"), band);
    project
        .create_object(ObjectInput::new(
            "outer",
            PEC,
            cuboid(("0", "0", "0"), ("24", "24", "30")),
        ))
        .unwrap();
    let cylinder = |radius: &str| Shape::Cylinder {
        start: point("12", "12", "0"),
        end: point("12", "12", "30"),
        radius: radius.into(),
    };
    project
        .create_object(ObjectInput::new("dielectric", VACUUM, cylinder("10")))
        .unwrap();
    project
        .create_object(ObjectInput::new("inner", PEC, cylinder("3")))
        .unwrap();
    let xy = |x: &str, y: &str| Point {
        anchor: None,
        x: Some(x.to_owned()),
        y: Some(y.to_owned()),
        z: None,
    };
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
                        system: None,
                        number: 1,
                        voltage: path.then(|| ModeVoltage {
                            position: xy("15", "12"),
                            end: xy("22", "12"),
                        }),
                        current: current.then(|| Region {
                            min: xy("7", "7"),
                            max: xy("17", "17"),
                        }),
                    }],
                    reference_impedance: reference.map(Into::into),
                    reference_plane: None,
                },
            })
            .unwrap();
    }
    project
}

fn coax_setup() -> SolverSetup<String> {
    full_mesh("fdtd_3d")
        .with("cells_per_wavelength", "40")
        .with("pml_cells", "24")
        .with("subpixel", "4")
        .with("min_cell_size", "0.01")
        .with_choice("stop", "energy_decay")
        .with("level_db", "-50")
}

/// A square coaxial line, 6 mm inside 24 mm, 30 mm long, with a port on
/// each end whose voltage runs from the inner conductor out along x; its
/// `half` past x = 12 mm, the symmetry plane a magnetic wall.
fn square_coax(half: bool) -> Project {
    use crate::data::excitation::ModeVoltage;
    let x0 = if half { "12" } else { "0" };
    let mut project = Project::new(
        "square coax".into(),
        Dimension::Three,
        Units::default(),
        Interval::new("2".into(), "6".into()),
    )
    .unwrap();
    // Tests set the padding they rely on.
    project
        .update_domain(crate::data::domain::DomainPatch {
            padding: Some(crate::data::domain::Faces::all(
                crate::data::domain::Dimension::Three,
                "0".to_owned(),
            )),
            ..Default::default()
        })
        .unwrap();
    project
        .update_domain(DomainPatch {
            boundaries: Some(Faces {
                x_min: Some(if half {
                    Boundary::Magnetic
                } else {
                    Boundary::Electric
                }),
                x_max: Some(Boundary::Electric),
                y_min: Some(Boundary::Electric),
                y_max: Some(Boundary::Electric),
                z_min: Boundary::Open,
                z_max: Boundary::Open,
            }),
            ..Default::default()
        })
        .unwrap();
    project
        .create_object(ObjectInput::new(
            "space",
            VACUUM,
            cuboid((x0, "0", "0"), ("24", "24", "30")),
        ))
        .unwrap();
    project
        .create_object(ObjectInput::new(
            "inner",
            PEC,
            cuboid(
                (if half { "12" } else { "9" }, "9", "0"),
                ("15", "15", "30"),
            ),
        ))
        .unwrap();
    let xy = |x: &str, y: &str| Point {
        anchor: None,
        x: Some(x.to_owned()),
        y: Some(y.to_owned()),
        z: None,
    };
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
                        system: None,
                        number: 1,
                        voltage: Some(ModeVoltage {
                            position: xy("15", "12"),
                            end: xy("24", "12"),
                        }),
                        current: None,
                    }],
                    reference_impedance: None,
                    reference_plane: None,
                },
            })
            .unwrap();
    }
    project
}

/// The line impedance of port 1's first mode, from a survey of the modes.
fn surveyed_impedance(project: &mut Project) -> f64 {
    let setup = project
        .create_setup(SetupInput {
            name: "td".into(),
            setup: coax_setup(),
        })
        .unwrap();
    let spec = JobSpec::new(project, setup, None).unwrap();
    let survey = crate::jobs::solver::port_modes_job(&spec, &Fdtd3d)
        .unwrap()
        .expect("the 3D FDTD solves port modes");
    match &survey.values["0.0.line_impedance"] {
        crate::jobs::results::DiagnosticValue::Number { value, .. } => *value,
        _ => panic!("no line impedance"),
    }
}

#[test]
fn a_port_beside_a_magnetic_wall_carries_the_half_lines_mode() {
    // The mode solver's divergence left out normal E at a magnetic end, as
    // though it mirrored evenly: charge left through the wall, which took
    // it as an electric wall would. Here the half read 151.03 Ω and
    // reflected 1.6 %; a coupled stripline's even half, whose strip faces
    // the wall, carried the odd mode and reflected nearly all of it.
    let whole = surveyed_impedance(&mut square_coax(false));
    let mut project = square_coax(true);
    let half = surveyed_impedance(&mut project);
    eprintln!("Z whole {whole:.4} Ω, half {half:.4} Ω");
    assert!(
        (half / (2.0 * whole) - 1.0).abs() < 0.005,
        "the half line's Z is {half} Ω, not twice {whole}"
    );
    s_parameters(&mut project);
    let results = run_on(&mut project, coax_setup(), &Fdtd3d).unwrap();
    let (_, n, s) = s_matrix(&results);
    let reflected = s.chunks(n * n).map(|s| s[0].abs()).fold(0.0, f64::max);
    eprintln!("|S11| ≤ {reflected:.2e}");
    assert!(reflected < 1e-3, "|S11| up to {reflected}");
}

/// Two square conductors, 4 mm, side by side in a closed 24 × 12 mm box,
/// 30 mm long, with ports on both ends listing two TEM modes, at 0° and
/// 90°, each with the voltage path from one conductor up to the box if
/// `paths`.
fn twin_line(paths: bool) -> Project {
    use crate::data::excitation::ModeVoltage;
    let mut project = Project::new(
        "twin line".into(),
        Dimension::Three,
        Units::default(),
        Interval::new("2".into(), "6".into()),
    )
    .unwrap();
    // Tests set the padding they rely on.
    project
        .update_domain(crate::data::domain::DomainPatch {
            padding: Some(crate::data::domain::Faces::all(
                crate::data::domain::Dimension::Three,
                "0".to_owned(),
            )),
            ..Default::default()
        })
        .unwrap();
    project
        .update_domain(DomainPatch {
            boundaries: Some(Faces {
                x_min: Some(Boundary::Electric),
                x_max: Some(Boundary::Electric),
                y_min: Some(Boundary::Electric),
                y_max: Some(Boundary::Electric),
                z_min: Boundary::Open,
                z_max: Boundary::Open,
            }),
            ..Default::default()
        })
        .unwrap();
    project
        .create_object(ObjectInput::new(
            "space",
            VACUUM,
            cuboid(("0", "0", "0"), ("24", "12", "30")),
        ))
        .unwrap();
    for (name, x0, x1) in [("left", "5", "9"), ("right", "15", "19")] {
        project
            .create_object(ObjectInput::new(
                name,
                PEC,
                cuboid((x0, "4", "0"), (x1, "8", "30")),
            ))
            .unwrap();
    }
    let xy = |x: &str, y: &str| Point {
        anchor: None,
        x: Some(x.to_owned()),
        y: Some(y.to_owned()),
        z: None,
    };
    for (name, face) in [("in", Face::ZMin), ("out", Face::ZMax)] {
        let modes = [("7", "0"), ("17", "90")]
            .map(|(x, angle)| Mode::Tem {
                polarization: Polarization {
                    angle: angle.into(),
                },
                voltage: paths.then(|| ModeVoltage {
                    position: xy(x, "8"),
                    end: xy(x, "12"),
                }),
                current: None,
            })
            .to_vec();
        project
            .create_excitation(ExcitationInput {
                placing: Default::default(),
                name: name.into(),
                signal: None,
                kind: ExcitationKind::WaveguidePort {
                    direction: None,
                    face,
                    region: None,
                    modes,
                    reference_impedance: None,
                    reference_plane: None,
                },
            })
            .unwrap();
    }
    project
}

#[test]
fn tem_modes_in_a_closed_box_are_picked_by_their_voltage_paths() {
    // In a closed box every TEM mode's mean E is 0, so a polarization
    // picked the same one of the pair for both terminals. Each now takes
    // the mode its path sees most, apart from the port's modes before it.
    let mut project = twin_line(false);
    let refused = run_on(&mut project, coax_setup(), &Fdtd3d).unwrap_err();
    eprintln!("without paths: {refused}");
    assert!(refused.to_string().contains("cannot pick"), "{refused}");
    let mut project = twin_line(true);
    s_parameters(&mut project);
    let results = run_on(&mut project, coax_setup(), &Fdtd3d).unwrap();
    let (_, n, s) = s_matrix(&results);
    assert_eq!(n, 4);
    // Terminals: in's modes 1, 2, then out's.
    let (mut through, mut crossed): (f64, f64) = (0.0, 0.0);
    for s in s.chunks(n * n) {
        for mode in 0..2 {
            let at = |i: usize| s[i * n + mode].abs();
            through = through.max((at(2 + mode) - 1.0).abs());
            crossed = crossed.max(at(1 - mode)).max(at(3 - mode)).max(at(mode));
        }
    }
    eprintln!("||S through| − 1| ≤ {through:.2e}, others ≤ {crossed:.2e}");
    assert!(through < 1e-3, "|S| through off by up to {through}");
    assert!(
        crossed < 1e-3,
        "|S| to the other mode or back up to {crossed}"
    );
}

#[test]
fn a_coaxial_ports_line_impedance_is_its_z0_by_each_definition() {
    let z0 = 60.0 * (10.0f64 / 3.0).ln();
    for (path, current, name) in [
        (true, false, "the path"),
        (false, true, "the loop"),
        (true, true, "both"),
    ] {
        let mut project = coax_with_lines(path, current, None, ("2", "6"));
        let setup = project
            .create_setup(SetupInput {
                name: "td".into(),
                setup: coax_setup(),
            })
            .unwrap();
        let spec = JobSpec::new(&project, setup, None).unwrap();
        let survey = crate::jobs::solver::port_modes_job(&spec, &Fdtd3d)
            .unwrap()
            .expect("the 3D FDTD solves port modes");
        let number = |key: &str| match &survey.values[key] {
            crate::jobs::results::DiagnosticValue::Number { value, .. } => *value,
            _ => panic!("no {key}"),
        };
        let z = number("0.0.line_impedance");
        eprintln!("Z from {name}: {z:.4} Ω against {z0:.4}");
        assert!(
            (z / z0 - 1.0).abs() < 0.01,
            "Z from {name}: {z} Ω, not {z0}"
        );
        if path {
            assert!(number("0.0.voltage") > 0.0);
        }
        if path && current {
            // V I is the mode's unit power, as for any TEM line.
            let power = number("0.0.voltage") * number("0.0.current");
            eprintln!("V I = {power:.6} W");
            assert!((power - 1.0).abs() < 0.01, "V I = {power} W");
        }
    }
}

#[test]
fn a_coaxial_line_against_50_ohms_is_a_textbook_line_section() {
    // Z₀ 72.2 Ω for 30 mm between 50 Ω references: S₁₁ and S₂₁ of a line
    // section, Γ (1 − e^{−2jθ}) / (1 − Γ² e^{−2jθ}) and
    // (1 − Γ²) e^{−jθ} / (1 − Γ² e^{−2jθ}), θ = β 30 mm.
    let z0 = 60.0 * (10.0f64 / 3.0).ln();
    let mut project = coax_with_lines(true, false, Some("50"), ("2", "6"));
    s_parameters(&mut project);
    let results = run_on(&mut project, coax_setup(), &Fdtd3d).unwrap();
    let (frequencies, n, s) = s_matrix(&results);
    assert_eq!(n, 2);
    let gamma = (z0 - 50.0) / (z0 + 50.0);
    let mut worst: f64 = 0.0;
    for (k, &f) in frequencies.iter().enumerate() {
        let theta = 2.0 * PI * f / C_0 * 0.03;
        let twice = Complex::new((2.0 * theta).cos(), -(2.0 * theta).sin());
        let once = Complex::new(theta.cos(), -theta.sin());
        let denominator = Complex::new(1.0, 0.0) - twice * (gamma * gamma);
        let s11 = (Complex::new(1.0, 0.0) - twice) * gamma / denominator;
        let s21 = once * (1.0 - gamma * gamma) / denominator;
        let at = |i: usize, j: usize| s[(k * n + i) * n + j];
        worst = worst
            .max((at(0, 0).abs() - s11.abs()).abs())
            .max((at(1, 0).abs() - s21.abs()).abs());
    }
    eprintln!("|S| off the line section's by {worst:.2e}");
    assert!(worst < 0.01, "|S| off by {worst}");
}

/// A periodic PEC screen at z 50–52 mm with a square hole from 6 to
/// 14 mm along x and y, under a normal plane wave: four bars, or one plate
/// with the hole subtracted.
fn screen_with_a_hole(boolean: bool) -> Results<Array> {
    use crate::data::node::{NodeInput, Operation};

    let mut project = project(("20", "20", "100"), Boundary::Periodic, Boundary::Open);
    let layer =
        |(x0, x1): (&str, &str), (y0, y1): (&str, &str)| cuboid((x0, y0, "50"), (x1, y1, "52"));
    if boolean {
        project
            .create_node(NodeInput::boolean(
                "screen",
                Operation::Subtract,
                PEC,
                vec![
                    NodeInput::operand("plate", layer(("0", "20"), ("0", "20"))),
                    NodeInput::operand("hole", layer(("6", "14"), ("6", "14"))),
                ],
            ))
            .unwrap();
    } else {
        for (name, x, y) in [
            ("left", ("0", "6"), ("0", "20")),
            ("right", ("14", "20"), ("0", "20")),
            ("front", ("6", "14"), ("0", "6")),
            ("back", ("6", "14"), ("14", "20")),
        ] {
            project
                .create_object(ObjectInput::new(name, PEC, layer(x, y)))
                .unwrap();
        }
    }
    plane_wave(&mut project, "0", "0", "0");
    probe(&mut project, Component::X, ("10", "10", "80"));
    run(&mut project, "20")
}

#[test]
fn a_subtracted_hole_is_the_bars_around_it() {
    // The same points and mesh lines: the same run, to the last bit.
    let (bars, boolean) = (screen_with_a_hole(false), screen_with_a_hole(true));
    assert_eq!(bars.outputs.len(), 1);
    assert_eq!(bars.outputs[0].data, boolean.outputs[0].data);
    // Something comes through the hole.
    let (_, _, values) = signal(&bars, 0);
    let peak = values
        .iter()
        .fold(0.0f64, |peak, value| peak.max(value.abs()));
    assert!(peak > 0.01, "peak {peak}");
}

#[test]
fn a_port_in_a_dielectric_with_a_loss_tangent_takes_its_band_values() {
    // A board's port sits in its FR4: the port's edge keeps ε and σ at the
    // band and drops the dispersion, and the run says so.
    use crate::data::material::LossTangent;
    let mut project = project(("40", "40", "60"), Boundary::Open, Boundary::Open);
    let fr4 = named(
        &mut project,
        "FR4",
        NormalMaterial {
            loss_tangent: Some(LossTangent {
                tan_delta: "0.02".into(),
                frequency: "5".into(),
            }),
            ..normal("4.3")
        },
    );
    project
        .create_object(ObjectInput::new(
            "substrate",
            fr4,
            cuboid(("10", "10", "25"), ("30", "30", "35")),
        ))
        .unwrap();
    dipole(&mut project, "feed", ("20", "20"), ("28", "32"));
    s_parameters(&mut project);
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "15")
            .with("frequency_points", "10")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-40"),
    )
    .unwrap();
    assert!(
        results
            .warnings
            .iter()
            .any(|warning| warning.contains("dispersive material")),
        "{:?}",
        results.warnings
    );
    let (frequencies, n, s) = s_matrix(&results);
    assert_eq!(n, 1);
    for (k, s11) in s.iter().enumerate() {
        assert!(
            s11.abs() <= 1.0 + 1e-3,
            "|S11| = {} at {} GHz",
            s11.abs(),
            frequencies[k] / 1e9
        );
    }
}

/// S₁₁ of a dipole beside a PEC block from (24, 14, 20) to (32, 26, 40)
/// mm, made by `block`.
fn dipole_beside(block: impl FnOnce(&mut Project)) -> Vec<Complex> {
    let mut project = project(("40", "40", "60"), Boundary::Open, Boundary::Open);
    block(&mut project);
    dipole(&mut project, "feed", ("14", "20"), ("22", "38"));
    s_parameters(&mut project);
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "15")
            .with("frequency_points", "10")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-40"),
    )
    .unwrap();
    s_matrix(&results).2
}

#[test]
fn a_mesh_block_is_the_box_it_bounds() {
    use crate::data::mesh::{MeshContent, MeshImport};
    let boxed = dipole_beside(|project| {
        project
            .create_object(ObjectInput::new(
                "block",
                PEC,
                cuboid(("24", "14", "20"), ("32", "26", "40")),
            ))
            .unwrap();
    });
    // The same block, 8 × 12 × 20 mm, as two triangles a face.
    let corner = |k: usize| {
        [
            if k & 1 == 0 { 24 } else { 32 },
            if k & 2 == 0 { 14 } else { 26 },
            if k & 4 == 0 { 20 } else { 40 },
        ]
    };
    let faces = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    let mut text = String::from("solid block\n");
    for face in faces {
        for t in [[0, 1, 2], [0, 2, 3]] {
            text.push_str("facet normal 0 0 0\nouter loop\n");
            for k in t {
                let [x, y, z] = corner(face[k]);
                text.push_str(&format!("vertex {x} {y} {z}\n"));
            }
            text.push_str("endloop\nendfacet\n");
        }
    }
    text.push_str("endsolid block\n");
    let meshed = dipole_beside(|project| {
        let imported = project
            .import_mesh(MeshImport {
                name: "block".into(),
                file_name: "block.stl".into(),
                content: MeshContent::Text(text),
                parent: None,
                material: Some(PEC),
                scale: None,
            })
            .unwrap();
        assert!(imported.notes.is_empty(), "{:?}", imported.notes);
    });
    let worst = boxed
        .iter()
        .zip(&meshed)
        .map(|(a, b)| (*a - *b).abs())
        .fold(0.0, f64::max);
    eprintln!("|S11(box) − S11(mesh)| up to {worst:.2e}");
    assert!(worst < 1e-3, "{worst}");
}

#[test]
fn a_gpu_is_chosen_by_its_index_or_name() {
    let preferred = match super::gpu::probe() {
        Ok(name) => name,
        Err(why) => {
            eprintln!("skipped: {why}");
            return;
        }
    };
    // The GPU it prefers is among those it lists, by index and by name.
    let error = super::gpu::probe_choice("no such GPU").unwrap_err();
    assert!(error.contains(&format!(": {preferred}")), "{error}");
    let index = (0..8)
        .find(|index| super::gpu::probe_choice(&index.to_string()).as_ref() == Ok(&preferred))
        .expect("the preferred GPU by its index");
    eprintln!("GPU {index}: {preferred}; {error}");
    assert_eq!(
        super::gpu::probe_choice(&preferred.to_lowercase()),
        Ok(preferred.clone())
    );
    assert!(
        super::gpu::probe_choice("99")
            .unwrap_err()
            .contains("no GPU 99")
    );
}

/// The strip line's run on the CPU and on the GPU.
fn strip_both(project: &mut Project) -> (Results<Array>, Results<Array>) {
    strip_both_until(project, "200")
}

/// As `strip_both`, to `max_time` ns at most.
fn strip_both_until(project: &mut Project, max_time: &str) -> (Results<Array>, Results<Array>) {
    let setup = |id: &str| {
        full_mesh(id)
            .with("cells_per_wavelength", "30")
            .with("pml_cells", "24")
            .with("frequency_points", "11")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-80")
            .with_choice("time_limit", "set")
            .with("max_time", max_time)
    };
    let cpu = run_on(project, setup("fdtd_3d"), &Fdtd3d).unwrap();
    let gpu = run_on(project, setup("fdtd_3d_gpu"), &Fdtd3dGpu).unwrap();
    (cpu, gpu)
}

/// The largest difference between two runs' energy balances, over the
/// peak incident power.
fn balances_differ(cpu: &Results<Array>, gpu: &Results<Array>) -> f64 {
    let (a, b) = (balance_of(cpu), balance_of(gpu));
    let peak = real(&a.incident.data)
        .iter()
        .fold(0.0f64, |m, &x| m.max(x.abs()));
    let mut worst: f64 = 0.0;
    let mut tables = vec![
        (&a.ports, &b.ports),
        (&a.materials, &b.materials),
        (&a.residual, &b.residual),
    ];
    if let (Some(x), Some(y)) = (&a.elements, &b.elements) {
        tables.push((x, y));
    }
    for (x, y) in tables {
        for (x, y) in real(&x.data).iter().zip(real(&y.data)) {
            worst = worst.max((x - y).abs() / peak);
        }
    }
    worst
}

#[test]
fn elements_and_discrete_ports_run_on_the_gpu_as_on_the_cpu() {
    use crate::data::element::{Circuit, Topology};
    if let Err(why) = super::gpu::probe() {
        eprintln!("skipped: {why}");
        return;
    }
    let mut project = strip_line();
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "feed".into(),
            signal: None,
            kind: ExcitationKind::DiscretePort {
                position: point("0", "0", "20"),
                end: Some(point("1", "0", "20")),
                modes: vec![Mode::Tem {
                    voltage: None,
                    current: None,
                    polarization: Polarization { angle: "0".into() },
                }],
                impedance: Some("50".into()),
                load: None,
            },
        })
        .unwrap();
    s_parameters(&mut project);
    energy_balance(&mut project);
    across(
        &mut project,
        "tank",
        Circuit::Rlc {
            topology: Topology::Parallel,
            resistance: Some("200".into()),
            inductance: Some("5".into()),
            capacitance: Some("0.5".into()),
        },
    );
    // A series branch whose resistance varies in time: its map changes
    // every step.
    project
        .create_element(crate::data::element::ElementInput {
            state: None,
            ports: Vec::new(),
            model: None,
            placing: Default::default(),
            name: "branch".into(),
            position: point("0", "0", "40"),
            end: Some(point("1", "0", "40")),
            circuit: Circuit::Rlc {
                topology: Topology::Series,
                resistance: Some("100 + 50 * sin(6 * $t)".into()),
                inductance: Some("2".into()),
                capacitance: Some("1".into()),
            },
        })
        .unwrap();
    let (cpu, gpu) = strip_both(&mut project);
    let ((_, n, a), (_, _, b)) = (s_matrix(&cpu), s_matrix(&gpu));
    assert_eq!(n, 1);
    let worst = a
        .iter()
        .zip(&b)
        .map(|(a, b)| (*a - *b).abs())
        .fold(0.0, f64::max);
    let balance = balances_differ(&cpu, &gpu);
    eprintln!("S11 off by up to {worst:.2e}, the balance by {balance:.2e}");
    assert!(worst < 1e-3, "S11 on the GPU is off by up to {worst}");
    assert!(
        balance < 1e-3,
        "the balance on the GPU is off by up to {balance}"
    );
}

#[test]
fn sources_run_on_the_gpu_as_on_the_cpu() {
    if let Err(why) = super::gpu::probe() {
        eprintln!("skipped: {why}");
        return;
    }
    for voltage in [true, false] {
        let mut project = strip_line();
        let (position, end) = (point("0", "0", "30"), Some(point("1", "0", "30")));
        let polarization = Polarization { angle: "0".into() };
        let kind = if voltage {
            ExcitationKind::VoltageSource {
                position,
                end,
                polarization,
                pitch: "1".into(),
                voltage: "2".into(),
            }
        } else {
            ExcitationKind::CurrentSource {
                position,
                end,
                polarization,
                pitch: "1".into(),
                current: "0.01".into(),
            }
        };
        project
            .create_excitation(ExcitationInput {
                placing: Default::default(),
                name: "drive".into(),
                signal: None,
                kind,
            })
            .unwrap();
        probe(&mut project, Component::X, ("0.5", "0", "15"));
        probe(&mut project, Component::X, ("0.5", "0", "45"));
        let (cpu, gpu) = strip_both(&mut project);
        for index in 0..2 {
            let (_, _, a) = signal(&cpu, index);
            let (_, _, b) = signal(&gpu, index);
            let peak = a.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
            let worst = a
                .iter()
                .zip(&b)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f64::max);
            eprintln!(
                "voltage {voltage}, probe {index}: off by {:.2e}",
                worst / peak
            );
            assert!(peak > 0.0);
            assert!(
                worst < 1e-4 * peak,
                "voltage {voltage}, probe {index}: off by {} of {peak}",
                worst / peak
            );
        }
    }
}

#[test]
fn lossy_metal_runs_on_the_gpu_as_on_the_cpu() {
    if let Err(why) = super::gpu::probe() {
        eprintln!("skipped: {why}");
        return;
    }
    // A lossy plate across a periodic cell and a sphere of the same metal,
    // whose cut faces take conformal walls.
    let mut project = project(("8", "8", "60"), Boundary::Periodic, Boundary::Open);
    let metal = lossy_metal(&mut project, "100");
    project
        .create_object(ObjectInput::new(
            "plate",
            metal,
            cuboid(("0", "0", "45"), ("8", "8", "50")),
        ))
        .unwrap();
    project
        .create_object(ObjectInput::new(
            "sphere",
            metal,
            Shape::Sphere {
                center: point("4", "4", "30"),
                radius: "2.6".into(),
            },
        ))
        .unwrap();
    plane_wave(&mut project, "0", "0", "0");
    probe(&mut project, Component::X, ("2", "3", "15"));
    energy_balance(&mut project);
    let setup = |id: &str| {
        full_mesh(id)
            .with("cells_per_wavelength", "30")
            .with("min_cell_size", "0.01")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-60")
    };
    let cpu = run_on(&mut project, setup("fdtd_3d"), &Fdtd3d).unwrap();
    let gpu = run_on(&mut project, setup("fdtd_3d_gpu"), &Fdtd3dGpu).unwrap();
    let (_, _, a) = signal(&cpu, 0);
    let (_, _, b) = signal(&gpu, 0);
    let peak = a.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
    let worst = a
        .iter()
        .zip(&b)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f64::max);
    let balance = balances_differ(&cpu, &gpu);
    eprintln!(
        "the probe off by {:.2e}, the balance by {balance:.2e}",
        worst / peak
    );
    assert!(worst < 1e-4 * peak, "the probe is off by {}", worst / peak);
    assert!(
        balance < 1e-3,
        "the balance on the GPU is off by up to {balance}"
    );
}

#[test]
fn diodes_and_circuits_run_on_the_gpu_as_on_the_cpu() {
    use crate::data::element::{Circuit, Diode};
    if let Err(why) = super::gpu::probe() {
        eprintln!("skipped: {why}");
        return;
    }
    // A voltage source drives a diode and a circuit of a resistor and a
    // diode in series across the strip line, hard enough to conduct.
    let mut project = strip_line();
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "drive".into(),
            signal: None,
            kind: ExcitationKind::VoltageSource {
                position: point("0", "0", "20"),
                end: Some(point("1", "0", "20")),
                polarization: Polarization { angle: "0".into() },
                pitch: "1".into(),
                voltage: "2".into(),
            },
        })
        .unwrap();
    across(
        &mut project,
        "detector",
        Circuit::Diode(Box::new(Diode {
            angle: "0".into(),
            pitch: "1".into(),
            saturation_current: Some("1e-9".into()),
            emission_coefficient: None,
            series_resistance: Some("2".into()),
            junction_capacitance: Some("0.2".into()),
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
    project
        .create_element(crate::data::element::ElementInput {
            state: None,
            ports: Vec::new(),
            model: None,
            placing: Default::default(),
            name: "clipper".into(),
            position: point("0", "0", "40"),
            end: Some(point("1", "0", "40")),
            circuit: Circuit::Netlist(Box::new(
                serde_json::from_value(serde_json::json!({
                    "angle": "180",
                    "pitch": "1",
                    "components": [
                        { "type": "resistor", "name": "R", "nodes": ["1", "2"], "value": "20" },
                        { "type": "diode", "name": "D", "nodes": ["2", "0"] }
                    ]
                }))
                .unwrap(),
            )),
        })
        .unwrap();
    probe(&mut project, Component::X, ("0.5", "0", "10"));
    probe(&mut project, Component::X, ("0.5", "0", "50"));
    energy_balance(&mut project);
    // A diode's junction keeps a slow tail; 20 ns hold the pulse and its
    // clipping.
    let (cpu, gpu) = strip_both_until(&mut project, "20");
    for index in 0..2 {
        let (_, _, a) = signal(&cpu, index);
        let (_, _, b) = signal(&gpu, index);
        let peak = a.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
        let worst = a
            .iter()
            .zip(&b)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max);
        eprintln!("probe {index}: off by {:.2e} of {peak:.3e}", worst / peak);
        assert!(
            worst < 1e-4 * peak,
            "probe {index}: off by {}",
            worst / peak
        );
    }
    let balance = balances_differ(&cpu, &gpu);
    eprintln!("the balance off by {balance:.2e}");
    assert!(
        balance < 1e-3,
        "the balance on the GPU is off by up to {balance}"
    );
}

#[test]
fn bloch_periodic_runs_on_the_gpu_as_on_the_cpu() {
    if let Err(why) = super::gpu::probe() {
        eprintln!("skipped: {why}");
        return;
    }
    // An oblique wave across both periodic axes onto a slab and a lossy
    // sphere, in each polarization.
    for psi in ["90", "0"] {
        let mut project = project_in(
            ("10", "10", "60"),
            Boundary::Periodic,
            Boundary::Open,
            ("4", "9"),
        );
        let slab = material(&mut project, "4", "0");
        project
            .create_object(ObjectInput::new(
                "slab",
                slab,
                cuboid(("0", "0", "20"), ("10", "10", "26")),
            ))
            .unwrap();
        let metal = lossy_metal(&mut project, "100");
        project
            .create_object(ObjectInput::new(
                "sphere",
                metal,
                Shape::Sphere {
                    center: point("5", "5", "38"),
                    radius: "2.6".into(),
                },
            ))
            .unwrap();
        plane_wave(&mut project, "20", "30", psi);
        probe(&mut project, Component::X, ("3", "4", "12"));
        probe(&mut project, Component::Z, ("6", "2", "48"));
        energy_balance(&mut project);
        let setup = |id: &str| {
            full_mesh(id)
                .with("cells_per_wavelength", "30")
                .with("min_cell_size", "0.01")
                .with_choice("stop", "energy_decay")
                .with("level_db", "-60")
        };
        let cpu = run_on(&mut project, setup("fdtd_3d"), &Fdtd3d).unwrap();
        let gpu = run_on(&mut project, setup("fdtd_3d_gpu"), &Fdtd3dGpu).unwrap();
        for (index, (a, b)) in flat(&cpu).iter().zip(flat(&gpu)).enumerate() {
            if a.is_empty() {
                continue;
            }
            // The decay, measured against what the wave leaves, may end a
            // check or two apart in single and double precision.
            assert!(
                a.len().abs_diff(b.len()) <= 2 * super::ENERGY_INTERVAL,
                "ψ {psi}, output {index}: {} samples against {}",
                a.len(),
                b.len()
            );
            let peak = a.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
            let worst = a
                .iter()
                .zip(&b)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f64::max);
            eprintln!(
                "ψ {psi}, output {index}: off by {:.2e} of {peak:.3e}",
                worst / peak
            );
            assert!(
                worst < 1e-4 * peak,
                "ψ {psi}, output {index}: off by {}",
                worst / peak
            );
        }
        let balance = balances_differ(&cpu, &gpu);
        eprintln!("ψ {psi}: the balance off by {balance:.2e}");
        assert!(balance < 1e-3, "ψ {psi}: the balance off by {balance}");
    }
}

/// Steps per second of a Bloch-periodic cell: a dielectric disc on a
/// 20 mm square cell, a wave at 30°, 2 ns. `CELLS` changes the cells per
/// wavelength.
fn speed_bloch_of(solver: &dyn Solver, id: &str) {
    let mut project = project_in(
        ("20", "20", "80"),
        Boundary::Periodic,
        Boundary::Open,
        ("4", "9"),
    );
    let disc = material(&mut project, "4", "0");
    project
        .create_object(ObjectInput::new(
            "disc",
            disc,
            Shape::Cylinder {
                start: point("10", "10", "38"),
                end: point("10", "10", "42"),
                radius: "7".into(),
            },
        ))
        .unwrap();
    plane_wave(&mut project, "30", "0", "90");
    probe(&mut project, Component::Y, ("10", "10", "60"));
    let cells = std::env::var("CELLS").unwrap_or_else(|_| "20".into());
    let setup = full_mesh(id)
        .with("cells_per_wavelength", &cells)
        .with("min_cell_size", "0.01")
        .with_choice("stop", "duration")
        .with("duration", "2");
    let started = std::time::Instant::now();
    let results = run_on(&mut project, setup, solver).unwrap();
    let elapsed = started.elapsed().as_secs_f64();
    let steps = flat(&results)[0].len() / 2;
    eprintln!(
        "{id}, Bloch, {cells} cells per wavelength: {steps} steps in {elapsed:.2} s: {:.1} steps/s",
        steps as f64 / elapsed
    );
}

#[test]
#[ignore = "a benchmark: cargo test --release -p odezva-solvers-3d speed -- --ignored --nocapture"]
fn speed_bloch() {
    speed_bloch_of(&Fdtd3d, "fdtd_3d");
}

#[test]
#[ignore = "a benchmark: cargo test --release -p odezva-solvers-3d speed -- --ignored --nocapture"]
fn speed_bloch_gpu() {
    if super::gpu::probe().is_err() {
        return;
    }
    speed_bloch_of(&Fdtd3dGpu, "fdtd_3d_gpu");
}

/// With the start's lines kept, a point that moves a block's edge differs
/// from the start's mesh only around that edge, where a fresh mesh would
/// shift lines along the whole axis; the start itself meshes as before.
#[test]
fn kept_mesh_lines_change_only_around_what_moved() {
    let mut project = project(("30", "30", "30"), Boundary::Open, Boundary::Open);
    project
        .create_parameter("a".into(), String::new(), "12".into())
        .unwrap();
    let glass = material(&mut project, "9", "0");
    project
        .create_object(ObjectInput::new(
            "block",
            glass,
            cuboid(("6", "6", "6"), ("a", "20", "20")),
        ))
        .unwrap();
    plane_wave(&mut project, "0", "0", "0");
    let setup = project
        .create_setup(SetupInput {
            name: "td".into(),
            setup: full_mesh("fdtd_3d").with("cells_per_wavelength", "10"),
        })
        .unwrap();
    let mesh = |a: &str, kept: Option<&crate::jobs::MeshLines>| {
        let mut spec = JobSpec::new(&project, setup, None).unwrap();
        spec.values = Some(vec![crate::jobs::ParameterValue {
            parameter: "a".into(),
            value: a.into(),
        }]);
        spec.mesh_lines = kept.cloned();
        let mesh =
            crate::jobs::solver::mesh_job(&spec, &Fdtd3d.info(), &super::Rectilinear3d).unwrap();
        let axis = |name: &str| real(&mesh.arrays[name].array.data).to_vec();
        crate::jobs::MeshLines {
            x: axis("x"),
            y: axis("y"),
            z: axis("z"),
        }
    };
    let start = mesh("12", None);
    assert_eq!(mesh("12", Some(&start)), start);

    let moved = mesh("13.3", Some(&start));
    assert!(moved.x.iter().any(|&x| (x - 13.3e-3).abs() < 1e-12));
    assert_eq!(
        (moved.y.clone(), moved.z.clone()),
        (start.y.clone(), start.z.clone())
    );
    let away = |lines: &[f64]| -> Vec<f64> {
        lines
            .iter()
            .copied()
            .filter(|&x| !(11.5e-3..14.5e-3).contains(&x))
            .collect()
    };
    assert_eq!(away(&moved.x), away(&start.x));
    // Without the kept lines the block's other cells shift too.
    assert_ne!(away(&mesh("13.3", None).x), away(&start.x));
}

#[test]
fn a_curved_solid_is_meshed_finer_across_its_axis() {
    // A rod of radius 2 mm along z in 3 mm cells: across it the cells
    // shrink to a quarter of its radius; along it they do not.
    let mesh_with = |cells_per_radius: &str| {
        let mut project = project(("30", "30", "30"), Boundary::Open, Boundary::Open);
        project
            .create_object(ObjectInput::new(
                "rod",
                PEC,
                Shape::Cylinder {
                    start: point("15", "15", "5"),
                    end: point("15", "15", "25"),
                    radius: "2".into(),
                },
            ))
            .unwrap();
        plane_wave(&mut project, "0", "0", "0");
        let setup = project
            .create_setup(SetupInput {
                name: "td".into(),
                setup: full_mesh("fdtd_3d")
                    .with("cells_per_wavelength", "10")
                    .with("cells_per_radius", cells_per_radius),
            })
            .unwrap();
        let spec = JobSpec::new(&project, setup, None).unwrap();
        crate::jobs::solver::mesh_job(&spec, &Fdtd3d.info(), &super::Rectilinear3d).unwrap()
    };
    // The largest cell between `low` and `high` mm along an axis.
    let largest = |mesh: &crate::jobs::results::DiagnosticResult<Array>,
                   axis: &str,
                   (low, high): (f64, f64)| {
        let nodes = real(&mesh.arrays[axis].array.data).to_vec();
        nodes
            .windows(2)
            .filter(|pair| pair[0] >= low * 1e-3 - 1e-9 && pair[1] <= high * 1e-3 + 1e-9)
            .map(|pair| pair[1] - pair[0])
            .fold(0.0, f64::max)
    };
    let refined = mesh_with("4");
    assert!(largest(&refined, "x", (13.0, 17.0)) <= 0.5e-3 + 1e-9);
    assert!(largest(&refined, "y", (13.0, 17.0)) <= 0.5e-3 + 1e-9);
    assert!(largest(&refined, "z", (8.0, 22.0)) > 1e-3);
    let plain = mesh_with("0");
    assert!(largest(&plain, "x", (13.0, 17.0)) > 1e-3);
    // Each cell's material comes too, in runs that cover every cell.
    let runs = real(&refined.arrays["cell_materials"].array.data).to_vec();
    let cells: f64 = ["x", "y", "z"]
        .map(|axis| (real(&refined.arrays[axis].array.data).len() - 1) as f64)
        .iter()
        .product();
    assert_eq!(runs.chunks(2).map(|run| run[1]).sum::<f64>(), cells);
    assert!(runs.chunks(2).any(|run| run[0] == PEC.0 as f64));
}

#[test]
fn global_mesh_settings_coarsen_the_padding_and_refine_metal_edges() {
    // A conductor block in a 30 mm box, 10 mm of padding around, in 3 mm
    // cells (10 per wavelength at 10 GHz).
    let mesh_with = |settings: &[(&str, &str)]| {
        let mut project = project(("30", "30", "30"), Boundary::Open, Boundary::Open);
        project
            .update_domain(DomainPatch {
                padding: Some(Faces::all(Dimension::Three, "10".to_owned())),
                ..Default::default()
            })
            .unwrap();
        project
            .create_object(ObjectInput::new(
                "block",
                PEC,
                cuboid(("10", "10", "10"), ("20", "20", "20")),
            ))
            .unwrap();
        plane_wave(&mut project, "0", "0", "0");
        let mut setup = full_mesh("fdtd_3d").with("cells_per_wavelength", "10");
        for (name, value) in settings {
            setup = setup.with(name, value);
        }
        let setup = project
            .create_setup(SetupInput {
                name: "td".into(),
                setup,
            })
            .unwrap();
        let spec = JobSpec::new(&project, setup, None).unwrap();
        let mesh =
            crate::jobs::solver::mesh_job(&spec, &Fdtd3d.info(), &super::Rectilinear3d).unwrap();
        real(&mesh.arrays["x"].array.data).to_vec()
    };
    // The largest cell between `low` and `high` mm.
    let largest = |nodes: &[f64], (low, high): (f64, f64)| {
        nodes
            .windows(2)
            .filter(|pair| pair[0] >= low * 1e-3 - 1e-9 && pair[1] <= high * 1e-3 + 1e-9)
            .map(|pair| pair[1] - pair[0])
            .fold(0.0, f64::max)
    };
    let plain = mesh_with(&[]);
    assert!(largest(&plain, (-10.0, -2.0)) <= 3e-3 + 1e-9);
    // Far cells up to twice as large in the padding.
    let far = mesh_with(&[("max_cell_far", "2")]);
    assert!(largest(&far, (-10.0, -2.0)) > 4e-3);
    assert!(largest(&far, (0.0, 30.0)) <= 3e-3 + 1e-9);
    assert!(far.len() < plain.len());
    // Metal edges in cells of 3 / 6 = 0.5 mm, three of them each side.
    let edges = mesh_with(&[("edge_refinement", "6")]);
    assert!(largest(&edges, (8.5, 11.5)) <= 0.5e-3 + 1e-9);
    let within = |nodes: &[f64]| {
        nodes
            .iter()
            .filter(|&&x| (8.5e-3..=11.5e-3).contains(&x))
            .count()
    };
    assert!(
        within(&plain) <= 3 && within(&edges) >= 6,
        "{} {}",
        within(&plain),
        within(&edges)
    );
    // A relative minimum of 3 / 2 mm keeps out the 0.5 mm cells. A span
    // divides evenly, and the one across the mirror plane in the middle
    // into an even count, so a cell may come under it.
    let merged = mesh_with(&[("edge_refinement", "6"), ("min_cell_fraction", "2")]);
    let smallest = merged
        .windows(2)
        .map(|p| p[1] - p[0])
        .fold(f64::INFINITY, f64::min);
    assert!(smallest > 1.1e-3, "{smallest}");
}

#[test]
fn a_mesh_rule_refines_its_selection_and_can_ignore_it() {
    // Two dielectric blocks in 3 mm cells; a rule over the first.
    let mesh_with = |rule: Option<crate::data::setup::MeshRule<String>>| {
        let mut project = project(("40", "10", "10"), Boundary::Open, Boundary::Open);
        let first = project
            .create_object(ObjectInput::new(
                "first",
                VACUUM,
                cuboid(("5", "2", "2"), ("12", "8", "8")),
            ))
            .unwrap();
        project
            .create_object(ObjectInput::new(
                "second",
                VACUUM,
                cuboid(("25", "2", "2"), ("32", "8", "8")),
            ))
            .unwrap();
        plane_wave(&mut project, "0", "0", "0");
        let mut setup = full_mesh("fdtd_3d").with("cells_per_wavelength", "10");
        if let Some(mut rule) = rule {
            rule.nodes = vec![first];
            setup.mesh_rules.push(rule);
        }
        let setup = project
            .create_setup(SetupInput {
                name: "td".into(),
                setup,
            })
            .unwrap();
        let spec = JobSpec::new(&project, setup, None).unwrap();
        let mesh =
            crate::jobs::solver::mesh_job(&spec, &Fdtd3d.info(), &super::Rectilinear3d).unwrap();
        real(&mesh.arrays["x"].array.data).to_vec()
    };
    let largest = |nodes: &[f64], (low, high): (f64, f64)| {
        nodes
            .windows(2)
            .filter(|pair| pair[0] >= low * 1e-3 - 1e-9 && pair[1] <= high * 1e-3 + 1e-9)
            .map(|pair| pair[1] - pair[0])
            .fold(0.0, f64::max)
    };
    let has = |nodes: &[f64], at: f64| nodes.iter().any(|x| (x - at * 1e-3).abs() < 1e-9);
    let plain = mesh_with(None);
    assert!(has(&plain, 5.0) && has(&plain, 12.0));
    assert!(largest(&plain, (5.0, 12.0)) > 1e-3);
    // Cells of 0.5 mm over the first block (mm in the project's units),
    // the second untouched.
    let mut rule = crate::data::setup::MeshRule::over(Vec::new());
    rule.step = Some("0.5".to_owned());
    let refined = mesh_with(Some(rule.clone()));
    assert!(largest(&refined, (5.0, 12.0)) <= 0.5e-3 + 1e-9);
    assert!(largest(&refined, (25.0, 32.0)) > 1e-3);
    // Ten cells across it instead.
    let mut across = crate::data::setup::MeshRule::over(Vec::new());
    across.cells_across = Some("10".to_owned());
    let across = mesh_with(Some(across));
    assert!(largest(&across, (5.0, 12.0)) <= 0.7e-3 + 1e-9);
    // Ignored, it places no lines of its own.
    let mut ignored = crate::data::setup::MeshRule::over(Vec::new());
    ignored.ignore = true;
    let ignored = mesh_with(Some(ignored));
    assert!(!has(&ignored, 5.0) && !has(&ignored, 12.0));
    assert!(has(&ignored, 25.0) && has(&ignored, 32.0));
}

#[test]
fn a_beveled_booleans_operand_faces_lie_on_mesh_lines() {
    // A base with a post on it, filleted where they meet: the base's top
    // face is inside the union's box, and must still be a mesh line.
    use crate::data::{
        edge_bevels::BooleanBevel,
        node::{NodeInput, NodePatch, Operation},
    };
    let mut project = project(("40", "40", "40"), Boundary::Open, Boundary::Open);
    let stand = project
        .create_node(NodeInput::boolean(
            "stand",
            Operation::Union,
            PEC,
            vec![
                NodeInput::operand("base", cuboid(("10", "10", "5"), ("30", "30", "11"))),
                NodeInput::operand(
                    "post",
                    Shape::Cylinder {
                        start: point("20", "20", "5"),
                        end: point("20", "20", "30"),
                        radius: "3".into(),
                    },
                ),
            ],
        ))
        .unwrap();
    project
        .update_node(
            stand,
            NodePatch {
                bevels: Some(vec![BooleanBevel {
                    between: ["base.z_max".into(), "post.side".into()],
                    fillet: Some("2".into()),
                    chamfer: None,
                }]),
                ..Default::default()
            },
        )
        .unwrap();
    plane_wave(&mut project, "0", "0", "0");
    let setup = project
        .create_setup(SetupInput {
            name: "td".into(),
            setup: full_mesh("fdtd_3d").with("cells_per_wavelength", "10"),
        })
        .unwrap();
    let spec = JobSpec::new(&project, setup, None).unwrap();
    let mesh = crate::jobs::solver::mesh_job(&spec, &Fdtd3d.info(), &super::Rectilinear3d).unwrap();
    let z = real(&mesh.arrays["z"].array.data).to_vec();
    assert!(z.iter().any(|z| (z - 11e-3).abs() < 1e-9), "{z:?}");
}

#[test]
fn a_polygons_sides_along_the_axes_lie_on_mesh_lines() {
    // A mitered bend of a strip 3 mm wide: its inner sides, at x = 23 and
    // y = 13, lie inside its bounds, which alone gave mesh lines before,
    // so the strip's width came out staircased.
    use crate::data::{
        geometry::Axis,
        node::{NodeInput, NodeKind},
        object::Vertex,
    };
    let mut project = project(("40", "40", "40"), Boundary::Open, Boundary::Open);
    let vertex = |x: &str, y: &str, chamfer: Option<&str>| Vertex {
        chamfer: chamfer.map(Into::into),
        ..Vertex::from(Point::new(Some(x.into()), Some(y.into()), None))
    };
    project
        .create_node(NodeInput::new(
            "bend",
            NodeKind::Sheet {
                axis: Axis::Z,
                at: "20".into(),
                material: Some(PEC),
                profile: Shape::Polygon {
                    points: vec![
                        vertex("10", "10", None),
                        vertex("26", "10", Some("3.2")),
                        vertex("26", "30", None),
                        vertex("23", "30", None),
                        vertex("23", "13", None),
                        vertex("10", "13", None),
                    ],
                    holes: Vec::new(),
                },
                thickness: None,
            },
        ))
        .unwrap();
    plane_wave(&mut project, "0", "0", "0");
    let setup = project
        .create_setup(SetupInput {
            name: "td".into(),
            setup: full_mesh("fdtd_3d").with("cells_per_wavelength", "10"),
        })
        .unwrap();
    let spec = JobSpec::new(&project, setup, None).unwrap();
    let mesh = crate::jobs::solver::mesh_job(&spec, &Fdtd3d.info(), &super::Rectilinear3d).unwrap();
    for (axis, at) in [("x", 23e-3), ("y", 13e-3)] {
        let lines = real(&mesh.arrays[axis].array.data).to_vec();
        assert!(
            lines.iter().any(|v| (v - at).abs() < 1e-9),
            "{axis} {at}: {lines:?}"
        );
    }
}

/// The warnings of a short run of an air microstrip 2 mm wide, 1 mm over
/// an electric floor, its port's region `half` mm either side of the
/// strip and up to 6 mm, its strip meshed in 0.1 mm cells.
fn microstrip_port_warnings(half: f64) -> Vec<String> {
    use crate::data::{
        geometry::Axis,
        node::{NodeInput, NodeKind},
    };
    let mut project = project_in(
        ("30", "20", "10"),
        Boundary::Open,
        Boundary::Open,
        ("4", "6"),
    );
    project
        .update_domain(DomainPatch {
            boundaries: Some(Faces {
                x_min: Some(Boundary::Open),
                x_max: Some(Boundary::Open),
                y_min: Some(Boundary::Open),
                y_max: Some(Boundary::Open),
                z_min: Boundary::Electric,
                z_max: Boundary::Open,
            }),
            ..Default::default()
        })
        .unwrap();
    let strip = project
        .create_node(NodeInput::new(
            "strip",
            NodeKind::Sheet {
                axis: Axis::Z,
                at: "1".into(),
                material: Some(PEC),
                profile: Shape::Box {
                    min: Point::new(Some("0".into()), Some("9".into()), None),
                    max: Point::new(Some("30".into()), Some("11".into()), None),
                    bevels: Vec::new(),
                },
                thickness: None,
            },
        ))
        .unwrap();
    let (low, high) = ((10.0 - half).to_string(), (10.0 + half).to_string());
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "port".into(),
            signal: None,
            kind: ExcitationKind::WaveguidePort {
                direction: None,
                face: Face::XMin,
                region: Some(crate::data::excitation::PortRegion::Rectangle(Region {
                    min: Point {
                        anchor: None,
                        x: None,
                        y: Some(low),
                        z: Some("0".into()),
                    },
                    max: Point {
                        anchor: None,
                        x: None,
                        y: Some(high),
                        z: Some("6".into()),
                    },
                })),
                modes: vec![Mode::Eigenmode {
                    voltage: None,
                    current: None,
                    system: None,
                    number: 1,
                }],
                reference_impedance: None,
                reference_plane: None,
            },
        })
        .unwrap();
    let mut setup = full_mesh("fdtd_3d")
        .with("cells_per_wavelength", "20")
        .with_choice("stop", "duration")
        .with("duration", "0.01");
    let mut rule = crate::data::setup::MeshRule::over(vec![strip]);
    rule.step = Some("0.1".to_owned());
    setup.mesh_rules.push(rule);
    run_setup(&mut project, setup).unwrap().warnings
}

/// The S-matrix and notes of an air microstrip 2 mm wide, 1 mm over an
/// electric floor, with an open stub 10 mm long off its middle, ported on
/// both x faces over 40 × 20 mm, its sheets meshed in 0.5 mm cells, run
/// by `solver`; `subgrid` as `Subgrid::subgrid` takes it. With `ground`
/// the floor is a sheet under an open face instead, running out through
/// the PML of the x and y faces.
fn stub_line(solver: &str, subgrid: &str, ground: bool) -> (Vec<f64>, Vec<Complex>, Vec<String>) {
    use crate::data::{
        geometry::Axis,
        node::{NodeInput, NodeKind},
    };
    let mut project = project_in(
        ("30", "60", "30"),
        Boundary::Open,
        Boundary::Open,
        ("2", "12"),
    );
    project
        .update_domain(DomainPatch {
            boundaries: Some(Faces {
                x_min: Some(Boundary::Open),
                x_max: Some(Boundary::Open),
                y_min: Some(Boundary::Open),
                y_max: Some(Boundary::Open),
                z_min: if ground {
                    Boundary::Open
                } else {
                    Boundary::Electric
                },
                z_max: Boundary::Open,
            }),
            ..Default::default()
        })
        .unwrap();
    let mut sheets = Vec::new();
    let floor = [("ground", ("0", "0"), ("30", "60"), "0")];
    for (name, (x0, y0), (x1, y1), at) in [
        ("strip", ("0", "29"), ("30", "31"), "1"),
        ("stub", ("14", "31"), ("16", "41"), "1"),
    ]
    .into_iter()
    .chain(floor.into_iter().filter(|_| ground))
    {
        sheets.push(
            project
                .create_node(NodeInput::new(
                    name,
                    NodeKind::Sheet {
                        axis: Axis::Z,
                        at: at.into(),
                        material: Some(PEC),
                        profile: Shape::Box {
                            min: Point::new(Some(x0.into()), Some(y0.into()), None),
                            max: Point::new(Some(x1.into()), Some(y1.into()), None),
                            bevels: Vec::new(),
                        },
                        thickness: None,
                    },
                ))
                .unwrap(),
        );
    }
    for (name, face) in [("in", Face::XMin), ("out", Face::XMax)] {
        project
            .create_excitation(ExcitationInput {
                placing: Default::default(),
                name: name.into(),
                signal: None,
                kind: ExcitationKind::WaveguidePort {
                    direction: None,
                    face,
                    region: Some(crate::data::excitation::PortRegion::Rectangle(Region {
                        min: Point {
                            anchor: None,
                            x: None,
                            y: Some("10".into()),
                            z: Some("0".into()),
                        },
                        max: Point {
                            anchor: None,
                            x: None,
                            y: Some("50".into()),
                            z: Some("20".into()),
                        },
                    })),
                    modes: vec![Mode::Eigenmode {
                        voltage: None,
                        current: None,
                        system: None,
                        number: 1,
                    }],
                    reference_impedance: None,
                    reference_plane: None,
                },
            })
            .unwrap();
    }
    s_parameters(&mut project);
    let mut setup = full_mesh(solver)
        .with("cells_per_wavelength", "20")
        .subgrid(subgrid)
        .with("subgrid_margin", "2")
        .with_choice("stop", "duration")
        .with("duration", "4");
    if solver == "fdtd_3d" {
        setup = setup.with_choice("subgrid_steps", "shared");
    }
    let mut rule = crate::data::setup::MeshRule::over(sheets);
    rule.step = Some("0.5".to_owned());
    setup.mesh_rules.push(rule);
    let results = match solver {
        "fdtd_3d" => run_setup(&mut project, setup),
        _ => run_on(&mut project, setup, &Fdtd3dGpu),
    }
    .unwrap();
    let (frequencies, _, s) = s_matrix(&results);
    (frequencies, s, results.warnings)
}

#[test]
fn a_subgridded_line_ported_on_its_faces_matches_as_on_the_full_mesh() {
    // On an electric floor; then on a ground sheet that runs out through
    // the x and y faces' PML, the box reaching those faces too.
    for ground in [false, true] {
        // The fine box reaches both ports' faces through the PML and the
        // floor it stands on; its sides cross the x faces' PML.
        let started = std::time::Instant::now();
        let (frequencies, full, _) = stub_line("fdtd_3d", "0", ground);
        let full_time = started.elapsed();
        let started = std::time::Instant::now();
        let (_, sub, notes) = stub_line("fdtd_3d", "3", ground);
        let sub_time = started.elapsed();
        eprintln!("notes: {notes:?}; {sub_time:.1?} against {full_time:.1?}");
        assert!(
            notes.iter().any(|n| n.starts_with("subgridded")),
            "{notes:?}"
        );
        let worst = full
            .iter()
            .zip(&sub)
            .map(|(a, b)| (*a - *b).abs())
            .fold(0.0, f64::max);
        // S21 at its dip, the stub's quarter wave.
        let s21 = |s: &[Complex]| {
            (0..frequencies.len())
                .map(|k| s[4 * k + 2])
                .collect::<Vec<_>>()
        };
        let dip = |s: &[Complex]| {
            let s21 = s21(s);
            let k = (0..s21.len())
                .min_by(|&i, &j| s21[i].abs().total_cmp(&s21[j].abs()))
                .unwrap();
            (frequencies[k], s21[k].abs())
        };
        eprintln!(
            "S apart by up to {worst:.4}; S21 dip full {:?}, subgridded {:?}",
            dip(&full),
            dip(&sub)
        );
        assert!(worst < 0.003, "S apart by {worst}");
    }
}

#[test]
fn the_gpu_steps_a_box_through_the_pml_as_the_cpu_does() {
    if let Err(why) = super::gpu::probe() {
        eprintln!("skipped: {why}");
        return;
    }
    let (_, cpu, _) = stub_line("fdtd_3d", "3", false);
    let (_, gpu, notes) = stub_line("fdtd_3d_gpu", "3", false);
    assert!(
        notes.iter().any(|n| n.starts_with("subgridded")),
        "{notes:?}"
    );
    let worst = cpu
        .iter()
        .zip(&gpu)
        .map(|(a, b)| (*a - *b).abs())
        .fold(0.0, f64::max);
    eprintln!("notes: {notes:?}; the GPU's S apart from the CPU's by up to {worst:.2e}");
    assert!(worst < 2e-3, "S apart by {worst}");
}

#[test]
fn a_port_warns_of_power_by_its_walls_by_their_distance_not_by_its_nodes() {
    // ±8 mm around a strip 2 mm wide leaves the mode's power far from the
    // walls, but the strip's fine cells crowd the plane's nodes there, so
    // a tenth of them reached within 2 mm of the strip; ±2 mm does cut
    // into it.
    let edge = |warnings: &[String]| warnings.iter().any(|w| w.contains("outer tenth"));
    let wide = microstrip_port_warnings(8.0);
    assert!(!edge(&wide), "{wide:?}");
    let narrow = microstrip_port_warnings(2.0);
    assert!(edge(&narrow), "{narrow:?}");
}

/// A dipole of two square conductors, 2 mm across and 36 mm long, fed
/// across a 4 mm gap in the middle of an open box of 160 × 160 × 200 mm.
fn fed_dipole() -> Project {
    let mut project = project_in(
        ("160", "160", "200"),
        Boundary::Open,
        Boundary::Open,
        ("1", "3"),
    );
    for (name, low, high) in [("lower", "62", "98"), ("upper", "102", "138")] {
        project
            .create_object(ObjectInput::new(
                name,
                PEC,
                cuboid(("79", "79", low), ("81", "81", high)),
            ))
            .unwrap();
    }
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "feed".into(),
            signal: None,
            kind: ExcitationKind::DiscretePort {
                position: point("80", "80", "98"),
                end: Some(point("80", "80", "102")),
                modes: vec![Mode::Tem {
                    voltage: None,
                    current: None,
                    polarization: Polarization { angle: "0".into() },
                }],
                impedance: Some("50".into()),
                load: None,
            },
        })
        .unwrap();
    s_parameters(&mut project);
    project
}

fn dipole_run(project: &mut Project, ratio: &str, steps: &str) -> Results<Array> {
    run_setup(
        project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "20")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-50")
            .subgrid(ratio)
            .with("subgrid_margin", "2")
            .with("cells_per_radius", "4")
            .with_choice("subgrid_steps", steps)
            .with_diagnostic("mesh"),
    )
    .unwrap()
}

/// Auto subgridding leaves a model on the full mesh where the fine box and
/// coarse grid would keep most of its points: the fed dipole's box and
/// grid come to 89 % of them.
#[test]
fn auto_subgridding_runs_on_the_full_mesh_where_it_saves_little() {
    let mut project = fed_dipole();
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "20")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-30")
            .with_choice("subgrid", "auto")
            .with("subgrid_ratio", "3")
            .with("subgrid_margin", "2")
            .with("cells_per_radius", "4")
            .with_choice("subgrid_steps", "shared"),
    )
    .unwrap();
    assert!(
        results.warnings.iter().any(|w| w
            .starts_with("not subgridded: a fine box and coarse grid of")
            && w.contains("would save too little")),
        "{:?}",
        results.warnings
    );
}

/// Conducting spheres (center in mm, radius) beside the fed dipole's feed,
/// subgridded at ratio 3 with each of `steps` and the run's notes holding
/// `note`, against the fully fine grid: the largest change of S11 through
/// the boxes with each, the spheres' own effect, and the change leaving
/// them out. The fully fine grid's lines through the spheres
/// change the dipole's cells too, so that effect is the spheres' against
/// invisible ones (ε 1.0001) with the same lines.
fn spheres_beside_the_dipole(
    spheres: &[([&str; 3], &str)],
    steps: &[&str],
    note: &str,
) -> (Vec<f64>, f64, f64) {
    let with = |kind: Option<&str>| {
        let mut project = fed_dipole();
        if let Some(epsilon_r) = kind {
            let id = match epsilon_r {
                "pec" => PEC,
                _ => material(&mut project, epsilon_r, "0"),
            };
            for (k, ([x, y, z], radius)) in spheres.iter().enumerate() {
                project
                    .create_object(ObjectInput::new(
                        &format!("sphere {k}"),
                        id,
                        Shape::Sphere {
                            center: point(x, y, z),
                            radius: (*radius).into(),
                        },
                    ))
                    .unwrap();
            }
        }
        project
    };
    let s = |results: &Results<Array>| s_matrix(results).2;
    let gap = |a: &[Complex], b: &[Complex]| {
        a.iter()
            .zip(b)
            .map(|(a, b)| (*a - *b).abs())
            .fold(0.0, f64::max)
    };
    let fine = s(&dipole_run(&mut with(Some("pec")), "0", "shared"));
    let ghost = s(&dipole_run(&mut with(Some("1.0001")), "0", "shared"));
    let bare = s(&dipole_run(&mut with(None), "3", "shared"));
    let size = gap(&fine, &ghost);
    let ignored = gap(&bare, &fine);
    let mut worst = Vec::new();
    for steps in steps {
        let started = std::time::Instant::now();
        let sub = dipole_run(&mut with(Some("pec")), "3", steps);
        eprintln!(
            "{steps} steps, {:.1} s: {:?}",
            started.elapsed().as_secs_f64(),
            sub.warnings
        );
        assert!(
            sub.warnings.iter().any(|w| w.starts_with(note)),
            "{:?}",
            sub.warnings
        );
        worst.push(gap(&s(&sub), &fine));
    }
    eprintln!(
        "the spheres move S11 by up to {size:.4}; boxed off the fully fine grid by {worst:.4?}, \
         left out by {ignored:.4}"
    );
    (worst, size, ignored)
}

/// A small conducting sphere beside the fed dipole's feed asks for cells
/// finer than the grid's over the ratio: it goes to a box of its own, the
/// grid meshed without its lines, and the dipole matches as with the
/// sphere on the fully fine grid, well within the sphere's own effect.
#[test]
fn a_small_sphere_beside_the_dipole_goes_to_a_box_and_scatters_as_fully_fine() {
    let (worst, size, ignored) = spheres_beside_the_dipole(
        &[(["100", "80", "100"], "8")],
        &["shared", "local"],
        "boxed: 1 box ",
    );
    for worst in worst {
        assert!(
            worst < size / 3.0 && worst < ignored / 3.0,
            "{worst} against {size}, {ignored}"
        );
    }
}

/// A smaller sphere just above it asks for cells finer than its box's over
/// the ratio: it goes to a box inside that box, with local steps (shared
/// steps agree, 0.0098 against 0.0097, but take seven times as long).
/// The second level's surface adds its own interpolation, 0.0098 off the
/// fully fine grid against the single box's 0.0073: within half the
/// spheres' effect and a third of leaving them out.
#[test]
fn a_smaller_sphere_beside_it_goes_to_a_box_inside_its_box() {
    let (worst, size, ignored) = spheres_beside_the_dipole(
        &[(["100", "80", "100"], "8"), (["100", "80", "116"], "1.5")],
        &["local"],
        "boxed: 2 boxes in 2 levels ",
    );
    for worst in worst {
        assert!(
            worst < size / 2.0 && worst < ignored / 3.0,
            "{worst} against {size}, {ignored}"
        );
    }
}

/// Automatic padding (an eighth of the wavelength, 18.7 mm here) leaves
/// no room for the fine box's margin and two coarse cells: with
/// subgridding the solver pads automatic faces further, and only those.
#[test]
fn subgridding_grows_automatic_padding_to_fit_the_fine_box() {
    let mesh_of = |ratio: &str, padding: &str, steps: &str| {
        let mut project = Project::new(
            "padded".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "3".into()),
        )
        .unwrap();
        project
            .update_domain(DomainPatch {
                padding: Some(Faces::all(Dimension::Three, padding.to_owned())),
                ..Default::default()
            })
            .unwrap();
        // A short fed dipole, x from −1 to 1 mm, and a sphere beside it.
        for (name, low, high) in [("lower", "-10", "-1"), ("upper", "1", "10")] {
            project
                .create_object(ObjectInput::new(
                    name,
                    PEC,
                    cuboid(("-1", "-1", low), ("1", "1", high)),
                ))
                .unwrap();
        }
        project
            .create_object(ObjectInput::new(
                "sphere",
                PEC,
                Shape::Sphere {
                    center: point("20", "0", "0"),
                    radius: "8".into(),
                },
            ))
            .unwrap();
        project
            .create_excitation(ExcitationInput {
                placing: Default::default(),
                name: "feed".into(),
                signal: None,
                kind: ExcitationKind::DiscretePort {
                    position: point("0", "0", "-1"),
                    end: Some(point("0", "0", "1")),
                    modes: vec![Mode::Tem {
                        voltage: None,
                        current: None,
                        polarization: Polarization { angle: "0".into() },
                    }],
                    impedance: Some("50".into()),
                    load: None,
                },
            })
            .unwrap();
        let setup = project
            .create_setup(SetupInput {
                name: "td".into(),
                setup: full_mesh("fdtd_3d")
                    .with("cells_per_wavelength", "20")
                    .subgrid(ratio)
                    .with("subgrid_margin", "2")
                    .with_choice("subgrid_steps", steps),
            })
            .unwrap();
        let spec = JobSpec::new(&project, setup, None).unwrap();
        crate::jobs::solver::mesh_job(&spec, &Fdtd3d.info(), &super::Rectilinear3d).unwrap()
    };
    let start = |mesh: &crate::jobs::results::DiagnosticResult<Array>, name: &str| match &mesh
        .values[name]
    {
        crate::jobs::results::DiagnosticValue::Number { value, .. } => *value,
        other => panic!("{other:?}"),
    };
    // Without subgridding, the eighth of the wavelength at 2 GHz.
    let plain = mesh_of("0", "auto", "shared");
    assert!((start(&plain, "extent_x_start") + 1e-3 + 18.737e-3).abs() < 1e-5);
    // With it, the margin, two coarse cells and one more of the
    // background's cell at the highest frequency: (2 + 2·3 + 2) cells; with
    // local steps the box keeps 3 + 3 cells past the model, more than the
    // margin: (6 + 2·3 + 2).
    for (steps, cells) in [("shared", 10.0), ("local", 14.0)] {
        let grown = mesh_of("3", "auto", steps);
        assert!(grown.arrays.contains_key("coarse_x"));
        let cell = 299_792_458.0 / start(&grown, "max_frequency") / 20.0;
        let at = start(&grown, "coarse_extent_x_start");
        assert!(
            (at + 1e-3 + cells * cell).abs() < 1e-6,
            "{steps}: {at} with cells of {cell}"
        );
    }
    // Padding set by hand stays as set, so the model is not subgridded.
    let set = mesh_of("3", "18.737", "shared");
    assert!(!set.arrays.contains_key("coarse_x"));
}

/// The mesh preview shows the coarse grid around the solver's grid and
/// the boxes in it, each with its lines.
#[test]
fn the_mesh_shows_the_coarse_grid_and_the_boxes_in_boxes() {
    let mut project = fed_dipole();
    for (k, (z, radius)) in [("100", "8"), ("116", "1.5")].into_iter().enumerate() {
        project
            .create_object(ObjectInput::new(
                &format!("sphere {k}"),
                PEC,
                Shape::Sphere {
                    center: point("100", "80", z),
                    radius: radius.into(),
                },
            ))
            .unwrap();
    }
    let setup = project
        .create_setup(SetupInput {
            name: "td".into(),
            setup: full_mesh("fdtd_3d")
                .with("cells_per_wavelength", "20")
                .subgrid("3")
                .with("subgrid_margin", "2")
                .with("cells_per_radius", "4")
                .with_choice("subgrid_steps", "shared"),
        })
        .unwrap();
    let spec = JobSpec::new(&project, setup, None).unwrap();
    let mesh = crate::jobs::solver::mesh_job(&spec, &Fdtd3d.info(), &super::Rectilinear3d).unwrap();
    let reals = |name: &str| real(&mesh.arrays[name].array.data).to_vec();
    let (x, coarse) = (reals("x"), reals("coarse_x"));
    assert!(coarse[0] < x[0] && x[x.len() - 1] < coarse[coarse.len() - 1]);
    // Level, then line counts along x, y and z, per box.
    let boxes = reals("boxes");
    assert_eq!(boxes.len(), 8, "{boxes:?}");
    assert_eq!((boxes[0], boxes[4]), (1.0, 2.0));
    let box_x = reals("box_x");
    assert_eq!(box_x.len() as f64, boxes[1] + boxes[5]);
    // The inner box lies in the outer one, the outer in the solver's grid.
    let outer = (box_x[0], box_x[boxes[1] as usize - 1]);
    let inner = (box_x[boxes[1] as usize], box_x[box_x.len() - 1]);
    assert!(x[0] < outer.0 && outer.1 < x[x.len() - 1]);
    assert!(
        outer.0 <= inner.0 && inner.1 <= outer.1,
        "{outer:?} {inner:?}"
    );
    // The GPU solver builds no boxes, so its setup's mesh shows none: the
    // coarse grid and the fine box only.
    let setup = project
        .create_setup(SetupInput {
            name: "gpu".into(),
            setup: full_mesh("fdtd_3d_gpu")
                .with("cells_per_wavelength", "20")
                .subgrid("3")
                .with("subgrid_margin", "2")
                .with("cells_per_radius", "4"),
        })
        .unwrap();
    let spec = JobSpec::new(&project, setup, None).unwrap();
    let mesh =
        crate::jobs::solver::mesh_job(&spec, &Fdtd3dGpu.info(), &super::Rectilinear3d).unwrap();
    assert!(mesh.arrays.contains_key("coarse_x"));
    assert!(!mesh.arrays.contains_key("boxes"));
}

#[test]
fn a_subgridded_dipole_matches_as_on_the_fully_fine_grid() {
    let mut project = fed_dipole();
    let started = std::time::Instant::now();
    let fine = dipole_run(&mut project, "0", "shared");
    let fine_time = started.elapsed();
    let started = std::time::Instant::now();
    let sub = dipole_run(&mut project, "3", "shared");
    let sub_time = started.elapsed();
    eprintln!(
        "notes: {:?}; fully fine cells {}",
        sub.warnings,
        mesh_number(&fine, "nodes")
    );
    assert!(sub.warnings.iter().any(|w| w.starts_with("subgridded")));
    let ((frequencies, _, a), (_, _, b)) = (s_matrix(&fine), s_matrix(&sub));
    let worst = a
        .iter()
        .zip(&b)
        .map(|(a, b)| (*a - *b).abs())
        .fold(0.0, f64::max);
    let dip = |s: &[Complex]| {
        let k = (0..s.len())
            .min_by(|&i, &j| s[i].abs().total_cmp(&s[j].abs()))
            .unwrap();
        (frequencies[k], s[k].abs())
    };
    eprintln!(
        "S11 apart by up to {worst:.4}; dip fully fine {:?}, subgridded {:?}; {:.1} s against {:.1} s",
        dip(&a),
        dip(&b),
        fine_time.as_secs_f64(),
        sub_time.as_secs_f64()
    );
    assert!(worst < 0.05, "S11 apart by up to {worst}");
}

/// A dielectric block beside the fed dipole that the fine box's surface
/// cuts, lossless and lossy, scatters as on the fully fine grid (the
/// material traverse test of Bekmambetova, Zhang and Triverio, 2018).
#[test]
fn a_dielectric_across_the_boxs_surface_scatters_as_on_the_fully_fine_grid() {
    for sigma in ["0", "0.05"] {
        let mut project = fed_dipole();
        let block = material(&mut project, "3", sigma);
        project
            .create_object(ObjectInput::new(
                "block",
                block,
                cuboid(("84", "60", "70"), ("130", "100", "130")),
            ))
            .unwrap();
        let fine = dipole_run(&mut project, "0", "shared");
        for steps in ["shared", "local"] {
            let sub = dipole_run(&mut project, "3", steps);
            assert!(
                sub.warnings.iter().any(|w| w.starts_with("subgridded")),
                "{:?}",
                sub.warnings
            );
            let ((_, _, a), (_, _, b)) = (s_matrix(&fine), s_matrix(&sub));
            let worst = a
                .iter()
                .zip(&b)
                .map(|(a, b)| (*a - *b).abs())
                .fold(0.0, f64::max);
            eprintln!(
                "σ {sigma}, {steps}: S11 apart by up to {worst:.4}; {:?}",
                sub.warnings
            );
            assert!(
                worst < 0.02,
                "σ {sigma}, {steps}: S11 apart by up to {worst}"
            );
        }
    }
}

/// A plane wave's and a far field's boxes inside the fine box: a
/// conducting sphere in a wide domain backscatters as the Mie series and
/// the fully fine run say, and the fed dipole radiates as on the fully fine
/// grid.
#[test]
fn a_subgridded_sphere_and_dipole_scatter_and_radiate_as_on_the_fully_fine_grid() {
    let mut project = project(("90", "90", "90"), Boundary::Open, Boundary::Open);
    project
        .create_object(ObjectInput::new(
            "sphere",
            PEC,
            Shape::Sphere {
                center: point("45", "45", "45"),
                radius: "7".into(),
            },
        ))
        .unwrap();
    plane_wave(&mut project, "0", "0", "0");
    far_field(&mut project, "6", "10");
    let sphere = |project: &mut Project, ratio: &str| {
        run_setup(
            project,
            full_mesh("fdtd_3d")
                .with("cells_per_wavelength", "25")
                .with_choice("stop", "energy_decay")
                .with("level_db", "-60")
                .subgrid(ratio),
        )
        .unwrap()
    };
    let back = |results: &Results<Array>| {
        let far = far_of(results);
        let rcs = real(&far.rcs.as_ref().expect("an RCS").data);
        rcs[rcs.len() - far.phi.shape[0]]
    };
    // The backscattered E's phase: the wave's timing is the domain's, not
    // the fine box's.
    let phase = |results: &Results<Array>| {
        let far = far_of(results);
        let e = complex(&far.e_theta.data);
        let e = e[e.len() - far.phi.shape[0]];
        e.im.atan2(e.re)
    };
    let fine = sphere(&mut project, "0");
    let sub = sphere(&mut project, "3");
    assert!(
        sub.warnings.iter().any(|w| w.starts_with("subgridded")),
        "{:?}",
        sub.warnings
    );
    let turn = (phase(&sub) - phase(&fine) + PI).rem_euclid(2.0 * PI) - PI;
    eprintln!("backscattered E's phase subgridded against fully fine: {turn:.4} rad");
    assert!(turn.abs() < 0.03, "{turn} rad");
    let expected = mie_backscatter(2.0 * PI * 6e9 / C_0, 7e-3);
    let (fine, sub_back) = (back(&fine), back(&sub));
    eprintln!(
        "backscatter fully fine {fine:.4e}, subgridded {sub_back:.4e}, the Mie series {expected:.4e} m²; {:?}",
        sub.warnings
    );
    assert!(
        (sub_back / expected - 1.0).abs() < 0.1,
        "{sub_back} vs {expected}"
    );
    assert!((sub_back / fine - 1.0).abs() < 0.03, "{sub_back} vs {fine}");
    if super::gpu::probe().is_ok() {
        let gpu = run_on(
            &mut project,
            full_mesh("fdtd_3d_gpu")
                .with("cells_per_wavelength", "25")
                .with_choice("stop", "energy_decay")
                .with("level_db", "-60")
                .subgrid("3"),
            &Fdtd3dGpu,
        )
        .unwrap();
        assert!(gpu.warnings.iter().any(|w| w.starts_with("subgridded")));
        let gpu = back(&gpu);
        eprintln!("on the GPU {gpu:.4e} m²");
        // The coupling sums in f32 too.
        assert!(
            (gpu / sub_back - 1.0).abs() < 3e-3,
            "the GPU's {gpu} vs {sub_back}"
        );
    }

    let mut project = fed_dipole();
    far_field(&mut project, "1.6", "10");
    let peak = |results: &Results<Array>| {
        real(&far_of(results).directivity.data)
            .iter()
            .copied()
            .fold(0.0, f64::max)
    };
    let fine = dipole_run(&mut project, "0", "shared");
    for steps in ["shared", "local"] {
        let sub = dipole_run(&mut project, "3", steps);
        let (a, b) = (peak(&fine), peak(&sub));
        eprintln!("directivity fully fine {a:.4}, subgridded ({steps}) {b:.4}");
        assert!((b / a - 1.0).abs() < 0.01, "{b} vs {a}");
    }
}

#[test]
fn subgridding_leaves_what_the_coarse_grid_does_not_carry_on_the_full_mesh() {
    let mut project = fed_dipole();
    project
        .create_output(OutputInput {
            placing: Default::default(),
            name: "balance".into(),
            kind: OutputKind::EnergyBalance {},
        })
        .unwrap();
    let results = run_setup(
        &mut project,
        full_mesh("fdtd_3d")
            .with("cells_per_wavelength", "12")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-20")
            .subgrid("3"),
    )
    .expect("an energy balance runs on the full mesh");
    assert!(
        results
            .warnings
            .iter()
            .any(|w| w == "not subgridded: subgridding does not take energy balances yet"),
        "{:?}",
        results.warnings
    );
}

#[test]
fn a_subgridded_dipole_runs_on_the_gpu_as_on_the_cpu() {
    if let Err(why) = super::gpu::probe() {
        eprintln!("skipped: {why}");
        return;
    }
    let mut project = fed_dipole();
    let setup = |id: &str| {
        full_mesh(id)
            .with("cells_per_wavelength", "20")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-50")
            .subgrid("3")
    };
    let cpu = run_on(
        &mut project,
        setup("fdtd_3d").with_choice("subgrid_steps", "shared"),
        &Fdtd3d,
    )
    .unwrap();
    let gpu = run_on(&mut project, setup("fdtd_3d_gpu"), &Fdtd3dGpu).unwrap();
    assert!(gpu.warnings.iter().any(|w| w.starts_with("subgridded")));
    let ((_, _, a), (_, _, b)) = (s_matrix(&cpu), s_matrix(&gpu));
    let worst = a
        .iter()
        .zip(&b)
        .map(|(a, b)| (*a - *b).abs())
        .fold(0.0, f64::max);
    eprintln!("S11 on the GPU off by up to {worst:.2e}");
    assert!(worst < 2e-3, "S11 on the GPU is off by up to {worst}");
}

#[test]
fn a_subgridded_dipole_of_straight_wires_runs_on_the_gpu_as_on_the_cpu() {
    // The fine box holds every wire, so the GPU steps straight wires in it
    // as in a grid of its own; arms tilted by 30°, radius 0.1 mm.
    use odezva_core::data::node::{NodeInput, NodeKind};
    if let Err(why) = super::gpu::probe() {
        eprintln!("skipped: {why}");
        return;
    }
    let mut project = project_in(
        ("160", "160", "200"),
        Boundary::Open,
        Boundary::Open,
        ("1", "3"),
    );
    let (sin, cos) = 30f64.to_radians().sin_cos();
    for (name, from, sign) in [("lower", 98.0, -1.0), ("upper", 102.0, 1.0)] {
        let to = [80.0 + sign * 36.0 * sin, 80.0, from + sign * 36.0 * cos];
        let path = [[80.0, 80.0, from], to]
            .iter()
            .map(|p| point(&p[0].to_string(), &p[1].to_string(), &p[2].to_string()).into())
            .collect();
        project
            .create_node(NodeInput::new(
                name,
                NodeKind::Wire {
                    material: PEC,
                    path,
                    radius: "0.1".into(),
                    straight: true,
                },
            ))
            .unwrap();
    }
    dipole(&mut project, "feed", ("80", "80"), ("98", "102"));
    s_parameters(&mut project);
    let setup = |id: &str| {
        full_mesh(id)
            .with("cells_per_wavelength", "20")
            .with_choice("stop", "energy_decay")
            .with("level_db", "-50")
            .subgrid("3")
    };
    let cpu = run_on(
        &mut project,
        setup("fdtd_3d").with_choice("subgrid_steps", "shared"),
        &Fdtd3d,
    )
    .unwrap();
    let gpu = run_on(&mut project, setup("fdtd_3d_gpu"), &Fdtd3dGpu).unwrap();
    assert!(gpu.warnings.iter().any(|w| w.starts_with("subgridded")));
    let ((_, _, a), (_, _, b)) = (s_matrix(&cpu), s_matrix(&gpu));
    let worst = a
        .iter()
        .zip(&b)
        .map(|(a, b)| (*a - *b).abs())
        .fold(0.0, f64::max);
    let deepest = a.iter().map(|s| s.abs()).fold(f64::MAX, f64::min);
    eprintln!("S11 on the GPU off by up to {worst:.2e}; its dip {deepest:.3}");
    assert!(
        deepest < 0.7,
        "the dipole does not resonate in the band: {deepest}"
    );
    assert!(worst < 2e-3, "S11 on the GPU is off by up to {worst}");
}

#[test]
fn a_dipole_with_local_time_steps_matches_as_on_the_fully_fine_grid() {
    let mut project = fed_dipole();
    let fine = dipole_run(&mut project, "0", "shared");
    let started = std::time::Instant::now();
    let shared = dipole_run(&mut project, "3", "shared");
    let shared_time = started.elapsed();
    let started = std::time::Instant::now();
    let local = dipole_run(&mut project, "3", "local");
    let local_time = started.elapsed();
    eprintln!("notes: {:?}", local.warnings);
    assert!(
        local
            .warnings
            .iter()
            .any(|w| w.starts_with("local time steps:"))
    );
    let (_, _, a) = s_matrix(&fine);
    let apart = |b: &Results<Array>| {
        let (_, _, b) = s_matrix(b);
        a.iter()
            .zip(&b)
            .map(|(a, b)| (*a - *b).abs())
            .fold(0.0, f64::max)
    };
    let (shared_apart, local_apart) = (apart(&shared), apart(&local));
    eprintln!(
        "S11 against the fully fine grid's: shared steps {shared_apart:.4} in {:.1} s, local \
         {local_apart:.4} in {:.1} s",
        shared_time.as_secs_f64(),
        local_time.as_secs_f64()
    );
    assert!(local_apart < 0.05, "{local_apart}");
}

/// A dipole fed at its middle in a cube of air `size` mm on a side, in a
/// dielectric cube of `epsilon_r` and `cube` mm on a side if given.
fn dipole_in(size: f64, cube: Option<(f64, &str)>) -> Project {
    let s = size.to_string();
    let mut project = project_in((&s, &s, &s), Boundary::Open, Boundary::Open, ("1", "3"));
    let c = size / 2.0;
    let at = |v: f64| format!("{v}");
    if let Some((side, epsilon_r)) = cube {
        let glass = material(&mut project, epsilon_r, "0");
        let h = side / 2.0;
        project
            .create_object(ObjectInput::new(
                "cube",
                glass,
                cuboid(
                    (&at(c - h), &at(c - h), &at(c - h)),
                    (&at(c + h), &at(c + h), &at(c + h)),
                ),
            ))
            .unwrap();
    }
    for (name, low, high) in [("lower", c - 38.0, c - 2.0), ("upper", c + 2.0, c + 38.0)] {
        project
            .create_object(ObjectInput::new(
                name,
                PEC,
                cuboid(
                    (&at(c - 1.0), &at(c - 1.0), &at(low)),
                    (&at(c + 1.0), &at(c + 1.0), &at(high)),
                ),
            ))
            .unwrap();
    }
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "feed".into(),
            signal: None,
            kind: ExcitationKind::DiscretePort {
                position: point(&at(c), &at(c), &at(c - 2.0)),
                end: Some(point(&at(c), &at(c), &at(c + 2.0))),
                modes: vec![Mode::Tem {
                    voltage: None,
                    current: None,
                    polarization: Polarization { angle: "0".into() },
                }],
                impedance: Some("50".into()),
                load: None,
            },
        })
        .unwrap();
    s_parameters(&mut project);
    project
}

#[test]
#[ignore = "a benchmark: cargo test --release -p odezva-solvers-3d local_steps_speed -- --ignored --nocapture"]
fn local_steps_speed() {
    type Case = (&'static str, f64, Option<(f64, &'static str)>, &'static str);
    let cases: [Case; 4] = [
        ("dipole, 400 mm of air", 400.0, None, "4"),
        (
            "dipole in a 40 mm cube of ε 6, 400 mm of air",
            400.0,
            Some((40.0, "6")),
            "4",
        ),
        (
            "dipole in a 40 mm cube of ε 6, 400 mm of air",
            400.0,
            Some((40.0, "6")),
            "5",
        ),
        (
            "dipole in a 40 mm cube of ε 6, 600 mm of air",
            600.0,
            Some((40.0, "6")),
            "5",
        ),
    ];
    for (name, size, cube, ratio) in cases {
        let mut project = dipole_in(size, cube);
        let timed = |project: &mut Project, ratio: &str, steps: &str| {
            let started = std::time::Instant::now();
            let results = dipole_run(project, ratio, steps);
            (results, started.elapsed().as_secs_f64())
        };
        let (fine, fine_time) = timed(&mut project, "0", "shared");
        let (shared, shared_time) = timed(&mut project, ratio, "shared");
        let (local, local_time) = timed(&mut project, ratio, "local");
        let (_, _, a) = s_matrix(&fine);
        let apart = |b: &Results<Array>| {
            let (_, _, b) = s_matrix(b);
            a.iter()
                .zip(&b)
                .map(|(a, b)| (*a - *b).abs())
                .fold(0.0, f64::max)
        };
        let note = |r: &Results<Array>, start: &str| {
            r.warnings
                .iter()
                .find(|w| w.starts_with(start))
                .cloned()
                .unwrap_or_default()
        };
        eprintln!(
            "{name}, ratio {ratio}: fully fine {fine_time:.1} s ({} nodes); shared {shared_time:.1} s, \
             S11 apart {:.4}; local {local_time:.1} s, apart {:.4}\n  {}\n  {}",
            mesh_number(&fine, "nodes"),
            apart(&shared),
            apart(&local),
            note(&shared, "subgridded"),
            note(&local, "local time steps")
        );
    }
}

/// A ferrite of ε_r `epsilon_r`, biased along `bias`, with f₀ and f_m in
/// GHz and Gilbert damping `alpha`.
fn ferrite(
    epsilon_r: &str,
    bias: [&str; 3],
    f0: &str,
    fm: &str,
    alpha: &str,
) -> NormalMaterial<String> {
    NormalMaterial {
        ferrite: Some(crate::data::material::Ferrite {
            bias: crate::data::material::BiasDirection {
                x: bias[0].into(),
                y: bias[1].into(),
                z: bias[2].into(),
            },
            larmor_frequency: f0.into(),
            magnetization_frequency: fm.into(),
            damping: Some(alpha.into()),
        }),
        ..normal(epsilon_r)
    }
}

/// The field of [`slab_field`] for a slab of permittivity `eps` and
/// permeability `mu`.
fn magnetic_slab_field(
    frequency: f64,
    eps: Complex,
    mu: Complex,
    z1: f64,
    z2: f64,
    z: f64,
) -> Complex {
    let sqrt = |z: Complex| Complex::cis(z.arg() / 2.0) * z.abs().sqrt();
    let one = Complex::new(1.0, 0.0);
    let k = 2.0 * PI * frequency / C_0;
    let eta = sqrt(mu / eps);
    let index = sqrt(eps * mu);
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

/// The 0.5 mm periodic cell, a few cells across, with a 10 mm slab of
/// `slab` from 40 to 50 mm, E along x, 8–12 GHz, and monitors along the
/// middle at 9, 10 and 11 GHz.
fn ferrite_cell(slab: NormalMaterial<String>) -> Project {
    let mut project = project_in(
        ("0.5", "0.5", "100"),
        Boundary::Periodic,
        Boundary::Open,
        ("8", "12"),
    );
    let slab = named(&mut project, "ferrite", slab);
    project
        .create_object(ObjectInput::new(
            "slab",
            slab,
            cuboid(("0", "0", "40"), ("0.5", "0.5", "50")),
        ))
        .unwrap();
    plane_wave(&mut project, "0", "0", "0");
    for frequency in ["9", "10", "11"] {
        line_monitor(&mut project, frequency, "0.25", "100");
    }
    project
}

/// The Polder permeabilities of f₀ 2.8 and f_m 4.9 GHz at `frequency`:
/// the two circular polarizations', e = x ∓ jy about the bias, and μ, κ.
fn polder(frequency: f64, alpha: f64) -> ([Complex; 2], Complex, Complex) {
    let w = 2.0 * PI * frequency;
    let (w0, wm) = (2.0 * PI * 2.8e9, 2.0 * PI * 4.9e9);
    let omega = Complex::new(w0, w * alpha);
    let one = Complex::new(1.0, 0.0);
    let circular =
        [-w, w].map(|sign| one + Complex::new(wm, 0.0) / (omega + Complex::new(sign, 0.0)));
    let d = omega * omega - Complex::new(w * w, 0.0);
    (
        circular,
        one + Complex::new(wm, 0.0) * omega / d,
        Complex::new(w * wm, 0.0) / d,
    )
}

#[test]
fn a_ferrite_slab_biased_along_the_wave_turns_it_as_the_polder_tensor_says() {
    // Undamped, the ferrite's own precession would ring on and keep the
    // run from its stop.
    for (bias, alpha) in [("1", "0.05"), ("-1", "0.05")] {
        let mut project = ferrite_cell(ferrite("14", ["0", "0", bias], "2.8", "4.9", alpha));
        let results = run(&mut project, "40");
        for (index, frequency) in [9e9, 10e9, 11e9].into_iter().enumerate() {
            let ([mut plus, mut minus], _, _) = polder(frequency, alpha.parse().unwrap());
            if bias == "-1" {
                std::mem::swap(&mut plus, &mut minus);
            }
            let eps = Complex::new(14.0, 0.0);
            let field = |mu, z| magnetic_slab_field(frequency, eps, mu, 40e-3, 50e-3, z);
            // e = x ∓ jy are the two circular polarizations: Ex = (a + b) / 2,
            // Ey = −j (a − b) / 2.
            let mut worst: f64 = 0.0;
            let (ex, ey) = (along_z(&results, index, 0), along_z(&results, index, 1));
            for ((z, x), (_, y)) in ex.into_iter().zip(ey) {
                if (40e-3..=50e-3).contains(&z) {
                    continue;
                }
                let (a, b) = (field(plus, z), field(minus, z));
                worst = worst
                    .max((x - (a + b) * 0.5).abs())
                    .max((y - Complex::new(0.0, -0.5) * (a - b)).abs());
            }
            eprintln!("bias {bias}, α {alpha}, {frequency} Hz: off by {worst:.4}");
            // What is left is the mesh's: about 0.02 at 40 cells per
            // wavelength, which 60 cells nearly halve.
            assert!(
                worst < 0.03,
                "bias {bias}, α {alpha} at {frequency} Hz: off by {worst}"
            );
        }
    }
}

#[test]
fn a_ferrite_slab_biased_across_the_wave_has_the_extraordinary_permeability() {
    // The bias along x: E along x has h along y, across it; E along y has
    // h along x, along it.
    for (psi, component) in [("0", 0), ("90", 1)] {
        let mut project = project_in(
            ("0.5", "0.5", "100"),
            Boundary::Periodic,
            Boundary::Open,
            ("8", "12"),
        );
        let slab = named(
            &mut project,
            "ferrite",
            ferrite("14", ["1", "0", "0"], "2.8", "4.9", "0.05"),
        );
        project
            .create_object(ObjectInput::new(
                "slab",
                slab,
                cuboid(("0", "0", "40"), ("0.5", "0.5", "50")),
            ))
            .unwrap();
        plane_wave(&mut project, "0", "0", psi);
        for frequency in ["9", "10", "11"] {
            line_monitor(&mut project, frequency, "0.25", "100");
        }
        let results = run(&mut project, "40");
        for (index, frequency) in [9e9, 10e9, 11e9].into_iter().enumerate() {
            let (_, mu, kappa) = polder(frequency, 0.05);
            // E along x has h along y, across the bias: B_z = 0 leaves
            // (μ² − κ²) / μ. E along y has h along x, along it: μ_r.
            let mu = if psi == "0" {
                (mu * mu - kappa * kappa) / mu
            } else {
                Complex::new(1.0, 0.0)
            };
            let worst = along_z(&results, index, component)
                .into_iter()
                .filter(|(z, _)| !(40e-3..=50e-3).contains(z))
                .map(|(z, value)| {
                    let expected = magnetic_slab_field(
                        frequency,
                        Complex::new(14.0, 0.0),
                        mu,
                        40e-3,
                        50e-3,
                        z,
                    );
                    (value - expected).abs()
                })
                .fold(0.0, f64::max);
            eprintln!("ψ {psi}, {frequency} Hz: off by {worst:.4}");
            assert!(worst < 0.03, "ψ {psi} at {frequency} Hz: off by {worst}");
        }
    }
}

#[test]
fn a_ferrite_biased_off_the_axes_stays_stable() {
    let mut project = dipole_in(160.0, None);
    let slab = named(
        &mut project,
        "ferrite",
        ferrite("12", ["1", "2", "3"], "6", "3", "0.02"),
    );
    project
        .create_object(ObjectInput::new(
            "cube",
            slab,
            cuboid(("86", "70", "70"), ("106", "90", "90")),
        ))
        .unwrap();
    let results = dipole_run(&mut project, "0", "shared");
    eprintln!("warnings: {:?}", results.warnings);
    assert!(
        !results
            .warnings
            .iter()
            .any(|w| w.contains("decay") || w.contains("stopped")),
        "{:?}",
        results.warnings
    );
    let (_, _, s) = s_matrix(&results);
    let largest = s.iter().map(|s| s.abs()).fold(0.0, f64::max);
    assert!(
        largest.is_finite() && largest < 1.0 + 1e-3,
        "|S11| reaches {largest}"
    );
}

/// A 10 × 10 mm periodic cell 30 mm long, 10–28 GHz, with a TEM port of
/// both polarizations on each end, and a 6 × 4 mm PEC patch across its
/// middle or none.
fn periodic_tem_cell(patch: bool) -> Project {
    let mut project = project_in(
        ("10", "10", "30"),
        Boundary::Periodic,
        Boundary::Open,
        ("10", "28"),
    );
    if patch {
        project
            .create_object(ObjectInput::new(
                "patch",
                PEC,
                cuboid(("2", "3", "15"), ("8", "7", "15.1")),
            ))
            .unwrap();
    }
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
                    modes: ["0", "90"]
                        .map(|angle| Mode::Tem {
                            voltage: None,
                            current: None,
                            polarization: Polarization {
                                angle: angle.into(),
                            },
                        })
                        .to_vec(),
                    reference_impedance: None,
                    reference_plane: None,
                },
            })
            .unwrap();
    }
    s_parameters(&mut project);
    project
}

#[test]
fn a_periodic_cell_finds_its_tem_pair_at_any_mesh() {
    // The mode solver retries in a larger space when an attempt has not
    // converged. Its last retry, whose QR gave up, once replaced the TEM
    // pair the earlier ones had found (the empty cell at 25 cells per
    // wavelength), and the retry kept by its residual alone returned far
    // pairs that had converged (the patch's mesh at 30): either way the
    // port refused to run.
    let mut empty = periodic_tem_cell(false);
    let results = port_run(&mut empty, "25");
    let (frequencies, n, s) = s_matrix(&results);
    assert_eq!(n, 4);
    let mut worst: f64 = 0.0;
    for k in 0..frequencies.len() {
        let at = |i: usize, j: usize| s[(k * n + i) * n + j].abs();
        worst = worst
            .max((at(2, 0) - 1.0).abs())
            .max((at(3, 1) - 1.0).abs())
            .max(at(3, 0))
            .max(at(0, 0));
    }
    eprintln!("the empty cell off by up to {worst:.2e}");
    assert!(worst < 0.01, "the empty cell off by up to {worst}");
    let mut patch = periodic_tem_cell(true);
    let results = port_run(&mut patch, "30");
    let (frequencies, n, s) = s_matrix(&results);
    let mut lost: f64 = 0.0;
    for k in 0..frequencies.len() {
        let power: f64 = (0..n).map(|i| s[(k * n + i) * n].abs().powi(2)).sum();
        lost = lost.max((power - 1.0).abs());
    }
    eprintln!("the patch's power off by up to {lost:.2e}");
    assert!(lost < 0.01, "the patch's power off by up to {lost}");
}

#[test]
fn a_binding_larger_than_the_gpu_takes_fails_the_run_with_its_name() {
    // A lossy substrate's general points once took 569 MB in one binding
    // against the GPU's 512 MiB, and wgpu aborted the solver process.
    let most = 512 << 20;
    assert!(super::gpu::bindings_fit(&[("table", 1 << 20), ("walls", most)], most, "GPU").is_ok());
    let error = super::gpu::bindings_fit(
        &[("table", 1 << 20), ("general points", 569_109_888)],
        most,
        "RTX",
    )
    .unwrap_err();
    assert!(
        error.contains("general points") && error.contains("542 MB") && error.contains("512 MB"),
        "{error}"
    );
}

/// The late growth of a coaxial line whose conductors run out through its
/// open ends, driven by a radial current, over 100 ns on `solver`: the
/// probe's peak over its last quarter against its second.
fn open_coax(solver: &dyn Solver, id: &str) -> f64 {
    let mut project = guide(("24", "24", "30"), ("2", "6"));
    project
        .create_object(ObjectInput::new(
            "outer",
            PEC,
            cuboid(("0", "0", "0"), ("24", "24", "30")),
        ))
        .unwrap();
    let cylinder = |radius: &str| Shape::Cylinder {
        start: point("12", "12", "0"),
        end: point("12", "12", "30"),
        radius: radius.into(),
    };
    project
        .create_object(ObjectInput::new("air", VACUUM, cylinder("10")))
        .unwrap();
    project
        .create_object(ObjectInput::new("inner", PEC, cylinder("3")))
        .unwrap();
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "drive".into(),
            signal: None,
            kind: ExcitationKind::CurrentSource {
                position: point("15", "12", "13"),
                end: Some(point("22", "12", "13")),
                polarization: Polarization { angle: "0".into() },
                pitch: "1".into(),
                current: "0.01".into(),
            },
        })
        .unwrap();
    probe(&mut project, Component::X, ("17", "12", "20"));
    let setup = full_mesh(id)
        .with("cells_per_wavelength", "20")
        .with("pml_cells", "12")
        .with("frequency_points", "11")
        .with_choice("stop", "energy_decay")
        .with("level_db", "-300")
        .with_choice("time_limit", "set")
        .with("max_time", "100");
    let results = run_on(&mut project, setup, solver).unwrap();
    let (_, _, values) = signal(&results, 0);
    let n = values.len();
    let peak =
        |range: std::ops::Range<usize>| values[range].iter().fold(0.0_f64, |m, v| m.max(v.abs()));
    peak(3 * n / 4..n) / peak(n / 4..n / 2)
}

#[test]
fn conformal_walls_into_the_pml_stay_stable() {
    // An edge on the PML's face that a conductor cuts bounds faces on both
    // sides: the conformal one outside weighed it by its open length, the
    // staircase one inside whole, so the update was lopsided there and
    // grew tenfold every 12 ns, 2·10⁴ times over the run's second half.
    let growth = open_coax(&Fdtd3d, "fdtd_3d");
    eprintln!("CPU growth: {growth:.3e}");
    assert!(growth < 1.0, "grew {growth} times on the CPU");
    if let Err(why) = super::gpu::probe() {
        eprintln!("skipped: {why}");
        return;
    }
    let growth = open_coax(&Fdtd3dGpu, "fdtd_3d_gpu");
    eprintln!("GPU growth: {growth:.3e}");
    assert!(growth < 1.0, "grew {growth} times on the GPU");
}

#[test]
fn conformal_walls_converge_at_second_order() {
    // A circular guide's TE11, whose H_z meets the wall as a Neumann
    // condition, from the port's mode solver. A floor on cut faces' areas
    // kept the step but made the walls first order: −0.87, −0.37, −0.25 %
    // at 15, 30, 60 cells per wavelength. Faces that borrow area from
    // their neighbors instead converge at second order.
    let mut project = guide(("26", "26", "30"), ("8", "10"));
    project
        .create_object(ObjectInput::new(
            "block",
            PEC,
            cuboid(("0", "0", "0"), ("26", "26", "30")),
        ))
        .unwrap();
    project
        .create_object(ObjectInput::new(
            "bore",
            VACUUM,
            Shape::Cylinder {
                start: point("13", "13", "0"),
                end: point("13", "13", "30"),
                radius: "12".into(),
            },
        ))
        .unwrap();
    eigen_port(&mut project, "in", Face::ZMin, &[1]);
    // c j'₁₁ / (2π r), j'₁₁ = 1.841184.
    let analytic = C_0 * 1.841_184 / (2.0 * PI * 12e-3);
    let errors: Vec<f64> = ["15", "30", "60"]
        .iter()
        .map(|cells| {
            let setup = project
                .create_setup(SetupInput {
                    name: format!("td {cells}"),
                    setup: full_mesh("fdtd_3d").with("cells_per_wavelength", cells),
                })
                .unwrap();
            let spec = JobSpec::new(&project, setup, None).unwrap();
            let survey = crate::jobs::solver::port_modes_job(&spec, &Fdtd3d)
                .unwrap()
                .expect("the 3D FDTD solves port modes");
            real(&survey.arrays["0.cutoff"].array.data)[0] / analytic - 1.0
        })
        .collect();
    // Over the whole fourfold range: where the lines fall against the wall
    // moves each error a little, which one doubling alone tells too much.
    let order = (errors[0] / errors[2]).abs().log2() / 2.0;
    eprintln!("TE11 off by {errors:?}, order {order:.2}");
    assert!(order > 1.7, "order {order} from {errors:?}");
    assert!(errors[2].abs() < 3e-4, "{errors:?}");
}

#[test]
fn a_free_wire_along_the_axes_holds_under_a_plane_wave() {
    // A free end's edges across the wire hold half their weight in ε; with
    // their faces' μ left whole, that cell was stiffer than the time step
    // allowed, and this wire diverged at 8.5 ns on its way to −60 dB.
    let along = backscatter_resonance(&[tilted(0.0, 0.0)], false, 0.0, false);
    let straight = backscatter_resonance(&[tilted(0.0, 0.0)], true, 0.0, false);
    eprintln!(
        "backscatter resonance along the axes {:.4} GHz, straight {:.4} GHz",
        along / 1e9,
        straight / 1e9
    );
    assert!(
        (along / straight - 1.0).abs() < 0.025,
        "{along} against {straight}"
    );
}

/// A dipole of two bars along z, centered in a 40 × 40 × 60 mm box, fed
/// by a discrete port across its gap; with an E monitor over the box at
/// 2.5 GHz. Run with `symmetry` set as given, over a fixed time.
fn mirrored_dipole(symmetry: &str, solver: &dyn Solver) -> Results<Array> {
    let mut project = project(("40", "40", "60"), Boundary::Open, Boundary::Open);
    for (name, low, high) in [("lower", "10", "29"), ("upper", "31", "50")] {
        project
            .create_object(ObjectInput::new(
                name,
                PEC,
                cuboid(("19", "19", low), ("21", "21", high)),
            ))
            .unwrap();
    }
    project
        .create_excitation(ExcitationInput {
            placing: Default::default(),
            name: "feed".into(),
            signal: None,
            kind: ExcitationKind::DiscretePort {
                position: point("20", "20", "29"),
                end: Some(point("20", "20", "31")),
                modes: vec![Mode::Tem {
                    voltage: None,
                    current: None,
                    polarization: Polarization { angle: "0".into() },
                }],
                impedance: Some("50".into()),
                load: None,
            },
        })
        .unwrap();
    s_parameters(&mut project);
    region_monitor(&mut project, "2.5", ("0", "0", "0"), ("40", "40", "60"));
    run_on(
        &mut project,
        full_mesh(&solver.info().id)
            .with("cells_per_wavelength", "15")
            .with("frequency_points", "11")
            .with_choice("symmetry", symmetry)
            .with_choice("stop", "duration")
            .with_choice("time_limit", "set")
            .with("max_time", "3"),
        solver,
    )
    .unwrap()
}

#[test]
fn a_dipole_on_two_mirror_planes_steps_a_quarter_of_the_grid_alike() {
    quarter_alike(&Fdtd3d, 1e-9);
    match super::gpu::probe() {
        Ok(_) => quarter_alike(&Fdtd3dGpu, 1e-5),
        Err(error) => eprintln!("GPU part skipped: {error}"),
    }
}

/// The dipole's S11 and monitor stepping a quarter of the grid on
/// `solver` against the whole, within `tolerance` of their largest.
fn quarter_alike(solver: &dyn Solver, tolerance: f64) {
    let started = std::time::Instant::now();
    let whole = mirrored_dipole("off", solver);
    let between = std::time::Instant::now();
    let quarter = mirrored_dipole("auto", solver);
    eprintln!(
        "whole {:.2} s, quarter {:.2} s",
        (between - started).as_secs_f64(),
        between.elapsed().as_secs_f64()
    );
    let note = quarter
        .warnings
        .iter()
        .find(|warning| warning.contains("stepped half the grid"))
        .unwrap_or_else(|| panic!("no mirror note in {:?}", quarter.warnings));
    assert!(
        note.contains("x = 20 mm") && note.contains("y = 20 mm"),
        "{note}"
    );
    assert!(!note.contains("z ="), "{note}");
    let (_, _, s_whole) = s_matrix(&whole);
    let (_, _, s_quarter) = s_matrix(&quarter);
    let worst = s_whole
        .iter()
        .zip(&s_quarter)
        .map(|(a, b)| (*a - *b).abs())
        .fold(0.0, f64::max);
    eprintln!("S11 differs by up to {worst:.2e}");
    assert!(worst < tolerance, "S11 differs by up to {worst}");
    let index = |results: &Results<Array>| {
        results
            .outputs
            .iter()
            .position(|output| matches!(output.data, OutputData::FieldSnapshot(_)))
            .unwrap()
    };
    let (a, b) = (
        nodes(&whole, index(&whole)),
        nodes(&quarter, index(&quarter)),
    );
    assert_eq!(a.len(), b.len());
    let scale = a
        .iter()
        .flat_map(|(_, _, v)| v.iter().map(|v| v.abs()))
        .fold(0.0, f64::max);
    let worst = a
        .iter()
        .zip(&b)
        .flat_map(|(p, q)| (0..3).map(move |k| (p.2[k] - q.2[k]).abs()))
        .fold(0.0, f64::max);
    eprintln!(
        "the monitor differs by up to {:.2e} of its largest",
        worst / scale
    );
    assert!(
        worst < tolerance * scale,
        "the monitor differs by up to {worst} of {scale}"
    );
}

/// A rectangular waveguide 24 × 8 mm, 30 mm long, 12–16 GHz, with a
/// dielectric block in its middle and ports on both ends listing modes 1
/// and 2 (TE10 and TE20). Run with `symmetry` set as given, over a fixed
/// time.
fn mirrored_guide(symmetry: &str, solver: &dyn Solver) -> Results<Array> {
    let mut project = project_in(
        ("24", "8", "30"),
        Boundary::Electric,
        Boundary::Open,
        ("12", "16"),
    );
    let block = material(&mut project, "4", "0");
    project
        .create_object(ObjectInput::new(
            "block",
            block,
            cuboid(("8", "2", "12"), ("16", "6", "18")),
        ))
        .unwrap();
    eigen_port(&mut project, "in", Face::ZMin, &[1, 2]);
    eigen_port(&mut project, "out", Face::ZMax, &[1, 2]);
    s_parameters(&mut project);
    region_monitor(&mut project, "14", ("0", "0", "0"), ("24", "8", "30"));
    run_on(
        &mut project,
        full_mesh(&solver.info().id)
            .with("cells_per_wavelength", "15")
            .with("frequency_points", "11")
            .with("pml_cells", "12")
            .with_choice("symmetry", symmetry)
            .with_choice("stop", "duration")
            .with_choice("time_limit", "set")
            .with("max_time", "3"),
        solver,
    )
    .unwrap()
}

#[test]
fn a_mode_cut_by_mirror_planes_steps_the_part_its_shape_has() {
    guide_alike(&Fdtd3d, 1e-9);
    match super::gpu::probe() {
        Ok(_) => guide_alike(&Fdtd3dGpu, 1e-5),
        Err(error) => eprintln!("GPU part skipped: {error}"),
    }
}

/// The guide's S-matrix and monitors stepping a quarter of the grid per
/// mode on `solver` against the whole, within `tolerance` of their
/// largest, the whole on the same mirrored mesh: TE10 mirrors evenly through x = 12 mm and oddly through
/// y = 4 mm, TE20 oddly through both.
fn guide_alike(solver: &dyn Solver, tolerance: f64) {
    let started = std::time::Instant::now();
    // Each port alone, not as mirror parts of the pair.
    ALONE.set(true);
    WHOLE.set(true);
    let whole = mirrored_guide("auto", solver);
    WHOLE.set(false);
    let between = std::time::Instant::now();
    let quarter = mirrored_guide("auto", solver);
    ALONE.set(false);
    eprintln!(
        "whole {:.2} s, quarters {:.2} s",
        (between - started).as_secs_f64(),
        between.elapsed().as_secs_f64()
    );
    let notes: Vec<_> = quarter
        .warnings
        .iter()
        .filter(|warning| warning.contains("stepped half the grid"))
        .collect();
    eprintln!("{notes:#?}");
    assert_eq!(notes.len(), 4, "{:?}", quarter.warnings);
    let (even, odd) = (
        "x = 12 mm (magnetic wall), y = 4 mm (electric wall)",
        "x = 12 mm (electric wall), y = 4 mm (electric wall)",
    );
    assert_eq!(notes.iter().filter(|note| note.ends_with(even)).count(), 2);
    assert_eq!(notes.iter().filter(|note| note.ends_with(odd)).count(), 2);
    let (_, terminals, s_whole) = s_matrix(&whole);
    let (_, _, s_quarter) = s_matrix(&quarter);
    assert_eq!(terminals, 4);
    let largest = s_whole.iter().map(|s| s.abs()).fold(0.0, f64::max);
    let worst = s_whole
        .iter()
        .zip(&s_quarter)
        .map(|(a, b)| (*a - *b).abs())
        .fold(0.0, f64::max);
    eprintln!(
        "the S-matrix differs by up to {:.2e} of its largest",
        worst / largest
    );
    assert!(
        worst < tolerance * largest,
        "the S-matrix differs by up to {worst}"
    );
    let monitors = |results: &Results<Array>| -> Vec<usize> {
        results
            .outputs
            .iter()
            .enumerate()
            .filter(|(_, output)| matches!(output.data, OutputData::FieldSnapshot(_)))
            .map(|(index, _)| index)
            .collect()
    };
    let (ma, mb) = (monitors(&whole), monitors(&quarter));
    assert_eq!(ma.len(), 4);
    assert_eq!(ma.len(), mb.len());
    for (&i, &j) in ma.iter().zip(&mb) {
        let (a, b) = (nodes(&whole, i), nodes(&quarter, j));
        assert_eq!(a.len(), b.len());
        let scale = a
            .iter()
            .flat_map(|(_, _, v)| v.iter().map(|v| v.abs()))
            .fold(0.0, f64::max);
        let worst = a
            .iter()
            .zip(&b)
            .flat_map(|(p, q)| (0..3).map(move |k| (p.2[k] - q.2[k]).abs()))
            .fold(0.0, f64::max);
        eprintln!(
            "a monitor differs by up to {:.2e} of its largest",
            worst / scale
        );
        assert!(
            worst < tolerance * scale,
            "a monitor differs by up to {worst} of {scale}"
        );
    }
}

#[test]
fn mirrored_waveguide_ports_share_their_mirror_parts() {
    guide_pair_alike(&Fdtd3d, 1e-9);
    match super::gpu::probe() {
        Ok(_) => guide_pair_alike(&Fdtd3dGpu, 1e-5),
        Err(error) => eprintln!("GPU part skipped: {error}"),
    }
}

/// The guide's S-matrix and monitors from mirror parts of its two ends'
/// modes, images through z = 15 mm, on `solver` against each run alone on
/// the same grid, within `tolerance` of their largest.
fn guide_pair_alike(solver: &dyn Solver, tolerance: f64) {
    let started = std::time::Instant::now();
    ALONE.set(true);
    let alone = mirrored_guide("auto", solver);
    ALONE.set(false);
    let between = std::time::Instant::now();
    let parts = mirrored_guide("auto", solver);
    eprintln!(
        "alone {:.2} s, parts {:.2} s",
        (between - started).as_secs_f64(),
        between.elapsed().as_secs_f64()
    );
    let notes: Vec<_> = parts
        .warnings
        .iter()
        .filter(|warning| warning.contains("mirror parts"))
        .collect();
    eprintln!("{notes:#?}");
    assert_eq!(notes.len(), 2, "{:?}", parts.warnings);
    for note in &notes {
        assert!(
            note.contains("2 mirror parts of an eighth") && note.contains("z = 15 mm"),
            "{note}"
        );
    }
    let (_, terminals, s_alone) = s_matrix(&alone);
    let (_, _, s_parts) = s_matrix(&parts);
    assert_eq!(terminals, 4);
    let largest = s_alone.iter().map(|s| s.abs()).fold(0.0, f64::max);
    let worst = s_alone
        .iter()
        .zip(&s_parts)
        .map(|(a, b)| (*a - *b).abs())
        .fold(0.0, f64::max);
    eprintln!(
        "the S-matrix differs by up to {:.2e} of its largest",
        worst / largest
    );
    assert!(
        worst < tolerance * largest,
        "the S-matrix differs by up to {worst}"
    );
    let monitors = |results: &Results<Array>| -> Vec<usize> {
        results
            .outputs
            .iter()
            .enumerate()
            .filter(|(_, output)| matches!(output.data, OutputData::FieldSnapshot(_)))
            .map(|(index, _)| index)
            .collect()
    };
    let (ma, mb) = (monitors(&alone), monitors(&parts));
    assert_eq!(ma.len(), 4);
    assert_eq!(ma.len(), mb.len());
    // The parts' runs come pair by pair: each monitor by its terminal.
    for &i in &ma {
        let terminal = alone.outputs[i].terminal;
        let j = *mb
            .iter()
            .find(|&&j| parts.outputs[j].terminal == terminal)
            .expect("a monitor per terminal");
        let (a, b) = (nodes(&alone, i), nodes(&parts, j));
        assert_eq!(a.len(), b.len());
        let scale = a
            .iter()
            .flat_map(|(_, _, v)| v.iter().map(|v| v.abs()))
            .fold(0.0, f64::max);
        let worst = a
            .iter()
            .zip(&b)
            .flat_map(|(p, q)| (0..3).map(move |k| (p.2[k] - q.2[k]).abs()))
            .fold(0.0, f64::max);
        eprintln!(
            "a monitor differs by up to {:.2e} of its largest",
            worst / scale
        );
        assert!(
            worst < tolerance * scale,
            "a monitor differs by up to {worst} of {scale}"
        );
    }
}

thread_local! {
    /// Whether this thread's runs step mirrored ports alone, not as parts.
    pub(super) static ALONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Whether this thread's runs step the whole grid of a mirrored mesh.
    pub(super) static WHOLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Two dipoles at x = 12 and 28 mm, mirror images through x = 20 mm, over
/// a lossy slab, each driven alone.
fn mirrored_pair(symmetry: &str, solver: &dyn Solver) -> Results<Array> {
    let mut project = project(("40", "40", "60"), Boundary::Open, Boundary::Open);
    let slab = material(&mut project, "4", "0.2");
    project
        .create_object(ObjectInput::new(
            "slab",
            slab,
            cuboid(("4", "4", "2"), ("36", "36", "6")),
        ))
        .unwrap();
    for (x, side) in [("12", "left"), ("28", "right")] {
        let (low, high) = (
            format!("{}", x.parse::<f64>().unwrap() - 1.0),
            format!("{}", x.parse::<f64>().unwrap() + 1.0),
        );
        for (arm, from, to) in [("lower", "10", "29"), ("upper", "31", "50")] {
            project
                .create_object(ObjectInput::new(
                    &format!("{side} {arm}"),
                    PEC,
                    cuboid((&low, "19", from), (&high, "21", to)),
                ))
                .unwrap();
        }
        project
            .create_excitation(ExcitationInput {
                placing: Default::default(),
                name: side.into(),
                signal: None,
                kind: ExcitationKind::DiscretePort {
                    position: point(x, "20", "29"),
                    end: Some(point(x, "20", "31")),
                    modes: vec![Mode::Tem {
                        voltage: None,
                        current: None,
                        polarization: Polarization { angle: "0".into() },
                    }],
                    impedance: Some("50".into()),
                    load: None,
                },
            })
            .unwrap();
    }
    s_parameters(&mut project);
    energy_balance(&mut project);
    region_monitor(&mut project, "2.5", ("0", "0", "25"), ("40", "40", "35"));
    run_on(
        &mut project,
        full_mesh(&solver.info().id)
            .with("cells_per_wavelength", "12")
            .with("frequency_points", "11")
            .with_choice("symmetry", symmetry)
            .with_choice("stop", "duration")
            .with_choice("time_limit", "set")
            .with("max_time", "3"),
        solver,
    )
    .unwrap()
}

#[test]
fn two_mirrored_ports_share_their_mirror_parts() {
    pair_alike(&Fdtd3d, 1e-9);
    match super::gpu::probe() {
        Ok(_) => pair_alike(&Fdtd3dGpu, 1e-5),
        Err(error) => eprintln!("GPU part skipped: {error}"),
    }
}

/// The pair's S-matrix, balances and monitors from two mirror parts on
/// `solver` against the two ports' runs alone on the same grid, within
/// `tolerance` of their largest.
fn pair_alike(solver: &dyn Solver, tolerance: f64) {
    let started = std::time::Instant::now();
    ALONE.set(true);
    let whole = mirrored_pair("auto", solver);
    ALONE.set(false);
    let between = std::time::Instant::now();
    let parts = mirrored_pair("auto", solver);
    eprintln!(
        "alone {:.2} s, parts {:.2} s",
        (between - started).as_secs_f64(),
        between.elapsed().as_secs_f64()
    );
    let note = parts
        .warnings
        .iter()
        .find(|warning| warning.contains("mirror parts"))
        .unwrap_or_else(|| panic!("no parts note in {:?}", parts.warnings));
    assert!(
        note.contains("2 mirror parts of a quarter")
            && note.contains("x = 20 mm")
            && note.contains("y = 20 mm"),
        "{note}"
    );
    let (_, ports, s_whole) = s_matrix(&whole);
    let (_, _, s_parts) = s_matrix(&parts);
    assert_eq!(ports, 2);
    let largest = s_whole.iter().map(|s| s.abs()).fold(0.0, f64::max);
    let worst = s_whole
        .iter()
        .zip(&s_parts)
        .map(|(a, b)| (*a - *b).abs())
        .fold(0.0, f64::max);
    eprintln!(
        "the S-matrix differs by up to {:.2e} of its largest",
        worst / largest
    );
    assert!(
        worst < tolerance * largest,
        "the S-matrix differs by up to {worst}"
    );
    let balances = |results: &Results<Array>| -> Vec<Vec<f64>> {
        results
            .outputs
            .iter()
            .filter_map(|result| match &result.data {
                OutputData::EnergyBalance(balance) => Some(
                    [&balance.incident, &balance.faces, &balance.materials]
                        .into_iter()
                        .chain(balance.elements.as_ref())
                        .flat_map(|table| real(&table.data).to_vec())
                        .collect(),
                ),
                _ => None,
            })
            .collect()
    };
    let (a, b) = (balances(&whole), balances(&parts));
    assert_eq!(a.len(), 2);
    assert_eq!(a.len(), b.len());
    for (a, b) in a.iter().zip(&b) {
        let scale = a.iter().map(|v| v.abs()).fold(0.0, f64::max);
        let worst = a
            .iter()
            .zip(b)
            .map(|(p, q)| (p - q).abs())
            .fold(0.0, f64::max);
        eprintln!(
            "a balance differs by up to {:.2e} of its largest",
            worst / scale
        );
        assert!(
            worst < tolerance.max(1e-6) * scale,
            "a balance differs by up to {worst} of {scale}"
        );
    }
    let monitors = |results: &Results<Array>| -> Vec<usize> {
        results
            .outputs
            .iter()
            .enumerate()
            .filter(|(_, output)| matches!(output.data, OutputData::FieldSnapshot(_)))
            .map(|(index, _)| index)
            .collect()
    };
    let (ma, mb) = (monitors(&whole), monitors(&parts));
    assert_eq!(ma.len(), 2);
    assert_eq!(ma.len(), mb.len());
    for (&i, &j) in ma.iter().zip(&mb) {
        let (a, b) = (nodes(&whole, i), nodes(&parts, j));
        assert_eq!(a.len(), b.len());
        let scale = a
            .iter()
            .flat_map(|(_, _, v)| v.iter().map(|v| v.abs()))
            .fold(0.0, f64::max);
        let worst = a
            .iter()
            .zip(&b)
            .flat_map(|(p, q)| (0..3).map(move |k| (p.2[k] - q.2[k]).abs()))
            .fold(0.0, f64::max);
        eprintln!(
            "a monitor differs by up to {:.2e} of its largest",
            worst / scale
        );
        assert!(
            worst < tolerance * scale,
            "a monitor differs by up to {worst} of {scale}"
        );
    }
}
