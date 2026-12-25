//! Whether a network result resolves its resonances: one narrower than
//! the frequency step shows as a single point that leaves both its
//! neighbors, which agree with each other.

use crate::{data::units::frequency_text, jobs::results::Complex};

/// How far a point must leave its neighbors' middle, against |S| ≤ 1.
const JUMP: f64 = 0.2;

/// How many times its neighbors' own difference that must be: a resolved
/// resonance's points walk round its circle in steps, so the middle one
/// leaves the others' chord by less than it, by tan(θ/2) of it.
const SHARPER: f64 = 2.0;

/// The frequencies, of `series` sampled at `frequencies` (Hz), where a
/// point jumps away from both neighbors as a resonance narrower than the
/// step makes it.
pub fn sharp_points(frequencies: &[f64], series: &[Complex]) -> Vec<f64> {
    let n = series.len().min(frequencies.len());
    let gap = |a: Complex, b: Complex| (a.re - b.re).hypot(a.im - b.im);
    (1..n.saturating_sub(1))
        .filter(|&k| {
            let (before, at, after) = (series[k - 1], series[k], series[k + 1]);
            let middle = Complex {
                re: (before.re + after.re) / 2.0,
                im: (before.im + after.im) / 2.0,
            };
            let jump = 2.0 * gap(at, middle);
            jump > JUMP && jump > SHARPER * gap(before, after)
        })
        .map(|k| frequencies[k])
        .collect()
}

/// A warning for each entry of a network result with sharp points:
/// `values` is `[frequencies, terminals, terminals]`, `label` names entry
/// (i, j), `what` the output.
pub fn sharp_warnings(
    what: &str,
    frequencies: &[f64],
    values: &[Complex],
    terminals: usize,
    label: impl Fn(usize, usize) -> String,
) -> Vec<String> {
    let count = frequencies.len();
    if count < 3 || values.len() != count * terminals * terminals {
        return Vec::new();
    }
    let mut warnings = Vec::new();
    for i in 0..terminals {
        for j in 0..terminals {
            let series: Vec<Complex> = (0..count)
                .map(|f| values[(f * terminals + i) * terminals + j])
                .collect();
            let sharp = sharp_points(frequencies, &series);
            let Some(&first) = sharp.first() else {
                continue;
            };
            let k = frequencies.iter().position(|&f| f == first).unwrap_or(1);
            let step = (frequencies[k + 1] - frequencies[k - 1]) / 2.0;
            let at: Vec<String> = sharp.iter().take(3).map(|&f| frequency_text(f)).collect();
            let more = if sharp.len() > 3 { ", …" } else { "" };
            warnings.push(format!(
                "{what}: {} jumps at {}{more}, a resonance narrower than the {} step; add \
                 frequency points around it to resolve it",
                label(i, j),
                at.join(", "),
                frequency_text(step),
            ));
        }
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;

    fn polar(magnitude: f64, angle: f64) -> Complex {
        Complex {
            re: magnitude * angle.cos(),
            im: magnitude * angle.sin(),
        }
    }

    /// A transmission past a parallel resonance of width `width` (Hz) at
    /// 2 GHz: 1 off it, `floor` on it.
    fn notch(f: f64, width: f64, floor: f64) -> Complex {
        let x = 2.0 * (f - 2e9) / width;
        // floor + (1 − floor)·jx/(1 + jx)
        let d = 1.0 + x * x;
        Complex {
            re: floor + (1.0 - floor) * x * x / d,
            im: (1.0 - floor) * x / d,
        }
    }

    #[test]
    fn a_notch_narrower_than_the_step_is_sharp_and_one_resolved_is_not() {
        let frequencies: Vec<f64> = (0..41).map(|k| 1e9 + k as f64 * 50e6).collect();
        let narrow: Vec<Complex> = frequencies.iter().map(|&f| notch(f, 5e6, 0.08)).collect();
        assert_eq!(sharp_points(&frequencies, &narrow), [2e9]);
        let wide: Vec<Complex> = frequencies.iter().map(|&f| notch(f, 400e6, 0.08)).collect();
        assert!(sharp_points(&frequencies, &wide).is_empty());
        // A line's phase turning fast is no resonance.
        let line: Vec<Complex> = frequencies
            .iter()
            .map(|&f| polar(0.7, f * 2e-9 * std::f64::consts::PI))
            .collect();
        assert!(sharp_points(&frequencies, &line).is_empty());
    }

    #[test]
    fn the_warning_names_the_entry_the_frequency_and_the_step() {
        let frequencies: Vec<f64> = (0..41).map(|k| 1e9 + k as f64 * 50e6).collect();
        // Two terminals: S21 has the notch, the rest are flat.
        let values: Vec<Complex> = frequencies
            .iter()
            .flat_map(|&f| {
                let s21 = notch(f, 5e6, 0.08);
                let flat = polar(0.1, 0.0);
                [flat, s21, s21, flat]
            })
            .collect();
        let warnings = sharp_warnings("'S'", &frequencies, &values, 2, |i, j| {
            format!("S{}{}", i + 1, j + 1)
        });
        assert_eq!(
            warnings,
            [
                "'S': S12 jumps at 2 GHz, a resonance narrower than the 50 MHz step; add \
                 frequency points around it to resolve it",
                "'S': S21 jumps at 2 GHz, a resonance narrower than the 50 MHz step; add \
                 frequency points around it to resolve it",
            ]
        );
    }
}
