//! The waves at the exits: S-matrix columns and their assembly, and the
//! diagnostics of the port signals and the injected signal.

use super::{
    Column, ExitKind, Fields, Incident, Plan,
    spectral::{self, Dft},
};
use crate::{
    data::{
        capability::DiagnosticSpec,
        excitation::{ExcitationId, Terminal},
    },
    jobs::results::{
        ActiveSParameters, Array, ArrayData, Complex, DiagnosticResult, OutputData, SMatrix,
    },
};
use std::collections::HashMap;

pub const PORT_SIGNALS: &str = "port_signals";
pub const EXCITATION: &str = "excitation";

pub(super) fn specs() -> Vec<DiagnosticSpec> {
    vec![
        DiagnosticSpec::new(
            PORT_SIGNALS,
            "Port signals",
            true,
            "one value per step per port mode",
            "The incident wave and each port mode's outgoing wave at every step, before any \
             Fourier transform.",
        ),
        DiagnosticSpec::new(
            EXCITATION,
            "Excitation",
            true,
            "one value per step",
            "The incident field as injected at every step, and its spectrum.",
        ),
    ]
}

/// The excited port mode's exit, if the run excites one.
fn excited(plan: &Plan, terminal: Terminal) -> Option<usize> {
    plan.port_exits()
        .find(|(_, port, _)| *port == terminal)
        .map(|(index, _, _)| index)
}

/// The incident power wave for a signal of 1: `a = E/√η`; 0 for a source.
fn unit_wave(incident: Incident) -> f64 {
    match incident {
        Incident::Wave { amplitude, eta } => amplitude / eta.sqrt(),
        Incident::Source { .. } => 0.0,
    }
}

/// The power a wave brings in for a signal of 1, at every frequency.
fn incoming_wave(incident: Incident, count: usize) -> Vec<f64> {
    let a = unit_wave(incident);
    vec![0.5 * a * a; count]
}

/// One drive of a run as the recording sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drive {
    pub terminal: Terminal,
    pub incident: Incident,
}

/// Per step: the incident E of each driven port mode, and each port mode's
/// outgoing one (b √η).
struct PortSignals {
    incident: Vec<(Terminal, Vec<f64>)>,
    outgoing: Vec<Vec<f64>>,
}

/// What one drive brought in.
struct Driven {
    drive: Drive,
    /// Its port mode's exit, if it drives one.
    exit: Option<usize>,
    /// Its value at E's steps: the signal times its amplitude, delayed.
    values: Dft,
    /// A source's voltage at each step and current over it, and the
    /// voltage at the step before.
    delivered: Option<([Dft; 2], f64)>,
    /// Its injected value per step, for the excitation diagnostic.
    series: Option<Vec<f64>>,
}

pub(super) struct TimeWaves {
    drives: Vec<Driven>,
    dt: f64,
    /// The reference signal's DFT at E's steps.
    signal: Dft,
    outgoing: Vec<f64>,
    dfts: Vec<Dft>,
    /// Σ a² dt, or Σ V I dt of sources, of every drive, and Σ b² dt per
    /// exit.
    injected: f64,
    energies: Vec<f64>,
    /// Per S-parameter conversion, each port mode's outgoing wave at its
    /// shifted frequencies.
    conversions: Vec<Vec<Dft>>,
    port_signals: Option<PortSignals>,
}

impl TimeWaves {
    pub fn new(plan: &Plan, drives: &[Drive], dt: f64) -> Self {
        let signal = Dft::new(&plan.frequencies, 0.0, dt);
        let ports = plan.port_exits().count();
        let drives: Vec<Driven> = drives
            .iter()
            .map(|&drive| Driven {
                drive,
                exit: excited(plan, drive.terminal),
                values: signal.clone(),
                delivered: matches!(drive.incident, Incident::Source { .. }).then(|| {
                    let voltage = Dft::new(&plan.frequencies, 0.0, dt);
                    let current = Dft::new(&plan.frequencies, -dt / 2.0, dt);
                    ([voltage, current], 0.0)
                }),
                series: plan.input.wants(EXCITATION).then(Vec::new),
            })
            .collect();
        Self {
            dt,
            dfts: vec![signal.clone(); plan.exits.len()],
            signal,
            outgoing: vec![0.0; plan.exits.len()],
            injected: 0.0,
            energies: vec![0.0; plan.exits.len()],
            conversions: plan
                .conversions
                .iter()
                .map(|shifted| vec![Dft::new(&shifted.frequencies, 0.0, dt); ports])
                .collect(),
            port_signals: (plan.input.wants(PORT_SIGNALS) && ports > 0).then(|| PortSignals {
                incident: drives
                    .iter()
                    .filter(|driven| driven.exit.is_some())
                    .map(|driven| (driven.drive.terminal, Vec::new()))
                    .collect(),
                outgoing: vec![Vec::new(); ports],
            }),
            drives,
        }
    }

    /// Records a step: `signal` is the reference signal and `values` each
    /// drive's value, at E's time.
    pub fn record(&mut self, plan: &Plan, fields: &impl Fields<f64>, signal: f64, values: &[f64]) {
        self.signal.add(signal);
        if !self.outgoing.is_empty() {
            fields.waves(&mut self.outgoing);
        }
        for (index, (driven, &value)) in self.drives.iter_mut().zip(values).enumerate() {
            driven.values.add(value);
            let a = unit_wave(driven.drive.incident) * value;
            self.injected += a * a * self.dt;
            if let Some(([voltage, current], last)) = &mut driven.delivered {
                let (v, i) = fields.source(index).unwrap_or_default();
                // The step's mean voltage, as the source's books have it.
                self.injected += (*last + v) / 2.0 * i * self.dt;
                *last = v;
                voltage.add(v);
                current.add(i);
            }
            if let Some(series) = &mut driven.series {
                series.push(driven.drive.incident.amplitude().0 * value);
            }
        }
        for ((dft, energy), &b) in self
            .dfts
            .iter_mut()
            .zip(&mut self.energies)
            .zip(&self.outgoing)
        {
            dft.add(b);
            *energy += b * b * self.dt;
        }
        for dfts in &mut self.conversions {
            for ((index, _, _), dft) in plan.port_exits().zip(dfts.iter_mut()) {
                dft.add(self.outgoing[index]);
            }
        }
        if let Some(signals) = &mut self.port_signals {
            let mut incident = signals.incident.iter_mut();
            for (driven, &value) in self.drives.iter().zip(values) {
                if driven.exit.is_some()
                    && let Some((_, series)) = incident.next()
                {
                    series.push(driven.drive.incident.amplitude().0 * value);
                }
            }
            for ((index, _, exit), series) in plan.port_exits().zip(&mut signals.outgoing) {
                series.push(self.outgoing[index] * exit.eta.sqrt());
            }
        }
    }

    pub fn signal(&self) -> &Dft {
        &self.signal
    }

    /// Each exit's outgoing wave over the frequencies, divided by the
    /// signal's spectrum.
    pub fn spectra(&self) -> Vec<Vec<Complex>> {
        self.dfts
            .iter()
            .map(|dft| dft.divided_by(&self.signal))
            .collect()
    }

    /// The energy brought in, and the energy each exit took away.
    pub fn energies(&self) -> (f64, &[f64]) {
        (self.injected, &self.energies)
    }

    /// The power brought in at each frequency for the reference signal
    /// replaced by `cos(2πft)`: each wave's ½|a|², each source's
    /// ½ Re(V I*).
    pub fn incoming(&self) -> Vec<f64> {
        let mut incoming = vec![0.0; self.signal.sums().len()];
        for driven in &self.drives {
            let powers: Vec<f64> = match &driven.delivered {
                Some(([voltage, current], _)) => voltage
                    .divided_by(&self.signal)
                    .into_iter()
                    .zip(current.divided_by(&self.signal))
                    .map(|(v, i)| 0.5 * (v * i.conj()).re)
                    .collect(),
                None => {
                    let a = unit_wave(driven.drive.incident);
                    driven
                        .values
                        .divided_by(&self.signal)
                        .into_iter()
                        .map(|value| 0.5 * a * a * value.abs().powi(2))
                        .collect()
                }
            };
            for (sum, power) in incoming.iter_mut().zip(powers) {
                *sum += power;
            }
        }
        incoming
    }

    /// Per driven port mode, its outgoing wave over its incident one, bᵢ /
    /// aᵢ, referred to its own wave impedance; a drive of zero amplitude
    /// has none.
    pub fn reflections(&self) -> Vec<(Terminal, Vec<Complex>)> {
        self.drives
            .iter()
            .filter_map(|driven| {
                let exit = driven.exit?;
                if driven.values.sums().iter().all(|sum| sum.abs() == 0.0) {
                    return None;
                }
                let a = unit_wave(driven.drive.incident);
                let values = self.dfts[exit]
                    .divided_by(&driven.values)
                    .into_iter()
                    .map(|value| value * (1.0 / a))
                    .collect();
                Some((driven.drive.terminal, values))
            })
            .collect()
    }

    /// The exits of the port modes the run drives.
    pub fn excited(&self) -> Vec<usize> {
        self.drives
            .iter()
            .filter_map(|driven| driven.exit)
            .collect()
    }

    pub fn finish(
        self,
        plan: &Plan,
        terminal: Option<Terminal>,
    ) -> (Option<Column>, Vec<DiagnosticResult<Array>>) {
        // b_i / a_j: the outgoing waves for a unit incident one, when one
        // port mode alone drives the run.
        let alone = match (terminal, self.drives.as_slice()) {
            (Some(_), [driven]) => driven.exit.map(|_| driven.drive.incident),
            _ => None,
        };
        let column = alone.map(|incident| {
            let a = Complex::new(unit_wave(incident), 0.0);
            let waves = plan
                .port_exits()
                .map(|(index, port, _)| {
                    let wave = self.dfts[index]
                        .divided_by(&self.signal)
                        .into_iter()
                        .map(|value| value / a)
                        .collect();
                    (port, wave)
                })
                .collect();
            let conversions = plan
                .conversions
                .iter()
                .zip(&self.conversions)
                .map(|(shifted, dfts)| {
                    plan.port_exits()
                        .zip(dfts)
                        .map(|((_, port, _), dft)| {
                            let values = shifted
                                .divide(dft.sums(), self.signal.sums())
                                .into_iter()
                                .map(|value| value / a)
                                .collect();
                            (port, values)
                        })
                        .collect()
                })
                .collect();
            Column { waves, conversions }
        });
        let dt = self.dt;
        let times = |count: usize| (0..count).map(|n| n as f64 * dt).collect();
        // One drive keeps plain names; several are told apart by terminal.
        let single = self.drives.len() == 1;
        let named = |name: &str, terminal: Terminal| match single {
            true => name.to_owned(),
            false => format!("{name}.{terminal}"),
        };
        let mut diagnostics = Vec::new();
        if let Some(PortSignals { incident, outgoing }) = self.port_signals {
            let samples = outgoing.first().map_or(0, Vec::len);
            let mut result = DiagnosticResult::new(PORT_SIGNALS, "Port signals", terminal).array(
                "time",
                Array::real("s", times(samples)),
                &[],
            );
            for (port, values) in incident {
                result = result.array(
                    &named("incident", port),
                    Array::real("V/m", values),
                    &["time"],
                );
            }
            for ((_, port, _), values) in plan.port_exits().zip(outgoing) {
                result = result.array(
                    &format!("outgoing.{port}"),
                    Array::real("V/m", values),
                    &["time"],
                );
            }
            diagnostics.push(result);
        }
        if self.drives.iter().any(|driven| driven.series.is_some()) {
            let mut result = DiagnosticResult::new(EXCITATION, "Excitation", terminal);
            let samples = self.drives[0].series.as_ref().map_or(0, Vec::len);
            result = result
                .array("time", Array::real("s", times(samples)), &[])
                .array(
                    "frequency",
                    Array::real("Hz", plan.frequencies.clone()),
                    &[],
                );
            for driven in self.drives {
                let port = driven.drive.terminal;
                let (amplitude, unit) = driven.drive.incident.amplitude();
                let scale = amplitude * dt;
                let spectrum = driven
                    .values
                    .sums()
                    .iter()
                    .map(|&sum| sum * scale)
                    .collect();
                result = result
                    .number(&named("amplitude", port), amplitude, unit)
                    .array(
                        &named("incident", port),
                        Array::real(unit, driven.series.unwrap_or_default()),
                        &["time"],
                    )
                    .array(
                        &named("spectrum", port),
                        Array::complex(&format!("{unit}·s"), spectrum),
                        &["frequency"],
                    );
            }
            diagnostics.push(result);
        }
        (column, diagnostics)
    }
}

/// A frequency-domain run of one terminal.
pub(super) struct FrequencyWaves {
    incident: Incident,
    /// The power brought in at each frequency.
    incoming: Vec<f64>,
    excited: Option<usize>,
    outgoing: Vec<Complex>,
    /// Per exit, over the frequencies.
    spectra: Vec<Vec<Complex>>,
    ports: Vec<(usize, Terminal)>,
}

impl FrequencyWaves {
    pub fn new(plan: &Plan, terminal: Terminal, incident: Incident) -> Self {
        Self {
            incident,
            incoming: incoming_wave(incident, plan.frequencies.len()),
            excited: excited(plan, terminal),
            outgoing: vec![Complex::ZERO; plan.exits.len()],
            spectra: vec![vec![Complex::ZERO; plan.frequencies.len()]; plan.exits.len()],
            ports: plan
                .port_exits()
                .map(|(index, port, _)| (index, port))
                .collect(),
        }
    }

    pub fn record(&mut self, fields: &impl Fields<Complex>, index: usize) {
        if let (Incident::Source { .. }, Some((v, i))) = (self.incident, fields.source(0)) {
            self.incoming[index] = 0.5 * (v * i.conj()).re;
        }
        if self.outgoing.is_empty() {
            return;
        }
        fields.waves(&mut self.outgoing);
        for (spectrum, &b) in self.spectra.iter_mut().zip(&self.outgoing) {
            spectrum[index] = b;
        }
    }

    pub fn spectra(&self) -> &[Vec<Complex>] {
        &self.spectra
    }

    /// The power brought in at each frequency for a signal of 1.
    pub fn incoming(&self) -> Vec<f64> {
        self.incoming.clone()
    }

    /// The exit of the port mode the run drives, if a port drives it.
    pub fn excited(&self) -> Vec<usize> {
        self.excited.into_iter().collect()
    }

    pub fn column(&self) -> Option<Column> {
        self.excited?;
        let a = Complex::new(unit_wave(self.incident), 0.0);
        Some(Column {
            waves: self
                .ports
                .iter()
                .map(|&(index, port)| (port, self.spectra[index].iter().map(|&b| b / a).collect()))
                .collect(),
            conversions: Vec::new(),
        })
    }
}

/// The S-matrix of the modes of `ports` from the columns of their runs,
/// renormalized from each port's own impedance to its reference impedance,
/// and the matrix of the plan's conversion `conversion`, if one.
/// The active S-parameters of `ports` that `reflections` holds, in the
/// order of `ports`, or `None` when the run drives none of them.
pub(super) fn active(
    plan: &Plan,
    ports: &[ExcitationId],
    reflections: &[(Terminal, Vec<Complex>)],
) -> Result<Option<OutputData<Array>>, String> {
    let driven: Vec<_> = plan
        .ports_of(ports)?
        .into_iter()
        .filter_map(|(_, terminal, exit)| {
            let ExitKind::Port {
                reference_impedance,
                ..
            } = exit.kind
            else {
                unreachable!("ports_of gives ports");
            };
            let (_, gamma) = reflections.iter().find(|(driven, _)| *driven == terminal)?;
            Some((terminal, exit.eta, reference_impedance, gamma))
        })
        .collect();
    if driven.is_empty() {
        return Ok(None);
    }
    let (count, n) = (plan.frequencies.len(), driven.len());
    let mut values = vec![Complex::ZERO; count * n];
    let mut impedances = vec![Complex::ZERO; count * n];
    let one = Complex::new(1.0, 0.0);
    for (i, (_, eta, reference, gamma)) in driven.iter().enumerate() {
        for (k, &gamma) in gamma.iter().enumerate() {
            values[k * n + i] = spectral::renormalize(&[gamma], &[*eta], &[*reference])[0];
            impedances[k * n + i] = (one + gamma) / (one - gamma) * Complex::new(*eta, 0.0);
        }
    }
    Ok(Some(OutputData::ActiveSParameters(ActiveSParameters {
        terminals: driven.iter().map(|(terminal, ..)| *terminal).collect(),
        reference_impedances: driven
            .iter()
            .map(|(_, _, reference, _)| *reference)
            .collect(),
        frequencies: Array::real("Hz", plan.frequencies.clone()),
        values: Array::new(vec![count, n], "", ArrayData::Complex(values)),
        impedances: Array::new(vec![count, n], "Ω", ArrayData::Complex(impedances)),
    })))
}

pub(super) fn s_matrix(
    plan: &Plan,
    ports: &[ExcitationId],
    columns: &HashMap<Terminal, Column>,
    conversion: Option<usize>,
) -> Result<OutputData<Array>, String> {
    let ports = plan.ports_of(ports)?;
    let n = ports.len();
    let mut eta = Vec::with_capacity(n);
    let mut reference = Vec::with_capacity(n);
    for (_, _, exit) in &ports {
        let ExitKind::Port {
            reference_impedance,
            ..
        } = exit.kind
        else {
            unreachable!("ports_of gives ports");
        };
        eta.push(exit.eta);
        reference.push(reference_impedance);
    }
    let count = plan.frequencies.len();
    let mut values = Vec::with_capacity(count * n * n);
    for k in 0..count {
        let mut s = vec![Complex::ZERO; n * n];
        for (j, (_, port_j, _)) in ports.iter().enumerate() {
            let column = columns
                .get(port_j)
                .ok_or_else(|| format!("terminal {port_j} was not excited"))?;
            for (i, (_, port_i, _)) in ports.iter().enumerate() {
                s[i * n + j] = column.waves[port_i][k];
            }
        }
        values.extend(spectral::renormalize(&s, &eta, &reference));
    }
    let conversion = match conversion {
        Some(index) => {
            let shifted = &plan.conversions[index];
            let orders = shifted.orders.len();
            let mut values = vec![Complex::ZERO; orders * count * n * n];
            for (j, (_, port_j, _)) in ports.iter().enumerate() {
                let column = &columns[port_j].conversions[index];
                for (i, (_, port_i, _)) in ports.iter().enumerate() {
                    for (at, &value) in column[port_i].iter().enumerate() {
                        values[(at * n + i) * n + j] = value;
                    }
                }
            }
            Some(shifted.data(&plan.frequencies, "", vec![orders, count, n, n], values))
        }
        None => None,
    };
    Ok(OutputData::SMatrix(SMatrix {
        terminals: ports.iter().map(|(_, port, _)| *port).collect(),
        reference_impedances: reference,
        frequencies: Array::real("Hz", plan.frequencies.clone()),
        values: Array::new(vec![count, n, n], "", ArrayData::Complex(values)),
        wave_impedances: if conversion.is_some() {
            eta
        } else {
            Vec::new()
        },
        conversion,
    }))
}
