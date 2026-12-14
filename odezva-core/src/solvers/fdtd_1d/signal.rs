//! Signal waveforms in time.
//!
//! Gaussian signals are Gaussian-modulated cosines whose spectrum falls to
//! −20 dB (amplitude) at the band edges; they start at about −120 dB.

use crate::{
    data::{field::Quantity, model::Model, signal::SignalKind},
    expressions::{
        engine::ExpressionValue,
        runtime::{Coordinate, ExpressionRuntime, RuntimeValues},
    },
    jobs::solver::SolverInput,
};
use std::f64::consts::PI;

/// The spectrum's amplitude at the band edges, relative to its peak.
const EDGE_LEVEL: f64 = 0.1;
/// The amplitude at which a Gaussian starts and ends.
const START_LEVEL: f64 = 1e-6;

pub(super) enum Waveform {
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

    /// The waveform of the model's signal `id`.
    pub fn of(
        input: &SolverInput,
        model: &Model,
        id: crate::data::signal::SignalId,
    ) -> Result<Self, String> {
        let signal = model
            .signals
            .iter()
            .find(|signal| signal.id == id)
            .ok_or_else(|| format!("signal {id} is not in the model"))?;
        let value = |value: &ExpressionValue| {
            value
                .constant()
                .ok_or_else(|| format!("signal '{}' has no value", signal.name))
        };
        Ok(match &signal.kind {
            SignalKind::Gaussian => Waveform::gaussian(
                value(&model.frequency_range.start)?,
                value(&model.frequency_range.end)?,
            ),
            SignalKind::ModulatedGaussian { center, bandwidth } => {
                let (center, bandwidth) = (value(center)?, value(bandwidth)?);
                Waveform::gaussian(center - bandwidth / 2.0, center + bandwidth / 2.0)
            }
            SignalKind::Expression { duration, .. } => {
                let defined = input
                    .project
                    .definition()
                    .signals
                    .get(id)
                    .ok_or_else(|| format!("signal {id} is not in the project"))?;
                let SignalKind::Expression { waveform, .. } = defined.kind() else {
                    return Err(format!("signal '{}' changed kind", signal.name));
                };
                let runtime = input
                    .runtime([waveform.expression_id()], [Coordinate::default()])
                    .map_err(|error| format!("signal '{}': {error}", signal.name))?;
                Waveform::Expression {
                    runtime: Box::new(runtime),
                    duration: value(duration)?,
                    scale: 1.0 / input.project.units().si_factor(Quantity::Time),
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
