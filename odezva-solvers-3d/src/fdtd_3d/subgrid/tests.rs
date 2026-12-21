use super::*;

const MM: f64 = 1e-3;

/// `cells` even steps from 0 to `length`.
fn line(length: f64, cells: usize) -> Vec<f64> {
    (0..=cells)
        .map(|k| length * k as f64 / cells as f64)
        .collect()
}

/// A metal box of 24 × 16 × 8 mm in 1 mm cells, `refine` times finer.
fn cavity_lines(refine: usize) -> [Vec<f64>; 3] {
    [
        line(24.0 * MM, 24 * refine),
        line(16.0 * MM, 16 * refine),
        line(8.0 * MM, 8 * refine),
    ]
}

/// A block of εr 4 whose faces lie on the fine lines, a third of a coarse
/// cell off the coarse ones: x 9⅔–14⅓, y 6⅓–9⅔, z 3⅓–4⅔ mm.
fn block(at: [f64; 3]) -> f64 {
    let inside = (29.0 / 3.0 * MM..43.0 / 3.0 * MM).contains(&at[0])
        && (19.0 / 3.0 * MM..29.0 / 3.0 * MM).contains(&at[1])
        && (10.0 / 3.0 * MM..14.0 / 3.0 * MM).contains(&at[2]);
    if inside { 4.0 * EPS_0 } else { EPS_0 }
}

/// A uniform grid with the block sampled at its cells' centers.
fn plain(refine: usize) -> Grid {
    let mut grid = Grid::new(cavity_lines(refine), EPS_0);
    for z in 0..grid.cells(2) {
        for y in 0..grid.cells(1) {
            for x in 0..grid.cells(0) {
                let c = [x, y, z];
                let center: [f64; 3] = std::array::from_fn(|axis| {
                    (grid.lines[axis][c[axis]] + grid.lines[axis][c[axis] + 1]) / 2.0
                });
                let i = grid.cell(c);
                grid.eps[i] = block(center);
            }
        }
    }
    grid.set_masses();
    grid
}

/// The coarse cavity with the box over x 8–16, y 5–11, z 2–6 mm refined
/// by 3: the block lies inside it, a coarse cell or more from its faces.
fn subgrid() -> Subgrid {
    let coarse = plain(1);
    Subgrid::new(coarse, [8, 5, 2], [8, 6, 4], [3, 3, 3], block)
}

/// The Courant limit of a grid alone, by its smallest steps.
fn courant(grid: &Grid) -> f64 {
    let sum: f64 = (0..3)
        .map(|axis| {
            let smallest = (0..grid.cells(axis))
                .map(|k| grid.step(axis, k))
                .fold(f64::INFINITY, f64::min);
            1.0 / (smallest * smallest)
        })
        .sum();
    1.0 / (odezva_fdtd::medium::C_0 * sum.sqrt())
}

/// E_z of the lowest mode of the empty box, sin(πx/a) sin(πy/b), on the
/// edges along z of `grid` that are not held.
fn seed(grid: &mut Grid) {
    let (a, b) = (24.0 * MM, 16.0 * MM);
    for z in 0..grid.n[2] {
        for y in 0..grid.n[1] {
            for x in 0..grid.n[0] {
                let p = [x, y, z];
                let i = grid.node(p);
                if grid.inverse_mass[2][i] == 0.0 {
                    continue;
                }
                let (px, py) = (grid.lines[0][x], grid.lines[1][y]);
                let length = grid.step(2, z);
                grid.e[2][i] = (std::f64::consts::PI * px / a).sin()
                    * (std::f64::consts::PI * py / b).sin()
                    * length;
            }
        }
    }
}

/// The strongest frequency of `signal`, sampled every `dt`, between `low`
/// and `high`, Hz, refined by a parabola through the peak.
fn peak(signal: &[f64], dt: f64, low: f64, high: f64) -> f64 {
    let n = signal.len();
    let window: Vec<f64> = (0..n)
        .map(|k| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * k as f64 / (n - 1) as f64).cos())
        .collect();
    let power = |f: f64| {
        let (mut re, mut im) = (0.0, 0.0);
        for (k, (&s, &w)) in signal.iter().zip(&window).enumerate() {
            let phase = 2.0 * std::f64::consts::PI * f * k as f64 * dt;
            re += s * w * phase.cos();
            im -= s * w * phase.sin();
        }
        re * re + im * im
    };
    let step = 2e6;
    let count = ((high - low) / step) as usize;
    let values: Vec<f64> = (0..=count).map(|k| power(low + k as f64 * step)).collect();
    let k = (1..count)
        .max_by(|&i, &j| values[i].total_cmp(&values[j]))
        .expect("a range");
    let (a, b, c) = (values[k - 1], values[k], values[k + 1]);
    let offset = 0.5 * (a - c) / (a - 2.0 * b + c);
    low + (k as f64 + offset) * step
}

/// The cavity's lowest resonance on a plain grid, Hz.
fn resonance_plain(refine: usize, time: f64) -> f64 {
    let mut grid = plain(refine);
    let dt = 0.95 * courant(&grid);
    seed(&mut grid);
    let probe = grid.node([2 * refine, 2 * refine, 4 * refine]);
    let steps = (time / dt) as usize;
    let mut signal = Vec::with_capacity(steps);
    for _ in 0..steps {
        grid.step_b(dt);
        grid.step_e(dt);
        signal.push(grid.e[2][probe]);
    }
    peak(&signal, dt, 5e9, 12e9)
}

#[test]
fn the_coupled_grids_keep_their_energy() {
    let mut grid = subgrid();
    let lambda = grid.largest_eigenvalue(300);
    let dt = 0.95 * 2.0 / (lambda * 1.02).sqrt();
    seed(&mut grid.coarse);
    seed(&mut grid.fine);
    grid.interpolate();
    let mut energies = Vec::new();
    for _ in 0..20_000 {
        grid.step(dt);
        energies.push(grid.energy());
    }
    let mean = |range: std::ops::Range<usize>| {
        energies[range.clone()].iter().sum::<f64>() / range.len() as f64
    };
    let (first, last) = (mean(0..2000), mean(18_000..20_000));
    let largest = energies.iter().cloned().fold(0.0, f64::max);
    let smallest = energies.iter().cloned().fold(f64::INFINITY, f64::min);
    eprintln!("energy: first {first:e}, last {last:e}, from {smallest:e} to {largest:e}");
    assert!((last - first).abs() < 1e-3 * first, "{first} → {last}");
    assert!(largest < 1.2 * smallest);
}

#[test]
fn the_coupling_lets_the_fine_cells_step_near_their_own_limit() {
    let grid = subgrid();
    let lambda = grid.largest_eigenvalue(400);
    let coupled = 2.0 / lambda.sqrt();
    let fine_alone = courant(&plain(3));
    eprintln!(
        "time step limit: coupled {coupled:e} s, the fine grid alone {fine_alone:e} s ({:.3})",
        coupled / fine_alone
    );
    assert!(coupled > 0.8 * fine_alone);
}

#[test]
fn a_loaded_cavity_resonates_as_on_a_fully_fine_grid() {
    let time = 3e-9;
    let fine = resonance_plain(3, time);
    let coarse = resonance_plain(1, time);
    let mut grid = subgrid();
    let lambda = grid.largest_eigenvalue(300);
    let dt = 0.95 * 2.0 / (lambda * 1.02).sqrt();
    seed(&mut grid.coarse);
    seed(&mut grid.fine);
    grid.interpolate();
    let probe = grid.coarse.node([2, 2, 4]);
    let steps = (time / dt) as usize;
    let mut signal = Vec::with_capacity(steps);
    for _ in 0..steps {
        grid.step(dt);
        signal.push(grid.coarse.e[2][probe]);
    }
    let sub = peak(&signal, dt, 5e9, 12e9);
    eprintln!(
        "lowest resonance: fine {:.4} GHz, coarse {:.4} GHz, subgridded {:.4} GHz",
        fine / 1e9,
        coarse / 1e9,
        sub / 1e9
    );
    assert!((sub - fine).abs() < 0.25 * (coarse - fine).abs());
}

/// The empty cavity's lowest resonance: on the coarse grid alone, and
/// with the box refined by `ratio`, Hz.
fn resonance_empty(ratio: usize, time: f64) -> f64 {
    let mut empty = Grid::new(cavity_lines(1), EPS_0);
    empty.set_masses();
    let mut grid = Subgrid::new(empty, [8, 5, 2], [8, 6, 4], [ratio; 3], |_| EPS_0);
    let lambda = grid.largest_eigenvalue(300);
    let dt = 0.95 * 2.0 / (lambda * 1.02).sqrt();
    seed(&mut grid.coarse);
    seed(&mut grid.fine);
    grid.interpolate();
    let probe = grid.coarse.node([2, 2, 4]);
    let steps = (time / dt) as usize;
    let mut signal = Vec::with_capacity(steps);
    for _ in 0..steps {
        grid.step(dt);
        signal.push(grid.coarse.e[2][probe]);
    }
    peak(&signal, dt, 5e9, 13e9)
}

#[test]
fn a_box_refined_by_one_is_the_coarse_grid_and_by_three_keeps_the_mode() {
    let time = 3e-9;
    let exact = 299_792_458.0 / 2.0 * ((1.0 / 0.024f64).powi(2) + (1.0 / 0.016f64).powi(2)).sqrt();
    let (one, three) = (resonance_empty(1, time), resonance_empty(3, time));
    eprintln!(
        "empty cavity: exact {:.4} GHz, box by 1 {:.4} GHz, by 3 {:.4} GHz",
        exact / 1e9,
        one / 1e9,
        three / 1e9
    );
    assert!((three - exact).abs() < 2e-3 * exact);
    assert!((one - exact).abs() < 2e-3 * exact);
}

/// The subgridded cavity stepped locally at `fraction` of the coarse grid's
/// own limit, `substeps` fine steps in each: the kept energies and E_z at a
/// coarse probe.
fn local_run(fraction: f64, substeps: usize, time: f64) -> (Vec<f64>, Vec<f64>, f64) {
    let mut grid = subgrid();
    let dt = fraction * courant(&plain(1));
    seed(&mut grid.coarse);
    seed(&mut grid.fine);
    grid.interpolate();
    let mut local = grid.local(dt, substeps);
    let probe = grid.coarse.node([2, 2, 4]);
    let steps = (time / dt) as usize;
    let (mut energies, mut signal) = (Vec::new(), Vec::new());
    for _ in 0..steps {
        energies.push(grid.step_local(&mut local));
        signal.push(grid.coarse.e[2][probe]);
    }
    (energies, signal, dt)
}

#[test]
fn local_time_steps_keep_the_energy() {
    for (fraction, substeps) in [(0.99, 3), (0.7, 3), (0.95, 4)] {
        let (energies, _, _) = local_run(fraction, substeps, 4e-9);
        let first = energies[0];
        let worst = energies
            .iter()
            .map(|e| (e - first).abs() / first)
            .fold(0.0, f64::max);
        eprintln!(
            "{fraction} × the coarse limit, {substeps} substeps: {} steps, energy off by {worst:.1e}",
            energies.len()
        );
        assert!(worst < 1e-9, "{worst}");
    }
}

#[test]
fn local_time_steps_keep_the_loaded_cavitys_resonance() {
    let time = 3e-9;
    let fine = resonance_plain(3, time);
    let mut grid = subgrid();
    let lambda = grid.largest_eigenvalue(300);
    let dt = 0.95 * 2.0 / (lambda * 1.02).sqrt();
    seed(&mut grid.coarse);
    seed(&mut grid.fine);
    grid.interpolate();
    let probe = grid.coarse.node([2, 2, 4]);
    let mut signal = Vec::new();
    for _ in 0..(time / dt) as usize {
        grid.step(dt);
        signal.push(grid.coarse.e[2][probe]);
    }
    let global = peak(&signal, dt, 5e9, 12e9);
    let (_, signal, dt) = local_run(0.95, 3, time);
    let local = peak(&signal, dt, 5e9, 12e9);
    eprintln!(
        "lowest resonance: fine {:.4} GHz, subgridded {:.4} GHz, with local steps {:.4} GHz",
        fine / 1e9,
        global / 1e9,
        local / 1e9
    );
    assert!((local - global).abs() < 1e-3 * global);
}
