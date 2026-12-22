use super::*;
use crate::data::{
    domain::Dimension,
    material::{MaterialInput, MaterialKind, NormalMaterial},
    units::{Interval, Units},
};

/// A project with the frequencies of interest from 1 to 10 GHz.
fn project() -> Project {
    Project::new(
        "response".into(),
        Dimension::One,
        Units::default(),
        Interval::new("1".into(), "10".into()),
    )
    .unwrap()
}

fn normal(epsilon_r: &str, sigma: &str) -> NormalMaterial<String> {
    NormalMaterial {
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
    }
}

fn add(project: &mut Project, material: NormalMaterial<String>) -> MaterialId {
    project
        .create_material(MaterialInput {
            name: "m".into(),
            preview_color: None,
            kind: MaterialKind::Normal(material),
        })
        .unwrap()
}

#[test]
fn a_loss_tangent_meets_its_target_and_follows_its_model() {
    let mut project = project();
    let mut fr4 = normal("4.4", "0");
    fr4.loss_tangent = Some(LossTangent {
        tan_delta: "0.02".into(),
        frequency: "2.5".into(),
    });
    let id = add(&mut project, fr4);
    let response = material_response(&project, id, &ResponseQuery::default()).unwrap();

    assert_eq!(
        response.targets,
        vec![Target {
            property: Property::EpsilonR,
            frequency: 2.5e9,
            real: 4.4,
            tan_delta: 0.02,
        }]
    );
    // Log spaced over a decade, with f₀ added.
    assert_eq!(response.frequencies.len(), POINTS + 1);
    assert!((response.frequencies[0] - 1e9).abs() < 1.0);
    assert!((response.frequencies[1] / response.frequencies[0] - 10f64.powf(0.005)).abs() < 1e-9);
    let at = response
        .frequencies
        .iter()
        .position(|&f| f == 2.5e9)
        .unwrap();
    let run = response.epsilon_r.as_ref().unwrap();
    assert!((run[at].re - 4.4).abs() < 1e-9);
    assert!((-run[at].im / run[at].re - 0.02).abs() < 1e-9);
    let model = response.epsilon_r_model.as_ref().unwrap();
    for (a, b) in run.iter().zip(model) {
        assert!((*a - *b).abs() < 1e-3, "{a:?} against {b:?}");
    }
    assert_eq!(response.mu_r.as_ref().unwrap()[0], Complex::new(1.0, 0.0));
    assert!(response.mu_r_model.is_none());
    assert!(response.warnings.is_empty());
}

#[test]
fn terms_and_conductivity_add_up() {
    let mut project = project();
    let mut material = normal("2", "0.01");
    material.electric_dispersion = vec![
        DispersionTerm::Debye {
            delta: "3".into(),
            relaxation_time: "0.1".into(),
        },
        DispersionTerm::Lorentz {
            delta: "1".into(),
            resonance_frequency: "5".into(),
            damping: "0.5".into(),
        },
    ];
    let id = add(&mut project, material);
    let query = ResponseQuery {
        start: Some(2.0),
        end: Some(4.0),
        points: Some(3),
        spacing: None,
    };
    let response = material_response(&project, id, &query).unwrap();
    assert_eq!(response.frequencies, vec![2e9, 3e9, 4e9]);
    let f = 3e9;
    let expected = Complex::new(2.0, 0.0)
        + Complex::new(3.0, 0.0) / Complex::new(1.0, 2.0 * PI * f * 0.1e-9)
        + Complex::new(25e18, 0.0) / Complex::new(25e18 - f * f, f * 0.5e9)
        + Complex::new(0.0, -0.01 / (2.0 * PI * f * EPSILON_0));
    let found = response.epsilon_r.unwrap()[1];
    assert!(
        (found - expected).abs() < 1e-12 * expected.abs(),
        "{found:?}"
    );
}

#[test]
fn a_varying_property_has_no_response_and_says_why() {
    let mut project = project();
    let id = add(&mut project, normal("2 + $t", "0"));
    let response = material_response(&project, id, &ResponseQuery::default()).unwrap();
    assert!(response.epsilon_r.is_none());
    assert!(response.mu_r.is_some());
    assert_eq!(response.warnings.len(), 1);
    assert!(response.warnings[0].contains("epsilon_r"));
}

#[test]
fn bad_requests_are_refused() {
    let mut project = project();
    let id = add(&mut project, normal("2", "0"));
    let ask = |start, end, points| {
        material_response(
            &project,
            id,
            &ResponseQuery {
                start,
                end,
                points,
                spacing: None,
            },
        )
    };
    assert_eq!(ask(Some(0.0), None, None), Err(ResponseError::Range));
    assert_eq!(ask(Some(5.0), Some(2.0), None), Err(ResponseError::Range));
    assert_eq!(ask(None, None, Some(1)), Err(ResponseError::Points));
    assert_eq!(
        material_response(&project, MaterialId(1), &ResponseQuery::default()),
        Err(ResponseError::Pec)
    );
    assert_eq!(
        material_response(&project, MaterialId(99), &ResponseQuery::default()),
        Err(ResponseError::NotFound(MaterialId(99)))
    );
}

/// ε = 3 + 2/(1 + jωτ), τ = 0.1 ns, from 0.5 to 20 GHz.
fn table() -> DispersionTable {
    use crate::data::material::TablePoint;
    DispersionTable {
        points: (0..40)
            .map(|k| {
                let frequency = 0.5e9 * 40f64.powf(k as f64 / 39.0);
                let value = Complex::new(3.0, 0.0)
                    + Complex::new(2.0, 0.0) / Complex::new(1.0, 2.0 * PI * frequency * 1e-10);
                TablePoint {
                    frequency,
                    real: value.re,
                    loss: -value.im,
                    weight: 1.0,
                }
            })
            .collect(),
        max_order: 4,
        error_limit: 1e-6,
    }
}

#[test]
fn a_dispersion_table_runs_its_fit_and_shows_its_data() {
    let mut project = project();
    let mut measured = normal("1", "0.01");
    measured.dispersion_table = Some(table());
    let id = add(&mut project, measured);
    let response = material_response(&project, id, &ResponseQuery::default()).unwrap();

    assert!(response.warnings.is_empty(), "{:?}", response.warnings);
    let [table] = response.tables.as_slice() else {
        panic!("{:?}", response.tables);
    };
    assert_eq!(table.property, Property::EpsilonR);
    assert_eq!(table.order, Some(1));
    assert!(table.error.unwrap() < 1e-6);
    // σ is added to the data and the fit alike; ε_r gives way to the fit.
    let conduction = |f: f64| Complex::new(0.0, -0.01 / (2.0 * PI * f * EPSILON_0));
    let run = response.epsilon_r.as_ref().unwrap();
    for (&f, value) in response.frequencies.iter().zip(run) {
        let exact = Complex::new(3.0, 0.0)
            + Complex::new(2.0, 0.0) / Complex::new(1.0, 2.0 * PI * f * 1e-10)
            + conduction(f);
        assert!((*value - exact).abs() < 1e-5, "{value:?} against {exact:?}");
    }
    let first = table.frequencies[0];
    assert!((table.values[0].im - (table_value(first) + conduction(first)).im).abs() < 1e-12);
}

fn table_value(frequency: f64) -> Complex {
    Complex::new(3.0, 0.0)
        + Complex::new(2.0, 0.0) / Complex::new(1.0, 2.0 * PI * frequency * 1e-10)
}
