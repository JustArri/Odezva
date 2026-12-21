//! Goals measured from a job's stored results.

use super::{
    JobStore, Owner, ResonanceRequest, StoreError, StoredSMatrix, check_point, impedances, to_loads,
};
use crate::jobs::{
    JobId,
    goals::{
        Band, Goal, GoalReport, Measure, Pattern, ResonanceQuantity, Told, in_band, pattern_at,
        report, score,
    },
    network::{NetworkParameters, convert_each, power_waves},
    results::{ArrayData, Complex, OutputData},
};

impl JobStore {
    /// `goals` measured on job `id`'s results (in a sweep job, point
    /// `point`'s), `told` giving the values of `told` measures, and the
    /// cost they add up to.
    pub fn goals(
        &self,
        id: JobId,
        point: Option<usize>,
        goals: &[Goal],
        told: &Told,
    ) -> Result<GoalReport, StoreError> {
        // Expressions take the values of the job's own point.
        let spec;
        let project = match goals.iter().any(Goal::has_expressions) {
            false => None,
            true if point.is_some() => {
                return Err(StoreError::Invalid(
                    "goals with expressions are measured on a point's own job, not a sweep's"
                        .into(),
                ));
            }
            true => {
                spec = self.spec(id)?;
                Some(
                    spec.project()
                        .map_err(|error| StoreError::Invalid(error.to_string()))?,
                )
            }
        };
        let values = goals
            .iter()
            .enumerate()
            .map(|(index, goal)| {
                let failed =
                    |message: String| StoreError::Invalid(format!("goal {index}: {message}"));
                let evaluated;
                let goal = match &project {
                    Some(project) => {
                        evaluated = goal.evaluated(project).map_err(failed)?;
                        &evaluated
                    }
                    None => goal,
                };
                let values = self
                    .measure(id, point, &goal.measure, told)
                    .map_err(|error| match error {
                        StoreError::Invalid(message) => failed(message),
                        other => other,
                    })?;
                score(goal, &values).map_err(failed)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(report(values))
    }

    /// The values `measure` takes on job `id`'s results.
    fn measure(
        &self,
        id: JobId,
        point: Option<usize>,
        measure: &Measure,
        told: &Told,
    ) -> Result<Vec<f64>, StoreError> {
        match measure {
            Measure::Network {
                output,
                parameters,
                row,
                column,
                reference_impedances,
                load_impedances,
                distance_from,
                part,
                band,
            } => {
                let output = match output {
                    Some(output) => *output,
                    None => self.only_s_matrix(id, point)?,
                };
                let StoredSMatrix {
                    matrix,
                    values,
                    frequencies,
                    references,
                } = self.s_matrix(id, output, point)?;
                let n = matrix.terminals.len();
                if *row >= n || *column >= n {
                    return Err(StoreError::Invalid(format!(
                        "S{}{} is out of range: the S-matrix has {n} terminals",
                        row + 1,
                        column + 1
                    )));
                }
                let to = impedances(reference_impedances.as_deref(), n)?;
                let load = loads(load_impedances.as_deref(), n)?;
                if (to.is_some() || load.is_some()) && *parameters != NetworkParameters::S {
                    return Err(StoreError::Invalid(
                        "reference and load impedances apply to S-parameters only".into(),
                    ));
                }
                if to.is_some() && load.is_some() {
                    return Err(StoreError::Invalid(
                        "give reference impedances or load impedances, not both".into(),
                    ));
                }
                // Without either, S is referred to the ports' own loads.
                let own = match (&to, &load, parameters) {
                    (None, None, NetworkParameters::S) => {
                        self.load_impedances(id, output, &matrix)?
                    }
                    _ => None,
                };
                let converted = match (&load, own) {
                    (Some(load), _) => values
                        .chunks(n * n)
                        .zip(&references)
                        .flat_map(|(s, reference)| power_waves(s, reference, load))
                        .collect(),
                    (None, Some(own)) => to_loads(&values, &references, &own, n),
                    (None, None) => convert_each(&values, &references, *parameters, to.as_deref()),
                };
                let samples: Vec<(f64, f64)> = frequencies
                    .iter()
                    .enumerate()
                    .map(|(f, &frequency)| {
                        let value = converted[f * n * n + row * n + column];
                        let measured = match distance_from {
                            Some(target) => (value - *target).abs(),
                            None => part.of(value),
                        };
                        (frequency, measured)
                    })
                    .collect();
                in_band(&samples, band.as_ref().map(Band::span)).map_err(StoreError::Invalid)
            }
            Measure::FarField {
                output,
                theta,
                phi,
                quantity,
                band,
            } => {
                let index = self.results(id)?;
                check_point(&index, point)?;
                let owner = Owner::Output(*output);
                let real = |dataset: &str| -> Result<Vec<f64>, StoreError> {
                    match self.dataset(id, &owner, dataset)?.data {
                        ArrayData::Real(values) => Ok(values),
                        _ => Err(StoreError::Invalid(format!("'{dataset}' is not real"))),
                    }
                };
                let mut samples = Vec::new();
                for result in index
                    .outputs
                    .iter()
                    .filter(|result| result.output == *output && result.point == point)
                {
                    let OutputData::FarField(field) = &result.data else {
                        continue;
                    };
                    let pattern = match quantity {
                        Pattern::Directivity => Some(&field.directivity),
                        Pattern::Gain => field.gain.as_ref(),
                        Pattern::RealizedGain => field.realized_gain.as_ref(),
                    }
                    .ok_or_else(|| {
                        StoreError::Invalid(format!(
                            "output {output} has no {quantity:?} pattern: the run's drives give none"
                        ))
                    })?;
                    let value = pattern_at(
                        &real(&pattern.dataset)?,
                        &real(&field.theta.dataset)?,
                        &real(&field.phi.dataset)?,
                        theta.to_radians(),
                        phi.to_radians(),
                    )
                    .map_err(StoreError::Invalid)?;
                    samples.push((field.frequency, 10.0 * value.max(1e-30).log10()));
                }
                if samples.is_empty() {
                    return Err(StoreError::Invalid(format!(
                        "output {output} has no far-field result"
                    )));
                }
                samples.sort_by(|a, b| a.0.total_cmp(&b.0));
                in_band(&samples, band.as_ref().map(Band::span)).map_err(StoreError::Invalid)
            }
            Measure::Resonance {
                output,
                dataset,
                column,
                band,
                quantity,
            } => {
                let request = ResonanceRequest {
                    dataset: dataset.clone(),
                    column: *column,
                    band_start: band.as_ref().map(|band| band.start.value()),
                    band_end: band.as_ref().map(|band| band.end.value()),
                    window_start: None,
                    point,
                };
                let found = self.resonances(id, *output, &request)?;
                // The strongest: the largest amplitude, or where none is
                // measured, the slowest decay.
                let strongest = found
                    .resonances
                    .iter()
                    .max_by(|a, b| match (a.amplitude, b.amplitude) {
                        (Some(a), Some(b)) => a.total_cmp(&b),
                        _ => b.decay_rate.total_cmp(&a.decay_rate),
                    })
                    .ok_or_else(|| {
                        StoreError::Invalid(format!("output {output} has no resonance in the band"))
                    })?;
                Ok(vec![match quantity {
                    ResonanceQuantity::Frequency => strongest.frequency,
                    ResonanceQuantity::Q => strongest.q,
                }])
            }
            Measure::Told { name } => told
                .get(name)
                .map(|&value| vec![value])
                .ok_or_else(|| StoreError::Invalid(format!("no value told for '{name}'"))),
        }
    }

    /// The job's single S-matrix output, for goals that name none.
    fn only_s_matrix(
        &self,
        id: JobId,
        point: Option<usize>,
    ) -> Result<crate::data::output::OutputId, StoreError> {
        let index = self.results(id)?;
        check_point(&index, point)?;
        let mut outputs: Vec<_> = index
            .outputs
            .iter()
            .filter(|result| result.point == point && matches!(result.data, OutputData::SMatrix(_)))
            .map(|result| result.output)
            .collect();
        outputs.dedup();
        match outputs.as_slice() {
            [output] => Ok(*output),
            [] => Err(StoreError::Invalid("the job has no S-matrix".into())),
            _ => Err(StoreError::Invalid(
                "the job has several S-matrices: name the output".into(),
            )),
        }
    }
}

/// The complex impedances `given` for `count` terminals: one per terminal,
/// or one for all, each with a positive real part.
fn loads(given: Option<&[Complex]>, count: usize) -> Result<Option<Vec<Complex>>, StoreError> {
    let Some(given) = given else {
        return Ok(None);
    };
    let loads = match given.len() {
        1 => vec![given[0]; count],
        n if n == count => given.to_vec(),
        n => {
            return Err(StoreError::Invalid(format!(
                "{n} load impedances for {count} terminals; give one per terminal or one for all"
            )));
        }
    };
    if let Some(bad) = loads
        .iter()
        .find(|z| !(z.re.is_finite() && z.im.is_finite() && z.re > 0.0))
    {
        return Err(StoreError::Invalid(format!(
            "load impedance {} {:+} j Ω needs a positive real part",
            bad.re, bad.im
        )));
    }
    Ok(Some(loads))
}
