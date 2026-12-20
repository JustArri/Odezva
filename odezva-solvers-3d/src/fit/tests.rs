use super::{
    C0, Fill, Mesh, Object, Scene, Shape,
    bench::{Probe, nearest, resonances},
};

/// A 24 × 16 × 8 mm box: TM₁₁₀ at 11.27 GHz, TM₂₁₀ at 15.6 GHz.
fn cavity(objects: Vec<Object>) -> Scene {
    Scene {
        min: [0.0; 3],
        max: [0.024, 0.016, 0.008],
        objects,
    }
}

fn tm(m: f64, n: f64) -> f64 {
    C0 / 2.0 * ((m / 0.024f64).powi(2) + (n / 0.016f64).powi(2)).sqrt()
}

fn ring(mesh: &Mesh, scene: &Scene) -> super::bench::Outcome {
    resonances(
        mesh,
        scene,
        &Probe {
            axis: 2,
            point: [0.005, 0.004, 0.004],
        },
        &Probe {
            axis: 2,
            point: [0.017, 0.011, 0.004],
        },
        (6e9, 18e9),
        8e-9,
        4,
        false,
    )
    .unwrap()
}

#[test]
fn an_empty_cavity_rings_at_its_modes() {
    let scene = cavity(Vec::new());
    let outcome = ring(&Mesh::uniform(&scene, 0.001), &scene);
    for wanted in [tm(1.0, 1.0), tm(2.0, 1.0)] {
        let (_, error) = nearest(&outcome.frequencies, wanted);
        assert!(
            error.abs() < 4e-3,
            "{wanted}: {error} in {:?}",
            outcome.frequencies
        );
    }
}

#[test]
fn a_refined_box_leaves_the_modes() {
    let scene = cavity(Vec::new());
    let mut mesh = Mesh::uniform(&scene, 0.001);
    let index = mesh
        .add_box(
            &scene,
            0,
            [0.006, 0.005, 0.002],
            [0.014, 0.011, 0.006],
            [3; 3],
        )
        .unwrap();
    mesh.add_box(
        &scene,
        index,
        [0.009, 0.007, 0.003],
        [0.011, 0.009, 0.005],
        [2, 2, 1],
    )
    .unwrap();
    let uniform = ring(&Mesh::uniform(&scene, 0.001), &scene);
    let refined = ring(&mesh, &scene);
    for wanted in [tm(1.0, 1.0), tm(2.0, 1.0)] {
        let (_, error) = nearest(&refined.frequencies, wanted);
        let (_, reference) = nearest(&uniform.frequencies, wanted);
        assert!(
            error.abs() < 4e-3,
            "{wanted}: {error} in {:?}",
            refined.frequencies
        );
        assert!(
            (error - reference).abs() < 1.5e-3,
            "{error} against {reference}"
        );
    }
}

#[test]
fn boxes_through_materials_and_metal_keep_their_energy() {
    let scene = cavity(vec![
        Object {
            shape: Shape::Box {
                min: [0.004, 0.0, 0.0],
                max: [0.012, 0.009, 0.005],
            },
            fill: Fill::Dielectric {
                eps_r: 6.0,
                sigma: 0.0,
            },
        },
        Object {
            shape: Shape::Cylinder {
                axis: 2,
                center: [0.010, 0.008],
                radius: 0.0007,
                range: (0.0, 0.006),
            },
            fill: Fill::Pec,
        },
    ]);
    let mut mesh = Mesh::uniform(&scene, 0.001);
    mesh.add_box(
        &scene,
        0,
        [0.007, 0.005, 0.0],
        [0.013, 0.011, 0.007],
        [3; 3],
    )
    .unwrap();
    let outcome = resonances(
        &mesh,
        &scene,
        &Probe {
            axis: 2,
            point: [0.005, 0.004, 0.004],
        },
        &Probe {
            axis: 2,
            point: [0.017, 0.011, 0.004],
        },
        (4e9, 18e9),
        40e-9,
        4,
        false,
    )
    .unwrap();
    let (first, last) = outcome.energy;
    assert!(
        (last / first - 1.0).abs() < 1e-7,
        "{first} J after the pulse, {last} J after {} steps",
        outcome.steps
    );
}

#[test]
fn local_time_steps_ring_as_the_whole_step_does() {
    use super::{System, lts::Lts};
    let scene = cavity(vec![Object {
        shape: Shape::Cylinder {
            axis: 2,
            center: [0.010, 0.008],
            radius: 0.0004,
            range: (0.0, 0.006),
        },
        fill: Fill::Pec,
    }]);
    // One box around the post, refining x and y: most voltages coarse.
    let mut mesh = Mesh::uniform(&scene, 0.001);
    mesh.add_box(
        &scene,
        0,
        [0.009, 0.007, 0.0],
        [0.011, 0.009, 0.008],
        [3, 3, 1],
    )
    .unwrap();
    let ring = |local: bool| {
        resonances(
            &mesh,
            &scene,
            &Probe {
                axis: 2,
                point: [0.005, 0.004, 0.004],
            },
            &Probe {
                axis: 2,
                point: [0.017, 0.011, 0.004],
            },
            (6e9, 18e9),
            40e-9,
            4,
            local,
        )
        .unwrap()
    };
    let (whole, local) = (ring(false), ring(true));
    assert!(local.substeps > 1, "{} substeps", local.substeps);
    let system = System::build(&mesh, &scene);
    assert!(
        Lts::new(&system, system.time_step(), 1)
            .unwrap()
            .fine
            .is_empty()
    );
    assert!(local.growth < 1.3, "grew {}", local.growth);
    for &f in whole.frequencies.iter().take(3) {
        let (_, error) = nearest(&local.frequencies, f);
        assert!(
            error.abs() < 1e-3,
            "{f}: {error} in {:?}",
            local.frequencies
        );
    }
}
