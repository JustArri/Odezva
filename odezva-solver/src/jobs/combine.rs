//! Combining a job's runs linearly, as if their terminals had been solved
//! together: each run scaled by its drive's amplitude and delayed by its
//! delay. See `book/src/design/simultaneous.md`, "Combining runs".

use super::{
    Combination, JobSpec,
    network::renormalize,
    packed::Packed,
    results::{
        Array, ArrayData, Complex, FieldSnapshot, OutputData, OutputResult, PortSignals, Results,
        Spectrum, TimeSignal,
    },
    solver::{JobError, RunContext, SolverError},
};
use crate::{
    data::{
        excitation::Terminal,
        model::Model,
        output::{MonitorField, OutputKind},
        signal::SignalId,
    },
    jobs::{Phase, Progress},
    recording::{PortWaves, energy_array, port_results, spectral, tdr_array, wave_unit},
    waveform::Waveform,
};
use std::f64::consts::PI;

/// One drive, evaluated: its terminal, amplitude, delay (s) and signal.
struct Drive {
    terminal: Terminal,
    amplitude: f64,
    delay: f64,
    signal: SignalId,
}

/// Combines `source`, the results of the job `spec` describes, as
/// `combination` asks.
pub fn combine(
    spec: &JobSpec,
    combination: &Combination,
    source: Results<Array>,
    context: &mut RunContext,
) -> Result<Results<Array>, JobError> {
    context.report(Progress::new(Phase::PostProcessing));
    let (model, setup) = spec.combination_model(combination)?;
    let failed = |message: String| JobError::Solver(SolverError::Failed(message));
    let setup = model
        .setups
        .iter()
        .find(|entry| entry.id == setup)
        .expect("combination_model adds the setup");
    let simultaneous = setup.setup.simultaneous().expect("a joint setup");
    let delays = model.drive_delays(&setup.setup).map_err(failed)?;
    let mut drives = Vec::new();
    for (drive, delay) in simultaneous.drives.iter().zip(delays) {
        let excitation = model.excitation(drive.terminal()).ok_or_else(|| {
            failed(format!(
                "excitation {} is not in the model",
                drive.terminal()
            ))
        })?;
        let amplitude = drive
            .amplitude
            .as_ref()
            .map_or(Some(1.0), |value| value.constant())
            .ok_or_else(|| failed("a drive's amplitude must be constant".into()))?;
        drives.push(Drive {
            terminal: drive.terminal(),
            amplitude,
            delay,
            signal: excitation.signal,
        });
    }
    let reference = simultaneous.reference_signal.unwrap_or(drives[0].signal);
    let mut spectra = Spectra::new(spec, &model, reference);

    let mut results = Results::default();
    for output in &model.outputs {
        context.check()?;
        let runs: Vec<_> = source
            .outputs
            .iter()
            .filter(|result| result.output == output.id && result.copy == output.copy)
            .collect();
        let mut skip = |why: &str| {
            results
                .warnings
                .push(format!("'{}' is left out: {why}", output.name));
        };
        if runs.is_empty() {
            continue;
        }
        let data = if let OutputKind::SParameters { .. } = output.kind {
            let Some(OutputData::SMatrix(matrix)) = runs.first().map(|result| &result.data) else {
                skip("the job has no S-matrix for it");
                continue;
            };
            match s_parameters(matrix, &drives, &mut spectra, &model).map_err(failed)? {
                Ok(data) => data,
                Err(why) => {
                    skip(&why);
                    continue;
                }
            }
        } else {
            // One run per drive, in the drives' order.
            let per_drive: Option<Vec<&OutputData<Array>>> = drives
                .iter()
                .map(|drive| {
                    runs.iter()
                        .find(|result| result.terminal == Some(drive.terminal))
                        .map(|result| &result.data)
                })
                .collect();
            let Some(per_drive) = per_drive else {
                skip("the job has no result of it for every drive");
                continue;
            };
            let power_flow = matches!(
                output.kind,
                OutputKind::FieldMonitor {
                    field: MonitorField::PowerFlow,
                    ..
                }
            );
            match combine_data(&per_drive, &drives, &mut spectra, power_flow).map_err(failed)? {
                Ok(data) => data,
                Err(why) => {
                    skip(&why);
                    continue;
                }
            }
        };
        results.outputs.push(OutputResult {
            output: output.id,
            name: output.name.clone(),
            copy: output.copy,
            terminal: None,
            point: None,
            data,
        });
    }
    for warning in &results.warnings {
        tracing::warn!("{warning}");
    }
    Ok(results)
}

/// Each drive's factor at `frequencies`: its amplitude, its delay's phase,
/// and its signal's spectrum over the reference signal's.
struct Spectra<'a> {
    spec: &'a JobSpec,
    model: &'a Model,
    reference: SignalId,
}

impl<'a> Spectra<'a> {
    fn new(spec: &'a JobSpec, model: &'a Model, reference: SignalId) -> Self {
        Self {
            spec,
            model,
            reference,
        }
    }

    /// Per drive, its factor at each of `frequencies`, Hz.
    fn factors(
        &mut self,
        drives: &[Drive],
        frequencies: &[f64],
    ) -> Result<Vec<Vec<Complex>>, String> {
        let reference = self.spectrum(self.reference, frequencies)?;
        drives
            .iter()
            .map(|drive| {
                let ratio = match drive.signal == self.reference {
                    true => None,
                    false => Some(self.spectrum(drive.signal, frequencies)?),
                };
                Ok(frequencies
                    .iter()
                    .enumerate()
                    .map(|(k, &f)| {
                        let shift = Complex::cis(-2.0 * PI * f * drive.delay) * drive.amplitude;
                        match &ratio {
                            Some(spectrum) => shift * spectrum[k] / reference[k],
                            None => shift,
                        }
                    })
                    .collect())
            })
            .collect()
    }

    /// The Fourier transform of `signal` at `frequencies`, sampled finely
    /// enough for the highest.
    fn spectrum(&self, signal: SignalId, frequencies: &[f64]) -> Result<Vec<Complex>, String> {
        let mut waveform = Waveform::of_model(&self.spec.project, self.model, signal)?;
        let end = waveform.end();
        let highest = frequencies.iter().copied().fold(0.0, f64::max);
        if !end.is_finite() || highest <= 0.0 {
            return Err(format!(
                "signal {signal} has no finite spectrum to combine with"
            ));
        }
        let dt = 1.0 / (40.0 * highest);
        let samples = (end / dt).ceil() as usize + 1;
        if samples > 10_000_000 {
            return Err(format!("signal {signal} is too long to transform"));
        }
        let mut dft = spectral::Dft::new(frequencies, 0.0, dt);
        for n in 0..samples {
            dft.add(waveform.value(n as f64 * dt)?);
        }
        Ok(dft.sums().iter().map(|&sum| sum * dt).collect())
    }
}

type Combined = Result<Result<OutputData<Array>, String>, String>;

/// Σ cⱼ Xⱼ over complex arrays of one shape, cⱼ per frequency index
/// `at(k)` of the array's flat index `k`.
fn weighted(
    arrays: &[&Array],
    factors: &[Vec<Complex>],
    at: impl Fn(usize) -> usize,
) -> Result<Array, String> {
    let first = arrays[0];
    let mut values = vec![Complex::ZERO; first.data.len()];
    for (array, factor) in arrays.iter().zip(factors) {
        let Some(data) = array.data.complex_values() else {
            return Err("expected complex values".into());
        };
        if array.shape != first.shape {
            return Err("the runs' arrays differ in shape".into());
        }
        for (k, (sum, &value)) in values.iter_mut().zip(data.iter()).enumerate() {
            *sum += value * factor[at(k)];
        }
    }
    // Packed as the runs' were.
    let data = match &first.data {
        ArrayData::Packed(packed) => ArrayData::Packed(Packed::of(
            &ArrayData::Complex(values),
            packed.encoding,
            packed.frame,
        )),
        _ => ArrayData::Complex(values),
    };
    Ok(Array::new(first.shape.clone(), &first.unit, data))
}

fn real(array: &Array) -> Result<&[f64], String> {
    match &array.data {
        ArrayData::Real(values) => Ok(values),
        _ => Err("expected real values".into()),
    }
}

/// A spectrum's combination, over its own frequencies.
fn combine_spectra(
    spectra: &[&Spectrum<Array>],
    drives: &[Drive],
    factors: &mut Spectra,
) -> Result<Spectrum<Array>, String> {
    let frequencies = real(&spectra[0].frequencies)?.to_vec();
    let factors = factors.factors(drives, &frequencies)?;
    let values: Vec<_> = spectra.iter().map(|spectrum| &spectrum.values).collect();
    Ok(Spectrum {
        values: weighted(&values, &factors, |k| k)?,
        frequencies: Array::real("Hz", frequencies),
    })
}

/// One output's per-drive results, combined; `Ok(Err(why))` when it cannot
/// be.
fn combine_data(
    runs: &[&OutputData<Array>],
    drives: &[Drive],
    spectra: &mut Spectra,
    power_flow: bool,
) -> Combined {
    match runs[0] {
        OutputData::TimeSignal(_) => {
            let signals: Vec<&TimeSignal<Array>> = runs
                .iter()
                .filter_map(|data| match data {
                    OutputData::TimeSignal(signal) => Some(signal),
                    _ => None,
                })
                .collect();
            Ok(Ok(OutputData::TimeSignal(combine_time_signals(
                &signals, drives, spectra,
            )?)))
        }
        OutputData::Spectrum(_) => {
            let list: Vec<&Spectrum<Array>> = runs
                .iter()
                .filter_map(|data| match data {
                    OutputData::Spectrum(spectrum) => Some(spectrum),
                    _ => None,
                })
                .collect();
            Ok(Ok(OutputData::Spectrum(combine_spectra(
                &list, drives, spectra,
            )?)))
        }
        OutputData::FieldSnapshot(first) => {
            if power_flow {
                return Ok(Err("power flow is quadratic in the fields".into()));
            }
            let snapshots: Vec<&FieldSnapshot<Array>> = runs
                .iter()
                .filter_map(|data| match data {
                    OutputData::FieldSnapshot(snapshot) => Some(snapshot),
                    _ => None,
                })
                .collect();
            let factors = spectra.factors(drives, &[first.frequency])?;
            let component = |pick: fn(&FieldSnapshot<Array>) -> &Array| {
                let arrays: Vec<_> = snapshots.iter().map(|snapshot| pick(snapshot)).collect();
                weighted(&arrays, &factors, |_| 0)
            };
            Ok(Ok(OutputData::FieldSnapshot(FieldSnapshot {
                frequency: first.frequency,
                grid: first.grid.clone(),
                x: component(|snapshot| &snapshot.x)?,
                y: component(|snapshot| &snapshot.y)?,
                z: component(|snapshot| &snapshot.z)?,
            })))
        }
        OutputData::FieldSeries(_) | OutputData::ScalarSeries(_) => Ok(Err(
            "field series are sampled too sparsely to delay; combine a joint run's instead".into(),
        )),
        OutputData::ScalarSnapshot(_) => Ok(Err(
            "an energy or loss density is quadratic in the fields; solve the drives together \
             for one"
                .into(),
        )),
        OutputData::FarField(_) => Ok(Err(
            "a far field's gain and directivity are quadratic in the fields; solve the drives \
             together for one"
                .into(),
        )),
        OutputData::EnergyBalance(_) => Ok(Err(
            "an energy balance is quadratic in the fields; solve the drives together for one"
                .into(),
        )),
        OutputData::PortSignals(_) => {
            let list: Vec<&PortSignals<Array>> = runs
                .iter()
                .filter_map(|data| match data {
                    OutputData::PortSignals(signals) => Some(signals),
                    _ => None,
                })
                .collect();
            Ok(Ok(OutputData::PortSignals(combine_port_signals(
                &list, drives,
            )?)))
        }
        OutputData::SMatrix(_) | OutputData::ActiveSParameters(_) => {
            Ok(Err("unexpected result kind".into()))
        }
    }
}

/// Probe signals: the time series summed with each delayed by linear
/// interpolation, the spectrum and the absolute spectrum combined.
fn combine_time_signals(
    signals: &[&TimeSignal<Array>],
    drives: &[Drive],
    spectra: &mut Spectra,
) -> Result<TimeSignal<Array>, String> {
    let first = signals[0];
    let step = first.step;
    if signals
        .iter()
        .any(|signal| (signal.step - step).abs() > 1e-9 * step || signal.start != first.start)
    {
        return Err("the runs were sampled differently".into());
    }
    let mut series = Vec::with_capacity(signals.len());
    for signal in signals {
        series.push(real(&signal.values)?);
    }
    let values = delayed_sum(&series, drives, step);
    let length = values.len();
    let spectrum = match signals
        .iter()
        .map(|signal| signal.spectrum.as_ref())
        .collect::<Option<Vec<_>>>()
    {
        Some(list) => Some(combine_spectra(&list, drives, spectra)?),
        None => None,
    };
    // The absolute spectra need no signal ratio: only amplitude and delay.
    let band = match signals
        .iter()
        .map(|signal| signal.band.as_ref())
        .collect::<Option<Vec<_>>>()
    {
        Some(list) => {
            let frequencies = real(&list[0].frequencies)?.to_vec();
            let factors = absolute_factors(drives, &frequencies);
            let arrays: Vec<_> = list.iter().map(|band| &band.values).collect();
            Some(Spectrum {
                values: weighted(&arrays, &factors, |k| k)?,
                frequencies: Array::real("Hz", frequencies),
            })
        }
        None => None,
    };
    Ok(TimeSignal {
        start: first.start,
        step,
        values: Array::new(vec![length], &first.values.unit, ArrayData::Real(values)),
        spectrum,
        band,
        conversion: None,
    })
}

/// F-parameters and active S-parameters from the S-matrix: the incident
/// waves are the drives' factors, the outgoing ones b = S a with S against
/// each port's own wave impedance.
fn s_parameters(
    matrix: &super::results::SMatrix<Array>,
    drives: &[Drive],
    spectra: &mut Spectra,
    model: &Model,
) -> Combined {
    let n = matrix.terminals.len();
    if !matrix.driven.is_empty() {
        return Ok(Err(
            "the job is a part of a split job, with only some of the S-matrix's columns".into(),
        ));
    }
    if matrix.wave_impedances.len() != n {
        return Ok(Err(
            "the job's S-matrix lacks the ports' wave impedances; rerun it".into(),
        ));
    }
    if let Some(drive) = drives
        .iter()
        .find(|drive| !matrix.terminals.contains(&drive.terminal))
    {
        return Ok(Err(format!(
            "excitation {} mode {} is not one of its ports, so its waves at the ports are \
             unknown",
            drive.terminal.excitation,
            drive.terminal.mode + 1
        )));
    }
    let frequencies = real(&matrix.frequencies)?.to_vec();
    let factors = spectra.factors(drives, &frequencies)?;
    let ArrayData::Complex(values) = &matrix.values.data else {
        return Err("expected a complex S-matrix".into());
    };
    let count = frequencies.len();
    let own: Vec<Vec<f64>> = (0..count).map(|k| matrix.own_at(k)).collect();
    let references: Vec<Vec<f64>> = (0..count).map(|k| matrix.references_at(k)).collect();
    let mut incident: Vec<Option<Vec<Complex>>> = vec![None; n];
    for (drive, factor) in drives.iter().zip(&factors) {
        let j = matrix
            .terminals
            .iter()
            .position(|terminal| *terminal == drive.terminal)
            .expect("checked above");
        // A drive's wave is set at the port; its reference plane sees it
        // earlier or later.
        let phases = match &matrix.reference_phases {
            Some(phases) => Some(real(phases)?),
            None => None,
        };
        incident[j] = Some(
            factor
                .iter()
                .enumerate()
                .map(|(k, &a)| {
                    let phase = phases.map_or(0.0, |phases| phases[k * n + j]);
                    a * Complex::cis(phase)
                })
                .collect(),
        );
    }
    let mut outgoing = vec![vec![Complex::ZERO; count]; n];
    for k in 0..count {
        // Back from the reference impedances to the ports' own.
        let s = renormalize(&values[k * n * n..(k + 1) * n * n], &references[k], &own[k]);
        for (i, row) in outgoing.iter_mut().enumerate() {
            for (j, a) in incident.iter().enumerate() {
                if let Some(a) = a {
                    row[k] += s[i * n + j] * a[k];
                }
            }
        }
    }
    let ports = matrix
        .terminals
        .iter()
        .enumerate()
        .map(|(i, &terminal)| PortWaves {
            terminal,
            eta: own.iter().map(|own| own[i]).collect(),
            reference: references.iter().map(|references| references[i]).collect(),
            reported: matrix.reference_impedances[i],
            incident: incident[i].clone(),
            outgoing: outgoing[i].clone(),
        })
        .collect();
    Ok(Ok(port_results(
        frequencies,
        ports,
        wave_unit(model.domain.dimension),
    )))
}

/// Each drive's amplitude and delay at `frequencies`, for absolute spectra.
fn absolute_factors(drives: &[Drive], frequencies: &[f64]) -> Vec<Vec<Complex>> {
    drives
        .iter()
        .map(|drive| {
            frequencies
                .iter()
                .map(|&f| Complex::cis(-2.0 * PI * f * drive.delay) * drive.amplitude)
                .collect()
        })
        .collect()
}

/// Σ Aⱼ xⱼ(t − τⱼ) over runs sampled every `step`, each delayed by linear
/// interpolation and zero outside its run.
fn delayed_sum(series: &[&[f64]], drives: &[Drive], step: f64) -> Vec<f64> {
    let length = series
        .iter()
        .zip(drives)
        .map(|(values, drive)| values.len() + (drive.delay / step).ceil() as usize)
        .max()
        .unwrap_or(0);
    let mut values = vec![0.0; length];
    for (run, drive) in series.iter().zip(drives) {
        let shift = drive.delay / step;
        for (n, sum) in values.iter_mut().enumerate() {
            let at = n as f64 - shift;
            if at < 0.0 {
                continue;
            }
            let (index, fraction) = (at.floor() as usize, at.fract());
            let Some(&before) = run.get(index) else {
                continue;
            };
            let after = run.get(index + 1).copied().unwrap_or(0.0);
            *sum += drive.amplitude * (before + fraction * (after - before));
        }
    }
    values
}

/// Port signals: each port's waves delayed and summed, the absolute
/// spectra by amplitude and delay.
fn combine_port_signals(
    runs: &[&PortSignals<Array>],
    drives: &[Drive],
) -> Result<PortSignals<Array>, String> {
    let first = runs[0];
    let step = first.step;
    if runs.iter().any(|run| {
        (run.step - step).abs() > 1e-9 * step
            || run.start != first.start
            || run.terminals != first.terminals
    }) {
        return Err("the runs were sampled differently".into());
    }
    let n = first.terminals.len();
    let combine = |pick: fn(&PortSignals<Array>) -> &Array| -> Result<Array, String> {
        let mut columns = Vec::with_capacity(n);
        for i in 0..n {
            let mut series = Vec::with_capacity(runs.len());
            for run in runs {
                let values = real(pick(run))?;
                series.push(
                    values
                        .iter()
                        .skip(i)
                        .step_by(n)
                        .copied()
                        .collect::<Vec<_>>(),
                );
            }
            let slices: Vec<&[f64]> = series.iter().map(Vec::as_slice).collect();
            columns.push(delayed_sum(&slices, drives, step));
        }
        let times = columns.iter().map(Vec::len).max().unwrap_or(0);
        let mut values = vec![0.0; times * n];
        for (i, column) in columns.iter().enumerate() {
            for (t, &value) in column.iter().enumerate() {
                values[t * n + i] = value;
            }
        }
        Ok(Array::new(
            vec![times, n],
            &pick(first).unit,
            ArrayData::Real(values),
        ))
    };
    let frequencies = real(&first.frequencies)?.to_vec();
    let factors = absolute_factors(drives, &frequencies);
    let spectrum = |pick: fn(&PortSignals<Array>) -> &Array| {
        let arrays: Vec<&Array> = runs.iter().map(|run| pick(run)).collect();
        weighted(&arrays, &factors, |k| k / n)
    };
    let incident = combine(|run| &run.incident)?;
    let outgoing = combine(|run| &run.outgoing)?;
    let incident_spectrum = spectrum(|run| &run.incident_spectrum)?;
    let outgoing_spectrum = spectrum(|run| &run.outgoing_spectrum)?;
    Ok(PortSignals {
        terminals: first.terminals.clone(),
        reference_impedances: first.reference_impedances.clone(),
        start: first.start,
        step,
        tdr_impedance: tdr_array(&incident, &outgoing, &first.reference_impedances),
        incident,
        outgoing,
        frequencies: Array::real("Hz", frequencies.clone()),
        incident_energy: energy_array(&incident_spectrum),
        outgoing_energy: energy_array(&outgoing_spectrum),
        incident_spectrum,
        outgoing_spectrum,
    })
}
