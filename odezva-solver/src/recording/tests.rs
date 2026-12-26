//! The recording through the test solver, whose field is known exactly: the
//! signal traveling along +z at c from the domain's start. Its time-domain
//! and frequency-domain runs must give the same results.

use crate::{
    data::{
        domain::{Dimension, Face},
        excitation::{ExcitationInput, ExcitationKind},
        geometry::Point,
        material::MaterialId,
        object::{ObjectInput, Shape},
        output::{Component, MonitorField, OutputInput, OutputKind, ProbeField, Sampling},
        project::Project,
        setup::{SetupId, SetupInput, SolverSetup},
        units::{Interval, Units},
    },
    jobs::{
        JobSpec,
        results::{Array, Complex, OutputData, Results},
        solver::{RunContext, run_job},
        test_solver::{TestKind, TestSolver},
    },
};
use std::{borrow::Cow, f64::consts::PI};

const C_0: f64 = 299_792_458.0;
const ETA_0: f64 = 376.730_313_668;

/// 0–100 mm, 1–10 GHz, a port at z-min; a time-domain setup (0) and a
/// frequency-domain one (1).
fn project() -> Project {
    let mut project = Project::new(
        "recording".into(),
        Dimension::One,
        Units::default(),
        Interval::new("1".into(), "10".into()),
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
            MaterialId(0),
            Shape::interval("0", "100"),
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
    let outputs = [
        (
            "E",
            OutputKind::FieldProbe {
                field: ProbeField::E,
                component: Component::X,
                position: Point::z("30".into()),
                band: None,
                conversion: None,
            },
        ),
        (
            "H",
            OutputKind::FieldProbe {
                field: ProbeField::H,
                component: Component::Y,
                position: Point::z("30".into()),
                band: None,
                conversion: None,
            },
        ),
        (
            "E at 5 GHz",
            OutputKind::FieldMonitor {
                field: MonitorField::E,
                at: Sampling::Frequency {
                    frequency: "5".into(),
                },
                region: None,
                precision: Default::default(),
            },
        ),
        (
            "S at 5 GHz",
            OutputKind::FieldMonitor {
                field: MonitorField::PowerFlow,
                at: Sampling::Frequency {
                    frequency: "5".into(),
                },
                region: None,
                precision: Default::default(),
            },
        ),
        ("balance", OutputKind::EnergyBalance {}),
    ];
    for (name, kind) in outputs {
        project
            .create_output(OutputInput {
                placing: Default::default(),
                name: name.into(),
                kind,
            })
            .unwrap();
    }
    for (name, solver, points) in [
        ("td", "test_time_domain", "frequency_points"),
        ("fd", "test_frequency_domain", "points"),
    ] {
        project
            .create_setup(SetupInput {
                name: name.into(),
                setup: SolverSetup::new(solver).with(points, "10"),
            })
            .unwrap();
    }
    project
}

fn run(kind: TestKind) -> Results<Array> {
    let setup = match kind {
        TestKind::TimeDomain => SetupId(0),
        TestKind::FrequencyDomain => SetupId(1),
    };
    let spec = JobSpec::new(&project(), setup, None).unwrap();
    run_job(&spec, &TestSolver::new(kind), &mut RunContext::detached()).unwrap()
}

// A packed monitor's values are unpacked and leaked, for a test's
// lifetime, so the helpers can lend them like plain ones.
fn complex(array: &Array) -> &[Complex] {
    match array
        .data
        .complex_values()
        .expect("complex values expected")
    {
        Cow::Borrowed(values) => values,
        Cow::Owned(values) => values.leak(),
    }
}

fn real(array: &Array) -> &[f64] {
    match array.data.real_values().expect("real values expected") {
        Cow::Borrowed(values) => values,
        Cow::Owned(values) => values.leak(),
    }
}

fn close(a: Complex, b: Complex, tolerance: f64) -> bool {
    (a - b).abs() < tolerance
}

/// The probes' spectra over the frequencies, E and H.
fn probe_spectra(results: &Results<Array>) -> (Vec<f64>, Vec<Complex>, Vec<Complex>) {
    let spectrum = |index: usize| match &results.outputs[index].data {
        OutputData::TimeSignal(signal) => signal.spectrum.clone().unwrap(),
        OutputData::Spectrum(spectrum) => spectrum.clone(),
        _ => panic!("a probe result expected"),
    };
    let (e, h) = (spectrum(0), spectrum(1));
    (
        real(&e.frequencies).to_vec(),
        complex(&e.values).to_vec(),
        complex(&h.values).to_vec(),
    )
}

#[test]
fn probe_spectra_are_the_traveling_waves_phasors_in_both_domains() {
    for kind in TestKind::ALL {
        let (frequencies, e, h) = probe_spectra(&run(kind));
        assert_eq!(frequencies.len(), 10);
        for ((&f, &e), &h) in frequencies.iter().zip(&e).zip(&h) {
            let expected = Complex::cis(-2.0 * PI * f * 30e-3 / C_0);
            assert!(close(e, expected, 1e-6), "{kind:?} E at {f} Hz: {e:?}");
            assert!(
                close(h * ETA_0, expected, 1e-6),
                "{kind:?} H at {f} Hz: {h:?}"
            );
        }
    }
}

#[test]
fn frequency_monitors_agree_between_the_domains() {
    let (time, frequency) = (run(TestKind::TimeDomain), run(TestKind::FrequencyDomain));
    for index in [2, 3] {
        let snapshot = |results: &Results<Array>| match &results.outputs[index].data {
            OutputData::FieldSnapshot(snapshot) => snapshot.clone(),
            _ => panic!("a snapshot expected"),
        };
        let (a, b) = (snapshot(&time), snapshot(&frequency));
        assert_eq!(a.frequency, 5e9);
        for (x, y) in [(&a.x, &b.x), (&a.y, &b.y), (&a.z, &b.z)] {
            assert_eq!(x.shape, y.shape);
            for (p, q) in complex(x).iter().zip(complex(y)) {
                assert!(close(*p, *q, 1e-6 * q.abs().max(1e-3)), "{p:?} {q:?}");
            }
        }
    }
    // The power flow of a unit plane wave: ½ |E|²/η along +z.
    let OutputData::FieldSnapshot(power) = &frequency.outputs[3].data else {
        panic!("a snapshot expected");
    };
    // Stored in f32.
    let flow = 0.5 / ETA_0;
    for value in complex(&power.z) {
        assert!(close(*value, Complex::new(flow, 0.0), 1e-7 * flow));
    }
}

#[test]
fn energy_balances_keep_what_nothing_takes_as_residual() {
    for kind in TestKind::ALL {
        let results = run(kind);
        let OutputData::EnergyBalance(balance) = &results.outputs[4].data else {
            panic!("an energy balance expected");
        };
        // The port at z-min takes nothing in the test solver, and nothing
        // is lossy.
        assert_eq!(balance.ports.shape, [1, 10]);
        assert_eq!(balance.faces.shape, [0, 10]);
        assert_eq!(balance.materials.shape, [0, 10]);
        for (incident, residual) in real(&balance.incident).iter().zip(real(&balance.residual)) {
            assert!((incident - 0.5 / ETA_0).abs() < 1e-15);
            assert_eq!(incident, residual);
        }
        assert_eq!(balance.totals.is_some(), kind == TestKind::TimeDomain);
    }
}
