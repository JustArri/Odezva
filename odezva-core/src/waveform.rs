//! Signal waveforms in time, as solvers sample them, and previews of them.
//!
//! Gaussian signals are Gaussian-modulated cosines whose spectrum falls to
//! −20 dB (amplitude) at the band edges; they start at about −120 dB.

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

pub enum Waveform {
    /// `exp(-((t - delay) / width)²) cos(2π center (t - delay))`.
    Gaussian { center: f64, width: f64, delay: f64 },
    /// A user expression of `$t` (in project time units), zero outside
    /// `0..=duration`.
    Expression {
        runtime: Box<ExpressionRuntime>,
        duration: f64,
        /// Project time units per second.
        scale: f64,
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
            model.frequency_range.start.clone(),
            model.frequency_range.end.clone(),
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
        let range = project.frequency_range();
        let hertz = units.si_factor(Quantity::Frequency);
        let band = (
            range.start.value.scaled(hertz),
            range.end.value.scaled(hertz),
        );
        Self::new(project, id, &signal.name, &kind, band)
    }

    /// From a signal's values and the frequency range, both in SI.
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
                value(&band.0, "frequency range")?,
                value(&band.1, "frequency range")?,
            ),
            SignalKind::ModulatedGaussian { center, bandwidth } => {
                let (center, bandwidth) =
                    (value(center, "center")?, value(bandwidth, "bandwidth")?);
                Waveform::gaussian(center - bandwidth / 2.0, center + bandwidth / 2.0)
            }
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
            Waveform::Gaussian { delay, .. } => 2.0 * delay,
            Waveform::Expression { duration, .. } => *duration,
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
        }
    }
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

        // Spectrum up past the band: the Gaussian's −60 dB point, or twice
        // the frequency range for expressions.
        let top = match &waveform {
            Waveform::Gaussian { center, width, .. } => center + 2.7 / (PI * width),
            Waveform::Expression { .. } => {
                let range = project.frequency_range();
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

    /// Millimetres, GHz and nanoseconds; a 1–10 GHz band.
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
        // GHz: 0 dB in the centre, −20 dB at the edges.
        assert!(level_at(&preview, 5.5).abs() < 0.2);
        assert!((level_at(&preview, 1.0) + 20.0).abs() < 1.0);
        assert!((level_at(&preview, 10.0) + 20.0).abs() < 1.0);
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
            .set_frequency_range(Interval::new("1".into(), "missing".into()))
            .unwrap();
        let error = SignalPreview::of_project(&project, id, 10).unwrap_err();
        assert!(error.contains("frequency range"), "{error}");
    }
}
