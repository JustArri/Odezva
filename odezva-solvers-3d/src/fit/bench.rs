//! Resonances of a closed scene: a pulse of current on one edge, the field
//! on another, and the modes fitted to what rings after.

use super::{Drive, Mesh, Run, Scene, System, lts::Lts};
use std::time::{Duration, Instant};

pub struct Probe {
    pub axis: usize,
    pub point: [f64; 3],
}

pub struct Outcome {
    /// Hz, by frequency.
    pub frequencies: Vec<f64>,
    pub cells: usize,
    pub dofs: usize,
    pub nonzeros: usize,
    pub dt: f64,
    pub steps: usize,
    /// Building the system and finding its time step.
    pub setup: Duration,
    pub stepping: Duration,
    /// After the pulse, at the start and end of the run.
    pub energy: (f64, f64),
    pub threads: usize,
    /// With local time stepping: substeps per step and the voltages that
    /// take them; 1 and 0 without.
    pub substeps: usize,
    pub fine: usize,
    /// The probe's RMS over the run's last tenth against its first after
    /// the pulse: near 1 when nothing grows.
    pub growth: f64,
}

/// The peaks of the spectrum of `signal` after `skip` seconds within
/// `band`, Hann-windowed, each refined by a parabola through its log
/// magnitude; those above a thousandth of the largest.
pub fn peaks(signal: &[f64], step: f64, skip: f64, band: (f64, f64)) -> Vec<f64> {
    let first = ((skip / step).ceil() as usize).min(signal.len());
    let values = &signal[first..];
    let n = values.len();
    let duration = n as f64 * step;
    // Eight points per bin of the window's length.
    let df = 1.0 / duration / 8.0;
    let bins = ((band.1 - band.0) / df).ceil() as usize + 1;
    let window: Vec<f64> = (0..n)
        .map(|k| {
            let x = std::f64::consts::PI * k as f64 / n as f64;
            x.sin().powi(2) * values[k]
        })
        .collect();
    let power: Vec<f64> = (0..bins)
        .map(|b| {
            let w = 2.0 * std::f64::consts::PI * (band.0 + b as f64 * df) * step;
            // Rotating phasor: one multiply per sample.
            let (sin, cos) = w.sin_cos();
            let (mut re, mut im, mut cr, mut ci) = (0.0, 0.0, 1.0, 0.0);
            for &v in &window {
                re += v * cr;
                im += v * ci;
                let next = cr * cos - ci * sin;
                ci = cr * sin + ci * cos;
                cr = next;
            }
            (re * re + im * im).max(1e-300)
        })
        .collect();
    let largest = power.iter().copied().fold(0.0, f64::max);
    let mut found = Vec::new();
    for b in 1..bins.saturating_sub(1) {
        let (l, c, r) = (power[b - 1], power[b], power[b + 1]);
        if c > l && c >= r && c > 1e-3 * largest {
            let (l, c, r) = (l.ln(), c.ln(), r.ln());
            let shift = 0.5 * (l - r) / (l - 2.0 * c + r);
            found.push(band.0 + (b as f64 + shift) * df);
        }
    }
    found
}

/// Rings the scene with a modulated Gaussian over `band` and fits the
/// modes within it from `duration` seconds of the probe's field, with
/// local time steps when `local`.
#[allow(clippy::too_many_arguments)]
pub fn resonances(
    mesh: &Mesh,
    scene: &Scene,
    source: &Probe,
    probe: &Probe,
    band: (f64, f64),
    duration: f64,
    threads: usize,
    local: bool,
) -> Result<Outcome, String> {
    let start = Instant::now();
    let system = System::build(mesh, scene);
    let dt = system.time_step();
    let setup = start.elapsed();
    if local {
        return resonances_lts(&system, dt, start, source, probe, band, duration);
    }
    let mut run = Run::new(&system, dt);
    // A thread per 20 000 voltages at least: below that, waiting at the
    // barriers costs more than the threads save.
    let threads = threads.min(system.dofs / 20_000).max(1);
    let f0 = (band.0 + band.1) / 2.0;
    let tau = 2.0 / (std::f64::consts::PI * (band.1 - band.0));
    let t0 = 4.0 * tau;
    let current = move |t: f64| {
        let x = (t - t0) / tau;
        (-x * x).exp() * (2.0 * std::f64::consts::PI * f0 * (t - t0)).sin()
    };
    let drive = Drive {
        dof: system.nearest(source.axis, source.point),
        current: &current,
    };
    let probes = [system.nearest(probe.axis, probe.point)];
    // Samples at least 8 per period of the band's top.
    let every = ((1.0 / (8.0 * band.1)) / dt).floor().max(1.0) as usize;
    let pulse = ((2.0 * t0) / dt).ceil() as usize;
    let mut record = run.step(pulse, &drive, &probes, every, threads);
    let first = run.energy();
    let steps = ((duration / dt).ceil() as usize).max(pulse + 1) - pulse;
    // Continue on the same grid of samples.
    let offset = (every - pulse % every) % every;
    let first_part = run.step(offset, &drive, &[], 1, threads);
    let rest = run.step(steps - offset.min(steps), &drive, &probes, every, threads);
    let last = run.energy();
    record.signals[0].extend_from_slice(&rest.signals[0]);
    let total_steps = pulse + offset + rest.steps;
    let stepping = record.elapsed + first_part.elapsed + rest.elapsed;
    let frequencies = peaks(&record.signals[0], every as f64 * dt, 2.0 * t0, band);
    Ok(Outcome {
        frequencies,
        cells: system.cells,
        dofs: system.dofs,
        nonzeros: system.nonzeros(),
        dt,
        steps: total_steps,
        setup,
        stepping,
        energy: (first, last),
        threads,
        substeps: 1,
        fine: 0,
        growth: growth(&record.signals[0], pulse / every),
    })
}

fn growth(signal: &[f64], skip: usize) -> f64 {
    let rms =
        |part: &[f64]| (part.iter().map(|v| v * v).sum::<f64>() / part.len().max(1) as f64).sqrt();
    let n = signal.len();
    let tenth = (n - skip.min(n)) / 10;
    rms(&signal[n - tenth..]) / rms(&signal[skip..skip + tenth])
}

/// The pulse the scene is rung with: a modulated Gaussian over `band`,
/// and when it has passed.
fn pulse(band: (f64, f64)) -> (impl Fn(f64) -> f64 + Sync, f64) {
    let f0 = (band.0 + band.1) / 2.0;
    let tau = 2.0 / (std::f64::consts::PI * (band.1 - band.0));
    let t0 = 4.0 * tau;
    (
        move |t: f64| {
            let x = (t - t0) / tau;
            (-x * x).exp() * (2.0 * std::f64::consts::PI * f0 * (t - t0)).sin()
        },
        2.0 * t0,
    )
}

fn resonances_lts(
    system: &System,
    dt: f64,
    start: Instant,
    source: &Probe,
    probe: &Probe,
    band: (f64, f64),
    duration: f64,
) -> Result<Outcome, String> {
    let mut lts = Lts::choose(system, dt);
    let setup = start.elapsed();
    let (current, passed) = pulse(band);
    let coarse = lts.dt;
    let every = ((1.0 / (8.0 * band.1)) / coarse).floor().max(1.0) as usize;
    let steps = (duration / coarse).ceil() as usize;
    let source = system.nearest(source.axis, source.point);
    let probes = [system.nearest(probe.axis, probe.point)];
    let (signals, stepping) = lts.step(steps, source, &current, &probes, every);
    let frequencies = peaks(&signals[0], every as f64 * coarse, passed, band);
    Ok(Outcome {
        frequencies,
        cells: system.cells,
        dofs: system.dofs,
        nonzeros: system.nonzeros(),
        dt: coarse,
        steps,
        setup,
        stepping,
        energy: (f64::NAN, f64::NAN),
        threads: 1,
        substeps: lts.substeps,
        fine: lts.fine.len(),
        growth: growth(&signals[0], (passed / (every as f64 * coarse)) as usize),
    })
}

/// The frequency in `found` nearest `wanted`, and its relative error.
pub fn nearest(found: &[f64], wanted: f64) -> (f64, f64) {
    let f = found
        .iter()
        .copied()
        .min_by(|a, b| (a - wanted).abs().total_cmp(&(b - wanted).abs()))
        .unwrap_or(f64::NAN);
    (f, (f - wanted) / wanted)
}
