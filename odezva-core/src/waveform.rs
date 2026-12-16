//! Signal waveforms in time, as solvers sample them, and previews of them.
//!
//! A signal's band is where its spectrum is within 20 dB (amplitude) of its
//! peak. Gaussian signals are Gaussian-modulated cosines whose spectrum falls
//! to −20 dB at the band edges; they and Ricker wavelets start at about
//! −120 dB. Every built-in waveform peaks at about 1.

use crate::{
    Real,
    data::{
        field::{FieldSet, Quantity},
        model::Model,
        project::Project,
        signal::{SignalId, SignalKind},
    },
    expressions::{
        engine::ExpressionValue,
        runtime::{Coordinate, ExpressionRuntime, RuntimeValues},
    },
};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

/// The spectrum's amplitude at the band edges, relative to its peak.
const EDGE_LEVEL: f64 = 0.1;
/// The amplitude at which a Gaussian starts and ends.
const START_LEVEL: f64 = 1e-6;
/// A Ricker wavelet's spectrum is −20 dB at these multiples of its peak.
const RICKER_EDGES: (f64, f64) = (0.1955, 2.2113);
/// π f_peak times the delay at which a Ricker wavelet is −120 dB.
const RICKER_DELAY: f64 = 4.1632;
/// A Hann-windowed burst's spectrum is −20 dB this many window-lengths'
/// reciprocals from its frequency.
const HANN_EDGE: f64 = 1.6495;

/// The band a signal covers, Hz, from its values in SI: `range` for the
/// built-in Gaussian. `None` for expressions, or without constant values.
/// A sine's band is its frequency ± 1/ramp: its spectrum is far below
/// −20 dB there.
pub fn band(
    kind: &SignalKind<ExpressionValue>,
    range: Option<(Real, Real)>,
) -> Option<(Real, Real)> {
    let value = |value: &ExpressionValue| value.constant();
    match kind {
        SignalKind::Gaussian => range,
        SignalKind::ModulatedGaussian { center, bandwidth } => {
            let (center, bandwidth) = (value(center)?, value(bandwidth)?);
            Some((center - bandwidth / 2.0, center + bandwidth / 2.0))
        }
        SignalKind::GaussianPulse { max_frequency } => Some((0.0, value(max_frequency)?)),
        SignalKind::Ricker { peak } => {
            let peak = value(peak)?;
            Some((RICKER_EDGES.0 * peak, RICKER_EDGES.1 * peak))
        }
        SignalKind::ToneBurst { frequency, cycles } => {
            let (frequency, cycles) = (value(frequency)?, value(cycles)?);
            let half = HANN_EDGE * frequency / cycles;
            Some(((frequency - half).max(0.0), frequency + half))
        }
        SignalKind::Sine {
            frequency, ramp, ..
        } => {
            let (frequency, ramp) = (value(frequency)?, value(ramp)?);
            Some(((frequency - 1.0 / ramp).max(0.0), frequency + 1.0 / ramp))
        }
        SignalKind::Expression { .. } => None,
    }
}

pub enum Waveform {
    /// `exp(-((t - delay) / width)²) cos(2π center (t - delay))`.
    Gaussian { center: f64, width: f64, delay: f64 },
    /// `(1 - 2a) exp(-a)` with `a = (π peak (t - delay))²`.
    Ricker { peak: f64, delay: f64 },
    /// `sin(2π frequency t)` under a Hann window over `0..=length`.
    ToneBurst { frequency: f64, length: f64 },
    /// `sin(2π frequency t)` over `0..=duration`, with raised-cosine ramps
    /// of `ramp` at both ends.
    Sine {
        frequency: f64,
        ramp: f64,
        duration: f64,
    },
    /// A user expression of `$t` (in project time units), zero outside
    /// `0..=duration`.
    Expression {
        runtime: Box<ExpressionRuntime>,
        duration: f64,
        /// Project time units per second.
        scale: f64,
    },
    /// Samples every `step` from `start` (s), joined by Catmull–Rom cubics
    /// and zero outside them, as imported fields drive.
    Samples {
        start: f64,
        step: f64,
        values: Vec<f64>,
    },
}

impl Waveform {
    /// The Gaussian covering `start..end` Hz.
    pub fn gaussian(start: f64, end: f64) -> Self {
        let half_band = (end - start) / 2.0;
        let width = (1.0 / EDGE_LEVEL).ln().sqrt() / (PI * half_band);
        let delay = width * (1.0 / START_LEVEL).ln().sqrt();
        Waveform::Gaussian {
            center: (start + end) / 2.0,
            width,
            delay,
        }
    }

    /// The waveform of the model's signal `id`, as a solver runs it.
    pub fn of_model(project: &Project, model: &Model, id: SignalId) -> Result<Self, String> {
        let signal = model
            .signals
            .iter()
            .find(|signal| signal.id == id)
            .ok_or_else(|| format!("signal {id} is not in the model"))?;
        let band = (
            model.frequencies_of_interest.start.clone(),
            model.frequencies_of_interest.end.clone(),
        );
        Self::new(project, id, &signal.name, &signal.kind, band)
    }

    /// The waveform of signal `id` as the project defines it now, whether
    /// or not the model is up to date.
    pub fn of_project(project: &Project, id: SignalId) -> Result<Self, String> {
        let signal = project
            .signal(id)
            .ok_or_else(|| format!("signal {id} not found"))?;
        let units = project.units();
        let kind = signal
            .kind
            .map(&mut |spec, info| info.value.scaled(units.si_factor(spec.quantity)));
        let range = project.frequencies_of_interest();
        let hertz = units.si_factor(Quantity::Frequency);
        let band = (
            range.start.value.scaled(hertz),
            range.end.value.scaled(hertz),
        );
        Self::new(project, id, &signal.name, &kind, band)
    }

    /// From a signal's values and the frequencies of interest, both in SI.
    fn new(
        project: &Project,
        id: SignalId,
        name: &str,
        kind: &SignalKind<ExpressionValue>,
        band: (ExpressionValue, ExpressionValue),
    ) -> Result<Self, String> {
        let value = |value: &ExpressionValue, what: &str| {
            value
                .constant()
                .ok_or_else(|| format!("signal '{name}' needs a constant {what}"))
        };
        Ok(match kind {
            SignalKind::Gaussian => Waveform::gaussian(
                value(&band.0, "start of the frequencies of interest")?,
                value(&band.1, "end of the frequencies of interest")?,
            ),
            SignalKind::ModulatedGaussian { center, bandwidth } => {
                let (center, bandwidth) =
                    (value(center, "center")?, value(bandwidth, "bandwidth")?);
                Waveform::gaussian(center - bandwidth / 2.0, center + bandwidth / 2.0)
            }
            // A Gaussian centered on 0 Hz: its band edges are ± the maximum.
            SignalKind::GaussianPulse { max_frequency } => {
                let max = value(max_frequency, "maximum frequency")?;
                Waveform::gaussian(-max, max)
            }
            SignalKind::Ricker { peak } => {
                let peak = value(peak, "peak frequency")?;
                Waveform::Ricker {
                    peak,
                    delay: RICKER_DELAY / (PI * peak),
                }
            }
            SignalKind::ToneBurst { frequency, cycles } => {
                let frequency = value(frequency, "frequency")?;
                Waveform::ToneBurst {
                    frequency,
                    length: value(cycles, "number of cycles")? / frequency,
                }
            }
            SignalKind::Sine {
                frequency,
                ramp,
                duration,
            } => Waveform::Sine {
                frequency: value(frequency, "frequency")?,
                ramp: value(ramp, "ramp")?,
                duration: value(duration, "duration")?,
            },
            SignalKind::Expression { duration, .. } => {
                let defined = project
                    .definition()
                    .signals
                    .get(id)
                    .ok_or_else(|| format!("signal {id} is not in the project"))?;
                let SignalKind::Expression { waveform, .. } = defined.kind() else {
                    return Err(format!("signal '{name}' changed kind"));
                };
                let runtime = ExpressionRuntime::new(
                    project.expressions(),
                    [waveform.expression_id()],
                    [Coordinate::default()],
                )
                .map_err(|error| format!("signal '{name}': {error}"))?;
                Waveform::Expression {
                    runtime: Box::new(runtime),
                    duration: value(duration, "duration")?,
                    scale: 1.0 / project.units().si_factor(Quantity::Time),
                }
            }
        })
    }

    /// When the signal has ended, s.
    pub fn end(&self) -> f64 {
        match self {
            Waveform::Gaussian { delay, .. } | Waveform::Ricker { delay, .. } => 2.0 * delay,
            Waveform::ToneBurst { length, .. } => *length,
            Waveform::Sine { duration, .. } | Waveform::Expression { duration, .. } => *duration,
            Waveform::Samples {
                start,
                step,
                values,
            } => start + step * values.len().saturating_sub(1) as f64,
        }
    }

    /// The value at `time`, s.
    pub fn value(&mut self, time: f64) -> Result<f64, String> {
        match self {
            Waveform::Gaussian {
                center,
                width,
                delay,
            } => {
                let t = time - *delay;
                Ok((-(t / *width).powi(2)).exp() * (2.0 * PI * *center * t).cos())
            }
            Waveform::Ricker { peak, delay } => {
                let a = (PI * *peak * (time - *delay)).powi(2);
                Ok((1.0 - 2.0 * a) * (-a).exp())
            }
            Waveform::ToneBurst { frequency, length } => {
                if !(0.0..=*length).contains(&time) {
                    return Ok(0.0);
                }
                let window = 0.5 * (1.0 - (2.0 * PI * time / *length).cos());
                Ok(window * (2.0 * PI * *frequency * time).sin())
            }
            Waveform::Sine {
                frequency,
                ramp,
                duration,
            } => {
                if !(0.0..=*duration).contains(&time) {
                    return Ok(0.0);
                }
                let edge = time.min(*duration - time);
                let envelope = if edge < *ramp {
                    0.5 * (1.0 - (PI * edge / *ramp).cos())
                } else {
                    1.0
                };
                Ok(envelope * (2.0 * PI * *frequency * time).sin())
            }
            Waveform::Expression {
                runtime,
                duration,
                scale,
            } => {
                if time < 0.0 || time > *duration {
                    return Ok(0.0);
                }
                runtime
                    .evaluate_time(time * *scale)
                    .map_err(|error| format!("evaluating a signal failed: {error}"))?;
                match runtime.output(0).and_then(|output| output.values) {
                    Some(RuntimeValues::Uniform(value)) => Ok(value),
                    Some(RuntimeValues::PerCoordinate(values)) => Ok(values[0]),
                    None => Err("a signal could not be evaluated".into()),
                }
            }
            Waveform::Samples {
                start,
                step,
                values,
            } => Ok(interpolate(values, (time - *start) / *step)),
        }
    }
}

/// `values` at the fractional index `at` by Catmull–Rom cubics, the ends
/// continued by zeros: 0 beyond them.
fn interpolate(values: &[f64], at: f64) -> f64 {
    let last = values.len() as f64 - 1.0;
    if !(at >= 0.0 && at <= last) {
        return 0.0;
    }
    let index = (at.floor() as usize).min(values.len().saturating_sub(2));
    let t = at - index as f64;
    let sample = |i: isize| {
        usize::try_from(i)
            .ok()
            .and_then(|i| values.get(i))
            .copied()
            .unwrap_or(0.0)
    };
    let i = index as isize;
    let (p0, p1, p2, p3) = (sample(i - 1), sample(i), sample(i + 1), sample(i + 2));
    p1 + 0.5
        * t
        * (p2 - p0 + t * (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3 + t * (3.0 * (p1 - p2) + p3 - p0)))
}

/// A signal sampled for display: the waveform over its duration and the
/// magnitude of its spectrum.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalPreview {
    /// Sample times from 0 to the signal's end, in the project's time unit.
    pub times: Vec<Real>,
    /// The waveform at `times`. Signals are unit-free.
    pub values: Vec<Real>,
    /// From 0 Hz past the band the signal covers, in the project's
    /// frequency unit.
    pub frequencies: Vec<Real>,
    /// The spectrum's magnitude at `frequencies`, in dB relative to its
    /// peak, at least −120 dB.
    pub spectrum_db: Vec<Real>,
}

/// Points in a preview's spectrum.
const SPECTRUM_POINTS: usize = 256;
/// At most this many samples feed the spectrum.
const MAX_SPECTRUM_SAMPLES: usize = 100_000;
/// Floor of the spectrum, dB.
const FLOOR_DB: f64 = -120.0;

impl SignalPreview {
    /// Samples signal `id` of the project's current definition at `points`
    /// times.
    pub fn of_project(project: &Project, id: SignalId, points: usize) -> Result<Self, String> {
        let mut waveform = Waveform::of_project(project, id)?;
        let end = waveform.end();
        let units = project.units();
        let seconds = units.si_factor(Quantity::Time);
        let hertz = units.si_factor(Quantity::Frequency);

        let points = points.clamp(2, 100_000);
        let mut times = Vec::with_capacity(points);
        let mut values = Vec::with_capacity(points);
        for n in 0..points {
            let time = end * n as f64 / (points - 1) as f64;
            times.push(time / seconds);
            values.push(waveform.value(time)?);
        }

        // Spectrum up past the band: about −60 dB for Gaussians and Ricker
        // wavelets, well past the main lobe for sines, or twice the
        // frequencies of interest for expressions.
        let top = match &waveform {
            Waveform::Gaussian { center, width, .. } => center + 2.7 / (PI * width),
            Waveform::Ricker { peak, .. } => 3.5 * peak,
            Waveform::ToneBurst { frequency, length } => frequency + 4.0 / length,
            Waveform::Sine {
                frequency, ramp, ..
            } => frequency + 4.0 / ramp,
            Waveform::Expression { .. } | Waveform::Samples { .. } => {
                let range = project.frequencies_of_interest();
                range
                    .end
                    .value
                    .constant()
                    .map(|end| 2.0 * end * hertz)
                    .filter(|top| *top > 0.0)
                    .unwrap_or(50.0 / end)
            }
        };
        let samples = ((end * top * 8.0).ceil() as usize).clamp(points, MAX_SPECTRUM_SAMPLES);
        let dt = end / (samples - 1) as f64;
        let signal = (0..samples)
            .map(|n| waveform.value(n as f64 * dt))
            .collect::<Result<Vec<_>, _>>()?;
        let frequencies: Vec<f64> = (0..SPECTRUM_POINTS)
            .map(|k| top * k as f64 / (SPECTRUM_POINTS - 1) as f64)
            .collect();
        let magnitudes: Vec<f64> = frequencies
            .iter()
            .map(|&f| {
                let (step_cos, step_sin) = ((2.0 * PI * f * dt).cos(), (2.0 * PI * f * dt).sin());
                let (mut cos, mut sin) = (1.0_f64, 0.0_f64);
                let (mut re, mut im) = (0.0, 0.0);
                for &x in &signal {
                    re += x * cos;
                    im -= x * sin;
                    (cos, sin) = (
                        cos * step_cos - sin * step_sin,
                        sin * step_cos + cos * step_sin,
                    );
                }
                (re * re + im * im).sqrt()
            })
            .collect();
        let peak = magnitudes.iter().copied().fold(0.0, f64::max);
        let spectrum_db = magnitudes
            .iter()
            .map(|&m| {
                if peak > 0.0 && m > 0.0 {
                    (20.0 * (m / peak).log10()).max(FLOOR_DB)
                } else {
                    FLOOR_DB
                }
            })
            .collect();
        Ok(Self {
            times,
            values,
            frequencies: frequencies.iter().map(|f| f / hertz).collect(),
            spectrum_db,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{
        domain::Dimension,
        signal::SignalInput,
        units::{Interval, Units},
    };

    /// Millimeters, GHz and nanoseconds; a 1–10 GHz band.
    fn project() -> Project {
        Project::new(
            "preview".into(),
            Dimension::One,
            Units::default(),
            Interval::new("1".into(), "10".into()),
        )
        .unwrap()
    }

    fn level_at(preview: &SignalPreview, frequency: f64) -> f64 {
        let index = preview
            .frequencies
            .iter()
            .enumerate()
            .min_by(|a, b| (a.1 - frequency).abs().total_cmp(&(b.1 - frequency).abs()))
            .unwrap()
            .0;
        preview.spectrum_db[index]
    }

    #[test]
    fn a_gaussian_preview_covers_the_band_in_project_units() {
        let project = project();
        let builtin = project.signals().into_iter().find(|s| s.builtin).unwrap();
        let preview = SignalPreview::of_project(&project, builtin.id, 400).unwrap();
        assert_eq!(preview.times.len(), 400);
        let Waveform::Gaussian { delay, .. } = Waveform::gaussian(1e9, 10e9) else {
            unreachable!()
        };
        // Nanoseconds.
        assert!((preview.times[399] - 2.0 * delay * 1e9).abs() < 1e-9);
        // The pulse peaks mid-way at 1.
        assert!((preview.values.iter().copied().fold(f64::MIN, f64::max) - 1.0).abs() < 1e-3);
        // GHz: 0 dB in the center, −20 dB at the edges.
        assert!(level_at(&preview, 5.5).abs() < 0.2);
        assert!((level_at(&preview, 1.0) + 20.0).abs() < 1.0);
        assert!((level_at(&preview, 10.0) + 20.0).abs() < 1.0);
    }

    /// The preview of a new signal of `kind`.
    fn preview(kind: SignalKind<String>) -> SignalPreview {
        let mut project = project();
        let id = project
            .create_signal(SignalInput {
                name: "pulse".into(),
                kind,
            })
            .unwrap();
        SignalPreview::of_project(&project, id, 2000).unwrap()
    }

    fn assert_level(preview: &SignalPreview, frequency: f64, db: f64) {
        let level = level_at(preview, frequency);
        assert!((level - db).abs() < 1.0, "{level} dB at {frequency} GHz");
    }

    #[test]
    fn built_in_pulses_are_20_db_down_at_their_band_edges() {
        let pulse = preview(SignalKind::GaussianPulse {
            max_frequency: "5".into(),
        });
        assert_level(&pulse, 0.0, 0.0);
        assert_level(&pulse, 5.0, -20.0);
        // A unit pulse, starting and ending near zero.
        let peak = pulse.values.iter().copied().fold(f64::MIN, f64::max);
        assert!((peak - 1.0).abs() < 1e-3);
        assert!(pulse.values[0].abs() < 1e-5 && pulse.values.last().unwrap().abs() < 1e-5);

        let ricker = preview(SignalKind::Ricker { peak: "2".into() });
        assert_level(&ricker, 2.0, 0.0);
        assert_level(&ricker, 0.391, -20.0);
        assert_level(&ricker, 4.423, -20.0);
        let peak = ricker.values.iter().copied().fold(f64::MIN, f64::max);
        assert!((peak - 1.0).abs() < 1e-3);
        assert!(ricker.values[0].abs() < 1e-5);

        let burst = preview(SignalKind::ToneBurst {
            frequency: "3".into(),
            cycles: "5".into(),
        });
        assert_level(&burst, 3.0, 0.0);
        assert_level(&burst, 2.010, -20.0);
        assert_level(&burst, 3.990, -20.0);
        // Five cycles of 3 GHz.
        assert!((burst.times.last().unwrap() - 5.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn a_sine_ramps_up_and_down() {
        let sine = preview(SignalKind::Sine {
            frequency: "1".into(),
            ramp: "2".into(),
            duration: "10".into(),
        });
        let at = |time: f64| {
            let index = sine.times.iter().position(|&t| t >= time - 1e-12).unwrap();
            sine.values[index]
        };
        assert!(at(0.0).abs() < 1e-12 && sine.values.last().unwrap().abs() < 1e-9);
        // Full amplitude between the ramps; at a sine peak within the first
        // ramp, the raised cosine's value.
        assert!((at(5.25) - 1.0).abs() < 1e-2);
        assert!((at(1.25) - 0.5 * (1.0 - (std::f64::consts::PI * 1.25 / 2.0).cos())).abs() < 1e-2);
        assert_level(&sine, 1.0, 0.0);
    }

    #[test]
    fn an_expression_preview_reads_time_in_project_units() {
        let mut project = project();
        let id = project
            .create_signal(SignalInput {
                name: "sine".into(),
                kind: SignalKind::Expression {
                    waveform: "sin(2 * PI * $t)".into(),
                    duration: "3".into(),
                },
            })
            .unwrap();
        let preview = SignalPreview::of_project(&project, id, 13).unwrap();
        assert!((preview.times[1] - 0.25).abs() < 1e-12);
        assert!((preview.values[1] - 1.0).abs() < 1e-9);
        // Spectrum up to twice the band, in GHz.
        assert!((preview.frequencies.last().unwrap() - 20.0).abs() < 1e-9);
    }

    #[test]
    fn a_preview_without_a_constant_band_explains_why() {
        let mut project = project();
        let id = project.signals()[0].id;
        project
            .set_frequencies_of_interest(Interval::new("1".into(), "missing".into()))
            .unwrap();
        let error = SignalPreview::of_project(&project, id, 10).unwrap_err();
        assert!(error.contains("frequencies of interest"), "{error}");
    }

    #[test]
    fn samples_pass_through_their_points_and_follow_cubics_between() {
        let cubic = |t: f64| 0.3 * t * t * t - t * t + 2.0;
        let mut waveform = Waveform::Samples {
            start: 1.0,
            step: 0.5,
            values: (0..9).map(|n| cubic(n as f64)).collect(),
        };
        assert_eq!(waveform.end(), 5.0);
        for n in 0..9 {
            let time = 1.0 + 0.5 * n as f64;
            assert!((waveform.value(time).unwrap() - cubic(n as f64)).abs() < 1e-12);
        }
        // Away from the ends, Catmull–Rom follows a cubic to within its
        // third difference.
        let between = waveform.value(1.0 + 0.5 * 3.5).unwrap();
        assert!((between - cubic(3.5)).abs() < 0.05, "{between}");
        assert_eq!(waveform.value(0.9).unwrap(), 0.0);
        assert_eq!(waveform.value(5.1).unwrap(), 0.0);
    }
}
