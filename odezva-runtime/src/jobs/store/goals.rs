//! Goals measured from a job's stored results.

use super::{
    JobStore, Owner, ResonanceRequest, StoreError, StoredSMatrix, check_point, impedances,
};
use crate::jobs::{
    JobId,
    goals::{
        Goal, GoalReport, Measure, Pattern, ResonanceQuantity, Told, in_band, pattern_at, report,
        score,
    },
    network::{NetworkParameters, convert_each},
    results::{ArrayData, OutputData},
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
        let values = goals
            .iter()
            .enumerate()
            .map(|(index, goal)| {
                let failed =
                    |message: String| StoreError::Invalid(format!("goal {index}: {message}"));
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
                if to.is_some() && *parameters != NetworkParameters::S {
                    return Err(StoreError::Invalid(
                        "reference impedances apply to S-parameters only".into(),
                    ));
                }
                let converted = convert_each(&values, &references, *parameters, to.as_deref());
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
                in_band(&samples, *band).map_err(StoreError::Invalid)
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
                in_band(&samples, *band).map_err(StoreError::Invalid)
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
                    band_start: band.map(|band| band.start),
                    band_end: band.map(|band| band.end),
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
