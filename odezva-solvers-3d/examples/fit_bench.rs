//! The FIT experiment's benchmark: closed metal boxes holding thin posts,
//! meshed by fine lines through the whole domain and by nested boxes, at
//! several resolutions; each run's cost and its lowest resonances.
//!
//! cargo run --release -p odezva-solvers-3d --example fit_bench [scene] [threads] [local]
//!
//! `local` steps with local time steps, on one thread.

use odezva_solvers_3d::fit::{
    Fill, Mesh, Object, Scene, Shape,
    bench::{Probe, resonances},
    mesh::{MeshSettings, Subgrid},
};

/// Posts of radius 0.25 mm from the floor up to `top`.
fn posts(max: [f64; 3], at: &[[f64; 2]], top: f64) -> Scene {
    Scene {
        min: [0.0; 3],
        max,
        objects: at
            .iter()
            .map(|&center| Object {
                shape: Shape::Cylinder {
                    axis: 2,
                    center,
                    radius: 0.00025,
                    range: (0.0, top),
                },
                fill: Fill::Pec,
            })
            .collect(),
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let only = args.next().unwrap_or_default();
    let threads: usize = args
        .next()
        .and_then(|t| t.parse().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()));
    let local = args.next().as_deref() == Some("local");
    let band = (2e9, 18e9);
    let duration = 30e-9;
    let scenes = [
        // A post 0.5 mm below the lid of a 24 × 16 × 8 mm box: a
        // capacitively loaded cavity.
        (
            "post",
            posts([0.024, 0.016, 0.008], &[[0.012, 0.008]], 0.0075),
        ),
        // Three such posts in a box three times as wide and long.
        (
            "three-posts",
            posts(
                [0.072, 0.048, 0.008],
                &[[0.018, 0.016], [0.036, 0.032], [0.054, 0.016]],
                0.0075,
            ),
        ),
        // A 4 mm stub on the floor of a 48 × 32 × 24 mm box.
        (
            "stub",
            posts([0.048, 0.032, 0.024], &[[0.020, 0.014]], 0.004),
        ),
    ];
    println!("{duration:e} s of ringing, band {band:?} Hz, at most {threads} threads");
    for (name, scene) in &scenes {
        if !only.is_empty() && only != *name {
            continue;
        }
        println!("\n## {name}\n");
        println!(
            "| mesh | cells per feature | active cells | DOFs | Δt (fs) | steps | setup (s) | stepping (s) | threads | substeps | fine DOFs | growth | ns per DOF·step | f₁ | f₂ | f₃ | f₄ (GHz) |"
        );
        println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|");
        for cpf in [2.0, 4.0, 8.0] {
            for (label, subgrid) in [
                ("lines through", None),
                (
                    "boxes ×3",
                    Some(Subgrid {
                        ratio: 3,
                        margin: 2,
                    }),
                ),
                (
                    "boxes ×2",
                    Some(Subgrid {
                        ratio: 2,
                        margin: 2,
                    }),
                ),
            ] {
                let settings = MeshSettings {
                    f_max: band.1,
                    lines_per_wavelength: 15.0,
                    cells_per_feature: cpf,
                    max_grading: 1.5,
                    subgrid,
                };
                // One mesh alone, as `FIT_ONLY="boxes ×3:2"`.
                if std::env::var("FIT_ONLY").is_ok_and(|wanted| wanted != format!("{label}:{cpf}"))
                {
                    continue;
                }
                let mesh = match Mesh::build(scene, &settings) {
                    Ok(mesh) => mesh,
                    Err(error) => {
                        println!("| {label} | {cpf} | {error} |");
                        continue;
                    }
                };
                eprintln!("{name}, {label}, {cpf}: {}", mesh.describe());
                let corner = [scene.max[0] * 0.13, scene.max[1] * 0.17, scene.max[2] * 0.5];
                let other = [scene.max[0] * 0.87, scene.max[1] * 0.81, scene.max[2] * 0.5];
                let outcome = resonances(
                    &mesh,
                    scene,
                    &Probe {
                        axis: 2,
                        point: corner,
                    },
                    &Probe {
                        axis: 2,
                        point: other,
                    },
                    band,
                    duration,
                    threads,
                    local,
                );
                match outcome {
                    Ok(o) => {
                        let f = |k: usize| {
                            o.frequencies
                                .get(k)
                                .map_or("–".to_owned(), |f| format!("{:.4}", f / 1e9))
                        };
                        println!(
                            "| {label} | {cpf} | {} | {} | {:.1} | {} | {:.2} | {:.2} | {} | {} | {} | {:.3} | {:.2} | {} | {} | {} | {} |",
                            o.cells,
                            o.dofs,
                            o.dt * 1e15,
                            o.steps,
                            o.setup.as_secs_f64(),
                            o.stepping.as_secs_f64(),
                            o.threads,
                            o.substeps,
                            o.fine,
                            o.growth,
                            o.stepping.as_secs_f64() * 1e9 / (o.dofs as f64 * o.steps as f64),
                            f(0),
                            f(1),
                            f(2),
                            f(3)
                        );
                    }
                    Err(error) => println!("| {label} | {cpf} | {error} |"),
                }
            }
        }
    }
}
