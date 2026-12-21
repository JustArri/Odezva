//! Goals: numbers measured from a job's results, each held against a
//! target, and the cost they add up to, which an optimization lowers. See
//! `book/src/design/optimization.md`.

use crate::{
    data::{field::Quantity, output::OutputId, project::Project},
    jobs::{network::NetworkParameters, resonances::Span, results::Complex},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A number, or an expression of the project's parameters evaluated at
/// each point with the point's values, in the project's units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Number {
    Value(f64),
    Expression(String),
}

impl Number {
    /// Its value; NaN for an expression not yet evaluated.
    pub fn value(&self) -> f64 {
        match self {
            Number::Value(value) => *value,
            Number::Expression(_) => f64::NAN,
        }
    }
}

impl Default for Number {
    fn default() -> Self {
        Number::Value(0.0)
    }
}

impl From<f64> for Number {
    fn from(value: f64) -> Self {
        Number::Value(value)
    }
}

/// The frequencies a goal measures over: numbers in Hz, or expressions
/// in the project's frequency unit.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Band {
    pub start: Number,
    pub end: Number,
}

impl Band {
    /// Its span, once its ends are numbers.
    pub fn span(&self) -> Span {
        Span {
            start: self.start.value(),
            end: self.end.value(),
        }
    }
}

impl From<Span> for Band {
    fn from(span: Span) -> Self {
        Band {
            start: span.start.into(),
            end: span.end.into(),
        }
    }
}

/// What a goal measures. Frequencies are in Hz; a band picks the stored
/// frequencies within it and the values interpolated at its ends, so a
/// band of one frequency measures there. Without a band, every stored
/// frequency counts.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Measure {
    /// An entry of an S-matrix output's network matrix: S, Z or Y. `row`
    /// and `column` index its terminals from 0. Goals with bands of their
    /// own hold one entry to different targets at different frequencies:
    /// an input impedance at one frequency and another at the next.
    Network {
        /// Absent: the job's only S-matrix output.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<OutputId>,
        #[serde(default)]
        #[cfg_attr(feature = "openapi", schema(inline))]
        parameters: NetworkParameters,
        row: usize,
        column: usize,
        /// For S: referred to these impedances (Ω, one per terminal or one
        /// for all) rather than the stored ones, so |S11| measures the
        /// match to that impedance.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reference_impedances: Option<Vec<f64>>,
        /// For S: power waves referred to these complex impedances (Ω,
        /// one per terminal or one for all, real parts above 0) instead,
        /// such as an RFID chip's: |S11| is then the mismatch to the
        /// chip, zero at the conjugate match, and `accepted` the share of
        /// power it takes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        load_impedances: Option<Vec<Complex>>,
        /// When given, the measure is |x − distance_from|, such as the
        /// distance of Z11 from an impedance (Ω), and `part` is ignored.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        distance_from: Option<Complex>,
        #[serde(default)]
        part: Part,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        band: Option<Band>,
    },
    /// A far-field output's pattern in one direction, dBi, over the
    /// frequencies it was recorded at; interpolated between the pattern's
    /// angles.
    FarField {
        output: OutputId,
        /// Degrees from z.
        theta: f64,
        /// Degrees from x towards y.
        phi: f64,
        #[serde(default)]
        quantity: Pattern,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        band: Option<Band>,
    },
    /// The strongest resonance fitted to one of an output's time signals:
    /// its frequency (Hz) or its Q.
    Resonance {
        output: OutputId,
        /// The time signal, as the resonances request names it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dataset: Option<String>,
        #[serde(default)]
        column: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        band: Option<Band>,
        #[serde(default)]
        quantity: ResonanceQuantity,
    },
    /// A value the client measured itself and tells.
    Told { name: String },
}

/// How a complex value is measured.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// 20 log₁₀ |x|.
    #[default]
    Db,
    Magnitude,
    /// Degrees.
    Phase,
    Real,
    Imaginary,
    /// 1 − |x|²: for a reflection coefficient, the share of the incident
    /// power the port takes, such as an RFID tag's power transmission
    /// coefficient.
    Accepted,
}

impl Part {
    pub fn of(self, value: Complex) -> f64 {
        match self {
            // Floored, so a zero stays a number.
            Part::Db => (20.0 * value.abs().log10()).max(-300.0),
            Part::Magnitude => value.abs(),
            Part::Phase => value.arg().to_degrees(),
            Part::Real => value.re,
            Part::Imaginary => value.im,
            Part::Accepted => 1.0 - value.abs().powi(2),
        }
    }
}

/// Which pattern a far-field goal reads, in dBi.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pattern {
    #[default]
    Directivity,
    /// Over the accepted power; where ports or sources drive the run.
    Gain,
    /// Over the power ports bring in; where ports drive the run.
    RealizedGain,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResonanceQuantity {
    /// Hz.
    #[default]
    Frequency,
    Q,
}

/// How a goal holds its measure against its target.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operator {
    /// Every value at or under the target.
    Below,
    /// Every value at or over the target.
    Above,
    /// Every value at the target.
    Equal,
    /// The largest value, as low as it goes; no target.
    Minimize,
    /// The smallest value, as high as it goes; no target.
    Maximize,
}

/// A measure held against a target. Its violation is the root mean square
/// of how far each value misses the target (0 where it meets it); its
/// share of the cost is `weight × violation²`. `minimize` adds `weight ×`
/// the largest value, and `maximize` `−weight ×` the smallest, so their
/// shares may be negative, and weights set how they trade against
/// targets.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Goal {
    pub measure: Measure,
    pub operator: Operator,
    /// In the measure's unit; ignored by `minimize` and `maximize`.
    #[serde(default)]
    pub target: Number,
    #[serde(default = "one")]
    pub weight: f64,
}

fn one() -> f64 {
    1.0
}

/// One goal as a point met it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoalValue {
    /// The smallest and largest value measured.
    pub min: f64,
    pub max: f64,
    /// How many values were measured: frequencies, or 1.
    pub count: usize,
    /// RMS miss of the target, in the measure's unit; 0 for `minimize`
    /// and `maximize`.
    pub violation: f64,
    /// This goal's share of the cost.
    pub cost: f64,
    /// The values measured, kept where a study corrects by them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<f64>,
}

/// A point's goals and their cost.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoalReport {
    /// In the goals' order.
    pub goals: Vec<GoalValue>,
    /// The sum of the goals' shares.
    pub cost: f64,
}

/// Values the client told, by name, for `told` measures.
pub type Told = BTreeMap<String, f64>;

/// `goal` scored on `values`, its measure's values; refused when there are
/// none or one is not a number.
pub fn score(goal: &Goal, values: &[f64]) -> Result<GoalValue, String> {
    if values.is_empty() {
        return Err("the measure has no values: no frequency in its band".into());
    }
    if values.iter().any(|value| !value.is_finite()) {
        return Err("the measure has a value that is not a finite number".into());
    }
    if !goal.weight.is_finite() || goal.weight < 0.0 {
        return Err(format!(
            "a weight of {} is not a finite number ≥ 0",
            goal.weight
        ));
    }
    let min = values.iter().copied().fold(f64::INFINITY, f64::min);
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let target = goal.target.value();
    if !target.is_finite() && !matches!(goal.operator, Operator::Minimize | Operator::Maximize) {
        return Err(format!("the target {:?} is not a number", goal.target));
    }
    let miss = |value: f64| match goal.operator {
        Operator::Below => (value - target).max(0.0),
        Operator::Above => (target - value).max(0.0),
        Operator::Equal => (value - target).abs(),
        Operator::Minimize | Operator::Maximize => 0.0,
    };
    let violation =
        (values.iter().map(|&value| miss(value).powi(2)).sum::<f64>() / values.len() as f64).sqrt();
    let cost = goal.weight
        * match goal.operator {
            Operator::Minimize => max,
            Operator::Maximize => -min,
            _ => violation * violation,
        };
    Ok(GoalValue {
        min,
        max,
        count: values.len(),
        violation,
        cost,
        values: values.to_vec(),
    })
}

/// `raw`, a coarse run's goals, scored again with each goal's values
/// shifted by what a finer run measured at another point, `fine` − `coarse`:
/// value by value where all three measured as many values, by the mean
/// difference otherwise. `None` where a report lacks its values.
pub fn corrected(
    goals: &[Goal],
    raw: &GoalReport,
    coarse: &GoalReport,
    fine: &GoalReport,
) -> Option<GoalReport> {
    let mean = |values: &[f64]| values.iter().sum::<f64>() / values.len() as f64;
    let mut scored = Vec::with_capacity(goals.len());
    for (index, goal) in goals.iter().enumerate() {
        let (raw, coarse, fine) = (
            &raw.goals.get(index)?.values,
            &coarse.goals.get(index)?.values,
            &fine.goals.get(index)?.values,
        );
        if raw.is_empty() || coarse.is_empty() || fine.is_empty() {
            return None;
        }
        let values: Vec<f64> = match raw.len() == coarse.len() && raw.len() == fine.len() {
            true => (0..raw.len())
                .map(|i| raw[i] + fine[i] - coarse[i])
                .collect(),
            false => {
                let shift = mean(fine) - mean(coarse);
                raw.iter().map(|value| value + shift).collect()
            }
        };
        scored.push(score(goal, &values).ok()?);
    }
    Some(report(scored))
}

/// Whether every goal holds a target, so a cost of 0 cannot be bettered.
pub fn targets_only(goals: &[Goal]) -> bool {
    !goals.is_empty()
        && goals.iter().all(|goal| {
            matches!(
                goal.operator,
                Operator::Below | Operator::Above | Operator::Equal
            )
        })
}

impl Goal {
    /// Its band and, where the measure's unit is a frequency, its target.
    fn frequencies(&mut self) -> (Option<&mut Band>, Option<&mut Number>) {
        match &mut self.measure {
            Measure::Network { band, .. } | Measure::FarField { band, .. } => (band.as_mut(), None),
            Measure::Resonance { band, quantity, .. } => {
                let target =
                    (*quantity == ResonanceQuantity::Frequency).then_some(&mut self.target);
                (band.as_mut(), target)
            }
            Measure::Told { .. } => (None, None),
        }
    }

    /// Whether a number of it is an expression.
    pub fn has_expressions(&self) -> bool {
        let band = |band: &Option<Band>| {
            band.as_ref().is_some_and(|band| {
                matches!(band.start, Number::Expression(_))
                    || matches!(band.end, Number::Expression(_))
            })
        };
        matches!(self.target, Number::Expression(_))
            || match &self.measure {
                Measure::Network { band: b, .. }
                | Measure::FarField { band: b, .. }
                | Measure::Resonance { band: b, .. } => band(b),
                Measure::Told { .. } => false,
            }
    }

    /// Its frequencies, numbers given in a unit `scale` Hz, in Hz; its
    /// expressions kept.
    pub fn in_hertz(&self, scale: f64) -> Goal {
        let mut goal = self.clone();
        let (band, target) = goal.frequencies();
        let numbers = band
            .into_iter()
            .flat_map(|band| [&mut band.start, &mut band.end])
            .chain(target);
        for number in numbers {
            if let Number::Value(value) = number {
                *value *= scale;
            }
        }
        goal
    }

    /// It with its expressions evaluated in `project` (a point's snapshot,
    /// its values applied), frequencies in Hz.
    pub fn evaluated(&self, project: &Project) -> Result<Goal, String> {
        let mut goal = self.clone();
        if !goal.has_expressions() {
            return Ok(goal);
        }
        let scale = project.units().si_factor(Quantity::Frequency);
        let mut engine = project.definition().expressions.clone();
        let mut evaluate = |source: &str| -> Result<f64, String> {
            let (id, _) = engine.create_expression(source.to_owned());
            engine.evaluate_pending();
            match engine
                .expression(id)
                .and_then(|expression| expression.evaluation())
            {
                Some(Ok(value)) if value.is_finite() => Ok(value),
                Some(Ok(value)) => Err(format!("`{source}` is {value}")),
                Some(Err(error)) => Err(format!("`{source}`: {error}")),
                None => Err(format!("`{source}` has no value")),
            }
        };
        let frequency_target = matches!(
            goal.measure,
            Measure::Resonance {
                quantity: ResonanceQuantity::Frequency,
                ..
            }
        );
        if let Number::Expression(source) = &goal.target {
            let value = evaluate(source)?;
            goal.target = Number::Value(if frequency_target {
                value * scale
            } else {
                value
            });
        }
        let (band, _) = goal.frequencies();
        if let Some(band) = band {
            for end in [&mut band.start, &mut band.end] {
                if let Number::Expression(source) = end {
                    *end = Number::Value(evaluate(source)? * scale);
                }
            }
        }
        Ok(goal)
    }
}

/// The goals' values and their cost.
pub fn report(goals: Vec<GoalValue>) -> GoalReport {
    let cost = goals.iter().map(|goal| goal.cost).sum();
    GoalReport { goals, cost }
}

/// The values of `samples` (frequency, value, by frequency) within `band`,
/// with those interpolated at its ends; all of them without a band.
pub fn in_band(samples: &[(f64, f64)], band: Option<Span>) -> Result<Vec<f64>, String> {
    let Some(band) = band else {
        return Ok(samples.iter().map(|&(_, value)| value).collect());
    };
    if !(band.start.is_finite() && band.end.is_finite() && band.start <= band.end) {
        return Err(format!(
            "the band {} to {} Hz is not a range",
            band.start, band.end
        ));
    }
    let at = |frequency: f64| -> Option<f64> {
        let next = samples.partition_point(|&(f, _)| f < frequency);
        match (next.checked_sub(1).map(|i| samples[i]), samples.get(next)) {
            (_, Some(&(f, value))) if f == frequency => Some(value),
            (Some((f0, v0)), Some(&(f1, v1))) => {
                Some(v0 + (v1 - v0) * (frequency - f0) / (f1 - f0))
            }
            _ => None,
        }
    };
    let mut values = Vec::new();
    let inside = samples
        .iter()
        .filter(|&&(f, _)| f > band.start && f < band.end)
        .map(|&(_, value)| value);
    values.extend(at(band.start));
    values.extend(inside);
    if band.end > band.start {
        values.extend(at(band.end));
    }
    if values.is_empty() {
        return Err(format!(
            "no stored frequency reaches the band {} to {} Hz",
            band.start, band.end
        ));
    }
    Ok(values)
}

/// A pattern `[theta, phi]` read at `theta`, `phi` (rad), interpolated
/// bilinearly between its angles; `phi` wraps around when the pattern
/// covers the whole turn (more than one phi), and a 2D pattern (one phi)
/// is read along theta alone, which then wraps.
pub fn pattern_at(
    pattern: &[f64],
    thetas: &[f64],
    phis: &[f64],
    theta: f64,
    phi: f64,
) -> Result<f64, String> {
    use std::f64::consts::TAU;
    let (nt, np) = (thetas.len(), phis.len());
    if nt == 0 || np == 0 || pattern.len() != nt * np {
        return Err("the pattern's angles do not match its values".into());
    }
    // Index and fraction along an axis; `turn` wraps it.
    let locate = |axis: &[f64], angle: f64, turn: bool| -> (usize, usize, f64) {
        let n = axis.len();
        if n == 1 {
            return (0, 0, 0.0);
        }
        let angle = if turn {
            angle.rem_euclid(TAU)
        } else {
            angle.clamp(axis[0], axis[n - 1])
        };
        let next = axis.partition_point(|&a| a <= angle);
        if next == 0 {
            return (0, 0, 0.0);
        }
        let i = next - 1;
        if next < n {
            let fraction = (angle - axis[i]) / (axis[next] - axis[i]);
            return (i, next, fraction);
        }
        if !turn {
            return (n - 1, n - 1, 0.0);
        }
        let span = axis[0] + TAU - axis[i];
        (i, 0, (angle - axis[i]) / span)
    };
    let two_d = np == 1;
    let (t0, t1, ft) = locate(thetas, theta, two_d);
    let (p0, p1, fp) = locate(phis, phi, true);
    let value = |t: usize, p: usize| pattern[t * np + p];
    let along = |p: usize| value(t0, p) + (value(t1, p) - value(t0, p)) * ft;
    Ok(along(p0) + (along(p1) - along(p0)) * fp)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn goal(operator: Operator, target: f64, weight: f64) -> Goal {
        Goal {
            measure: Measure::Told { name: "x".into() },
            operator,
            target: target.into(),
            weight,
        }
    }

    #[test]
    fn goals_score_their_misses_as_by_hand() {
        let values = [-12.0, -9.0, -7.0, -15.0];
        // Below −10 dB: misses 0, 1, 3, 0; RMS √(10/4).
        let below = score(&goal(Operator::Below, -10.0, 2.0), &values).unwrap();
        assert!((below.violation - 2.5f64.sqrt()).abs() < 1e-12);
        assert!((below.cost - 5.0).abs() < 1e-12);
        assert_eq!((below.min, below.max, below.count), (-15.0, -7.0, 4));
        // Above −10: misses 0, 0, 0, 5... and 2 for −12.
        let above = score(&goal(Operator::Above, -10.0, 1.0), &values).unwrap();
        assert!((above.cost - (4.0 + 25.0) / 4.0).abs() < 1e-12);
        let equal = score(&goal(Operator::Equal, -10.0, 1.0), &values).unwrap();
        assert!((equal.cost - (4.0 + 1.0 + 9.0 + 25.0) / 4.0).abs() < 1e-12);
        let minimize = score(&goal(Operator::Minimize, 0.0, 0.5), &values).unwrap();
        assert_eq!((minimize.violation, minimize.cost), (0.0, -3.5));
        let maximize = score(&goal(Operator::Maximize, 0.0, 1.0), &values).unwrap();
        assert_eq!(maximize.cost, 15.0);
        let total = report(vec![below, above]);
        assert!((total.cost - (5.0 + 29.0 / 4.0)).abs() < 1e-12);

        assert!(score(&goal(Operator::Below, 0.0, 1.0), &[]).is_err());
        assert!(score(&goal(Operator::Below, 0.0, 1.0), &[f64::NAN]).is_err());
        assert!(score(&goal(Operator::Below, 0.0, -1.0), &[1.0]).is_err());
    }

    #[test]
    fn a_coarse_report_is_corrected_by_a_fine_one() {
        let goals = [goal(Operator::Below, -10.0, 1.0)];
        let measured = |values: &[f64]| report(vec![score(&goals[0], values).unwrap()]);
        // At the verified point the coarse mesh read 2 and 1 dB low.
        let (coarse, fine) = (measured(&[-14.0, -12.0]), measured(&[-12.0, -11.0]));
        let raw = measured(&[-11.0, -13.0]);
        assert_eq!(raw.cost, 0.0);
        let corrected = corrected(&goals, &raw, &coarse, &fine).unwrap();
        assert_eq!(corrected.goals[0].values, [-9.0, -12.0]);
        assert!((corrected.cost - 0.5).abs() < 1e-12);
        // Counts that differ shift by the mean: 1.5 dB.
        let three = measured(&[-11.0, -13.0, -12.0]);
        let corrected = super::corrected(&goals, &three, &coarse, &fine).unwrap();
        assert_eq!(corrected.goals[0].values, [-9.5, -11.5, -10.5]);
        let mut bare = raw.clone();
        bare.goals[0].values.clear();
        assert!(super::corrected(&goals, &bare, &coarse, &fine).is_none());

        assert!(targets_only(&goals));
        assert!(!targets_only(&[goal(Operator::Minimize, 0.0, 1.0)]));
        assert!(!targets_only(&[]));
    }

    #[test]
    fn a_dual_band_impedance_goal_reads_as_written() {
        let goal: Goal = serde_json::from_str(
            r#"{"measure": {"type": "network", "parameters": "z", "row": 0, "column": 0,
                 "distance_from": {"re": 25, "im": 10}, "band": {"start": 2.4e9, "end": 2.4e9}},
                "operator": "below", "target": 2}"#,
        )
        .unwrap();
        let Measure::Network {
            distance_from,
            part,
            ..
        } = &goal.measure
        else {
            panic!("{goal:?}");
        };
        assert_eq!(*distance_from, Some(Complex::new(25.0, 10.0)));
        assert_eq!((*part, goal.weight), (Part::Db, 1.0));
    }

    #[test]
    fn a_band_takes_its_frequencies_and_its_ends() {
        let samples = [(1.0, 10.0), (2.0, 20.0), (3.0, 30.0), (4.0, 40.0)];
        let band = |start, end| Some(Span { start, end });
        assert_eq!(in_band(&samples, None).unwrap().len(), 4);
        assert_eq!(
            in_band(&samples, band(1.5, 3.0)).unwrap(),
            [15.0, 20.0, 30.0]
        );
        assert_eq!(in_band(&samples, band(2.5, 2.5)).unwrap(), [25.0]);
        assert_eq!(in_band(&samples, band(0.0, 1.5)).unwrap(), [10.0, 15.0]);
        assert!(in_band(&samples, band(5.0, 6.0)).is_err());
        assert!(in_band(&samples, band(3.0, 2.0)).is_err());
    }

    #[test]
    fn a_pattern_is_read_between_its_angles() {
        use std::f64::consts::{FRAC_PI_2, PI};
        // θ 0, π/2, π; φ 0, π/2, π, 3π/2: the value is 10 θ-index + φ-index.
        let thetas = [0.0, FRAC_PI_2, PI];
        let phis = [0.0, FRAC_PI_2, PI, 3.0 * FRAC_PI_2];
        let pattern: Vec<f64> = (0..3)
            .flat_map(|t| (0..4).map(move |p| (10 * t + p) as f64))
            .collect();
        let at = |theta: f64, phi: f64| pattern_at(&pattern, &thetas, &phis, theta, phi).unwrap();
        assert_eq!(at(FRAC_PI_2, PI), 12.0);
        assert!((at(FRAC_PI_2 / 2.0, FRAC_PI_2 / 2.0) - 5.5).abs() < 1e-12);
        // Between 3π/2 and 2π, φ wraps to the first column: 13 to 10.
        assert!((at(FRAC_PI_2, 7.0 * PI / 4.0) - 11.5).abs() < 1e-12);
        assert!((at(FRAC_PI_2, -PI / 4.0) - 11.5).abs() < 1e-12);

        // 2D: one φ, θ over the whole turn.
        let thetas = [0.0, FRAC_PI_2, PI, 3.0 * FRAC_PI_2];
        let pattern = [0.0, 1.0, 2.0, 3.0];
        let at = |theta: f64| pattern_at(&pattern, &thetas, &[0.0], theta, 0.0).unwrap();
        assert!((at(7.0 * PI / 4.0) - 1.5).abs() < 1e-12);
        assert!((at(PI / 4.0) - 0.5).abs() < 1e-12);
    }
}
