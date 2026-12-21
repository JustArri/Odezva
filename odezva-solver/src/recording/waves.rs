//! The waves at the exits: S-matrix columns and their assembly, and the
//! diagnostics of the port signals and the injected signal.

use super::{
    Column, Exit, ExitKind, FarPowers, Fields, Incident, Plan,
    spectral::{self, Dft},
};
use crate::{
    data::{
        capability::DiagnosticSpec,
        excitation::{ExcitationId, ExcitationKind, Terminal},
        output::OutputKind,
    },
    jobs::{
        network::{renormalize, tdr_impedance},
        resonances::Modes,
        results::{
            ActiveSParameters, Array, ArrayData, Complex, DiagnosticResult, OutputData,
            PortSignals, SMatrix,
        },
    },
};
use std::collections::{HashMap, VecDeque};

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
struct PortSignalsDiagnostic {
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

/// One port mode of a port signals output: its exit, the drive feeding
/// it, and the matrix taking its own power waves to those referred to its
/// reference impedance.
struct RecordedPort {
    terminal: Terminal,
    exit: usize,
    drive: Option<usize>,
    reference: f64,
    /// `[[a from a, a from b], [b from a, b from b]]`.
    to_reference: [[f64; 2]; 2],
}

/// A port signals output being recorded.
struct PortRecording {
    ports: Vec<RecordedPort>,
    /// Per port, per step.
    incident: Vec<Vec<f64>>,
    outgoing: Vec<Vec<f64>>,
    frequencies: Vec<f64>,
    incident_dfts: Vec<Dft>,
    outgoing_dfts: Vec<Dft>,
}

impl PortRecording {
    /// `None` for outputs of another kind.
    fn new(
        plan: &Plan,
        kind: &OutputKind<crate::expressions::engine::ExpressionValue>,
        drives: &[Driven],
        dt: f64,
    ) -> Option<Self> {
        let OutputKind::PortSignals {
            ports: Some(ids),
            band,
        } = kind
        else {
            return None;
        };
        let frequencies = match band {
            Some(band) => spectral::linspace(
                band.start.constant().unwrap_or_default(),
                band.end.constant().unwrap_or_default(),
                plan.frequencies.len(),
            ),
            None => plan.frequencies.clone(),
        };
        let ports: Vec<RecordedPort> = plan
            .ports_of(ids)
            .ok()?
            .into_iter()
            .map(|(exit, terminal, found)| {
                // V = √η (a + b), I = (a − b)/√η, then (V ± R I)/(2√R),
                // with η the port's own impedance: its line's, where it has
                // one, at the mode frequency.
                let (eta, r) = found.time_impedances();
                let scale = 1.0 / (2.0 * (eta * r).sqrt());
                RecordedPort {
                    terminal,
                    exit,
                    drive: drives.iter().position(|driven| driven.exit == Some(exit)),
                    reference: r,
                    to_reference: [
                        [(eta + r) * scale, (eta - r) * scale],
                        [(eta - r) * scale, (eta + r) * scale],
                    ],
                }
            })
            .collect();
        let n = ports.len();
        let dft = Dft::new(&frequencies, 0.0, dt).every(plan.every);
        Some(Self {
            ports,
            incident: vec![Vec::new(); n],
            outgoing: vec![Vec::new(); n],
            incident_dfts: vec![dft.clone(); n],
            outgoing_dfts: vec![dft; n],
            frequencies,
        })
    }

    fn record(&mut self, drives: &[Driven], values: &[f64], outgoing: &[f64]) {
        for (i, port) in self.ports.iter().enumerate() {
            let a = port.drive.map_or(0.0, |index| {
                unit_wave(drives[index].drive.incident) * values[index]
            });
            let b = outgoing[port.exit];
            let [[aa, ab], [ba, bb]] = port.to_reference;
            let (a, b) = (aa * a + ab * b, ba * a + bb * b);
            self.incident[i].push(a);
            self.outgoing[i].push(b);
            self.incident_dfts[i].add(a);
            self.outgoing_dfts[i].add(b);
        }
    }

    fn data(&self, dt: f64, unit: &str) -> OutputData<Array> {
        let n = self.ports.len();
        let times = self.incident.first().map_or(0, Vec::len);
        let interleave = |series: &[Vec<f64>]| {
            let mut values = vec![0.0; times * n];
            for (i, series) in series.iter().enumerate() {
                for (t, &value) in series.iter().enumerate() {
                    values[t * n + i] = value;
                }
            }
            Array::new(vec![times, n], unit, ArrayData::Real(values))
        };
        let count = self.frequencies.len();
        let spectra = |dfts: &[Dft]| {
            let mut values = vec![Complex::ZERO; count * n];
            for (i, dft) in dfts.iter().enumerate() {
                for (k, &sum) in dft.sums().iter().enumerate() {
                    values[k * n + i] = sum * dt;
                }
            }
            Array::new(
                vec![count, n],
                &format!("{unit}·s"),
                ArrayData::Complex(values),
            )
        };
        let reference_impedances: Vec<f64> = self.ports.iter().map(|port| port.reference).collect();
        let incident = interleave(&self.incident);
        let outgoing = interleave(&self.outgoing);
        OutputData::PortSignals(PortSignals {
            terminals: self.ports.iter().map(|port| port.terminal).collect(),
            tdr_impedance: tdr_array(&incident, &outgoing, &reference_impedances),
            reference_impedances,
            start: 0.0,
            step: dt,
            incident,
            outgoing,
            frequencies: Array::real("Hz", self.frequencies.clone()),
            incident_energy: energy_array(&spectra(&self.incident_dfts)),
            outgoing_energy: energy_array(&spectra(&self.outgoing_dfts)),
            incident_spectrum: spectra(&self.incident_dfts),
            outgoing_spectrum: spectra(&self.outgoing_dfts),
        })
    }
}

/// The energy spectral density 2|X(f)|² of absolute spectra, one-sided:
/// its integral over f ≥ 0 is the signal's ∫x(t)² dt.
pub fn energy_array(spectrum: &Array) -> Option<Array> {
    let ArrayData::Complex(values) = &spectrum.data else {
        return None;
    };
    let unit = match spectrum.unit.as_str() {
        "√(W/m²)·s" => "J/(m²·Hz)".to_owned(),
        "√W·s" => "J/Hz".to_owned(),
        unit => format!("2({unit})²·Hz"),
    };
    let density = values.iter().map(|x| 2.0 * x.abs().powi(2)).collect();
    Some(Array::new(
        spectrum.shape.clone(),
        &unit,
        ArrayData::Real(density),
    ))
}

/// The TDR impedance profile of port waves `[times, terminals]`; see
/// [`tdr_impedance`].
pub fn tdr_array(incident: &Array, outgoing: &Array, reference: &[f64]) -> Option<Array> {
    let (ArrayData::Real(a), ArrayData::Real(b)) = (&incident.data, &outgoing.data) else {
        return None;
    };
    tdr_impedance(a, b, reference)
        .map(|profile| Array::new(incident.shape.clone(), "Ω", ArrayData::Real(profile)))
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
    port_signals: Option<PortSignalsDiagnostic>,
    /// One per port signals output, in the outputs' order.
    recordings: Vec<PortRecording>,
    histories: Option<Histories>,
    /// One per exit with basis frequencies, in exit order.
    bases: Vec<Basis>,
    /// The overlaps of the last step, every basis's in turn.
    overlaps: (Vec<f64>, Vec<f64>),
    /// Per phased exit ([`Exit::phased`]): its index, the quarter period
    /// in steps, and its quadrature waves of the last steps, the latest
    /// last.
    quadratures: Vec<(usize, f64, VecDeque<f64>)>,
    /// The quadrature waves of this step, per exit.
    quadrature: Vec<f64>,
}

/// An exit measured at basis frequencies: the transforms of its overlaps
/// at each, `parts` per frequency.
struct Basis {
    exit: usize,
    nodes: Vec<f64>,
    parts: usize,
    electric: Vec<Dft>,
    magnetic: Vec<Dft>,
}

/// Lagrange's weights of `nodes` at `x`.
fn lagrange(nodes: &[f64], x: f64) -> Vec<f64> {
    (0..nodes.len())
        .map(|k| {
            nodes
                .iter()
                .enumerate()
                .filter(|&(m, _)| m != k)
                .map(|(_, &node)| (x - node) / (nodes[k] - node))
                .product()
        })
        .collect()
}

/// Each exit's outgoing wave and each source's voltage and current at
/// every step, kept to extrapolate them.
struct Histories {
    outgoing: Vec<Vec<f64>>,
    sources: Vec<Option<[Vec<f64>; 2]>>,
    /// Each basis's overlaps: E's per node, then H's.
    bases: Vec<Vec<f64>>,
}

/// A recorded signal: its samples, the first one's time and the step, s.
pub(super) struct Recorded<'a> {
    pub values: &'a [f64],
    pub start: f64,
    pub step: f64,
}

impl TimeWaves {
    /// Takes every transform at input frequency `k` from `other`, a run of
    /// the same plan driven by another tone. Time signals and energy
    /// totals stay this run's.
    /// As [`super::TimeRun::join_imaginary`]: the reference signal and the
    /// drives are the same in both runs and stay; what leaves joins.
    pub fn join_imaginary(&mut self, other: &TimeWaves) {
        for (mine, theirs) in self.dfts.iter_mut().zip(&other.dfts) {
            mine.join_imaginary(theirs);
        }
        for (mine, theirs) in self.energies.iter_mut().zip(&other.energies) {
            *mine += theirs;
        }
        for (mine, theirs) in self.bases.iter_mut().zip(&other.bases) {
            let pairs = mine
                .electric
                .iter_mut()
                .zip(&theirs.electric)
                .chain(mine.magnetic.iter_mut().zip(&theirs.magnetic));
            for (mine, theirs) in pairs {
                mine.join_imaginary(theirs);
            }
        }
        for (mine, theirs) in self.conversions.iter_mut().zip(&other.conversions) {
            for (mine, theirs) in mine.iter_mut().zip(theirs) {
                mine.join_imaginary(theirs);
            }
        }
        for (mine, theirs) in self.recordings.iter_mut().zip(&other.recordings) {
            for (mine, theirs) in mine.outgoing_dfts.iter_mut().zip(&theirs.outgoing_dfts) {
                mine.join_imaginary(theirs);
            }
        }
    }

    pub fn adopt(&mut self, other: &TimeWaves, k: usize) {
        let count = self.signal.sums().len();
        self.signal.adopt(&other.signal, k, count);
        for (mine, theirs) in self.drives.iter_mut().zip(&other.drives) {
            mine.values.adopt(&theirs.values, k, count);
            if let (Some((mine, _)), Some((theirs, _))) = (&mut mine.delivered, &theirs.delivered) {
                for (mine, theirs) in mine.iter_mut().zip(theirs) {
                    mine.adopt(theirs, k, count);
                }
            }
        }
        for (mine, theirs) in self.dfts.iter_mut().zip(&other.dfts) {
            mine.adopt(theirs, k, count);
        }
        for (mine, theirs) in self.bases.iter_mut().zip(&other.bases) {
            let pairs = mine
                .electric
                .iter_mut()
                .zip(&theirs.electric)
                .chain(mine.magnetic.iter_mut().zip(&theirs.magnetic));
            for (mine, theirs) in pairs {
                mine.adopt(theirs, k, count);
            }
        }
        for (mine, theirs) in self.conversions.iter_mut().zip(&other.conversions) {
            for (mine, theirs) in mine.iter_mut().zip(theirs) {
                mine.adopt(theirs, k, count);
            }
        }
        for (mine, theirs) in self.recordings.iter_mut().zip(&other.recordings) {
            let pairs = mine
                .incident_dfts
                .iter_mut()
                .zip(&theirs.incident_dfts)
                .chain(mine.outgoing_dfts.iter_mut().zip(&theirs.outgoing_dfts));
            for (mine, theirs) in pairs {
                // A port signals output's band has its own frequencies.
                if mine.sums().len() == count {
                    mine.adopt(theirs, k, count);
                }
            }
        }
    }

    pub fn new(plan: &Plan, drives: &[Drive], dt: f64) -> Self {
        let signal = Dft::new(&plan.frequencies, 0.0, dt).every(plan.every);
        let ports = plan.port_exits().count();
        let drives: Vec<Driven> = drives
            .iter()
            .map(|&drive| Driven {
                drive,
                exit: excited(plan, drive.terminal),
                values: signal.clone(),
                delivered: matches!(drive.incident, Incident::Source { .. }).then(|| {
                    let voltage = Dft::new(&plan.frequencies, 0.0, dt).every(plan.every);
                    let current = Dft::new(&plan.frequencies, -dt / 2.0, dt).every(plan.every);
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
                .map(|shifted| {
                    vec![Dft::new(&shifted.frequencies, 0.0, dt).every(plan.every); ports]
                })
                .collect(),
            recordings: plan
                .input
                .model
                .outputs
                .iter()
                .filter_map(|output| PortRecording::new(plan, &output.kind, &drives, dt))
                .collect(),
            port_signals: (plan.input.wants(PORT_SIGNALS) && ports > 0).then(|| {
                PortSignalsDiagnostic {
                    incident: drives
                        .iter()
                        .filter(|driven| driven.exit.is_some())
                        .map(|driven| (driven.drive.terminal, Vec::new()))
                        .collect(),
                    outgoing: vec![Vec::new(); ports],
                }
            }),
            drives,
            histories: None,
            bases: plan
                .exits
                .iter()
                .enumerate()
                .filter(|(_, exit)| !exit.basis.is_empty())
                .map(|(exit, found)| {
                    let parts = if found.phased.is_some() { 4 } else { 1 };
                    let transforms = |delay: f64| {
                        let dft = Dft::new(&plan.frequencies, delay, dt).every(plan.every);
                        vec![dft; found.basis.len() * parts]
                    };
                    Basis {
                        exit,
                        nodes: found.basis.clone(),
                        parts,
                        electric: transforms(0.0),
                        // H is half a step behind E.
                        magnetic: transforms(-dt / 2.0),
                    }
                })
                .collect(),
            overlaps: {
                let count = plan
                    .exits
                    .iter()
                    .map(|exit| exit.basis.len() * if exit.phased.is_some() { 4 } else { 1 })
                    .sum();
                (vec![0.0; count], vec![0.0; count])
            },
            quadratures: plan
                .exits
                .iter()
                .enumerate()
                .filter_map(|(exit, found)| {
                    let frequency = found.phased?;
                    let quarter = 1.0 / (4.0 * frequency * dt);
                    let kept = quarter.floor() as usize + 2;
                    Some((exit, quarter, VecDeque::from(vec![0.0; kept])))
                })
                .collect(),
            quadrature: vec![0.0; plan.exits.len()],
        }
    }

    /// The incoming and outgoing waves of exit `exit` over the plan's
    /// frequencies, divided by the signal's spectrum, if it is measured at
    /// basis frequencies.
    fn measured(&self, plan: &Plan, exit: usize) -> Option<(Vec<Complex>, Vec<Complex>)> {
        let basis = self.bases.iter().find(|basis| basis.exit == exit)?;
        let electric: Vec<Vec<Complex>> = basis
            .electric
            .iter()
            .map(|dft| dft.divided_by(&self.signal))
            .collect();
        let magnetic: Vec<Vec<Complex>> = basis
            .magnetic
            .iter()
            .map(|dft| dft.divided_by(&self.signal))
            .collect();
        let mut incoming = Vec::with_capacity(plan.frequencies.len());
        let mut outgoing = Vec::with_capacity(plan.frequencies.len());
        let parts = basis.parts;
        for (k, &f) in plan.frequencies.iter().enumerate() {
            let mut e = vec![Complex::ZERO; parts];
            let mut m = vec![Complex::ZERO; parts];
            for (node, w) in lagrange(&basis.nodes, f).into_iter().enumerate() {
                for part in 0..parts {
                    e[part] += electric[node * parts + part][k] * w;
                    m[part] += magnetic[node * parts + part][k] * w;
                }
            }
            let (se, sm) = plan.exits[exit]
                .scales
                .get(k)
                .copied()
                .unwrap_or((1.0, 1.0));
            let (a, b) = if parts == 4 {
                // The parts are real overlaps of complex weights: a's real
                // and imaginary, then b's.
                let j = Complex::new(0.0, 1.0);
                let e_a = (e[0] + j * e[1]) * se;
                let e_b = (e[2] + j * e[3]) * se;
                let m_a = (m[0] + j * m[1]) * sm;
                let m_b = (m[2] + j * m[3]) * sm;
                ((e_a + m_a) * 0.5, (e_b + m_b) * 0.5)
            } else {
                let (e, m) = (e[0] * se, m[0] * sm);
                ((e + m) * 0.5, (e - m) * 0.5)
            };
            incoming.push(a);
            outgoing.push(b);
        }
        Some((incoming, outgoing))
    }

    /// The highest frequency a port signals output transforms at, Hz.
    pub fn top_frequency(&self) -> f64 {
        self.recordings
            .iter()
            .flat_map(|recording| recording.frequencies.iter().copied())
            .fold(0.0, f64::max)
    }

    /// Keeps the signals from now on, so that they can be extrapolated.
    pub fn keep_histories(&mut self) {
        self.histories = Some(Histories {
            outgoing: vec![Vec::new(); self.dfts.len()],
            sources: self
                .drives
                .iter()
                .map(|driven| driven.delivered.as_ref().map(|_| [Vec::new(), Vec::new()]))
                .collect(),
            bases: vec![
                Vec::new();
                self.bases
                    .iter()
                    .map(|basis| 2 * basis.electric.len())
                    .sum()
            ],
        });
    }

    /// The kept signals: each exit's outgoing wave, then each source's
    /// voltage and current, then each basis's overlaps.
    pub fn signals(&self) -> Vec<Recorded<'_>> {
        let Some(histories) = &self.histories else {
            return Vec::new();
        };
        let mut signals: Vec<Recorded> = histories
            .outgoing
            .iter()
            .map(|values| Recorded {
                values,
                start: 0.0,
                step: self.dt,
            })
            .collect();
        for [voltage, current] in histories.sources.iter().flatten() {
            signals.push(Recorded {
                values: voltage,
                start: 0.0,
                step: self.dt,
            });
            signals.push(Recorded {
                values: current,
                start: -self.dt / 2.0,
                step: self.dt,
            });
        }
        let mut overlaps = histories.bases.iter();
        for basis in &self.bases {
            for (count, start) in [
                (basis.electric.len(), 0.0),
                (basis.electric.len(), -self.dt / 2.0),
            ] {
                for values in overlaps.by_ref().take(count) {
                    signals.push(Recorded {
                        values,
                        start,
                        step: self.dt,
                    });
                }
            }
        }
        signals
    }

    /// The transform at the plan's frequencies of each kept signal, in the
    /// order of [`Self::signals`].
    pub fn transforms(&self) -> Vec<&Dft> {
        let Some(histories) = &self.histories else {
            return Vec::new();
        };
        let mut transforms: Vec<&Dft> = self.dfts.iter().take(histories.outgoing.len()).collect();
        for driven in &self.drives {
            if let Some(([voltage, current], _)) = &driven.delivered {
                transforms.push(voltage);
                transforms.push(current);
            }
        }
        for basis in &self.bases {
            transforms.extend(basis.electric.iter().chain(&basis.magnetic));
        }
        transforms
    }

    /// Completes every transform and energy fed by the kept signals with
    /// `modes`, one per signal in the order of [`Self::signals`]: what they
    /// would add from the last step on.
    pub fn extrapolate(&mut self, plan: &Plan, modes: &[Modes]) {
        let Some(histories) = &self.histories else {
            return;
        };
        let exits = histories.outgoing.len();
        // The energies stay those up to the stop, like the energy stored
        // and absorbed by then that the balance sets against them.
        for (index, model) in modes.iter().take(exits).enumerate() {
            self.dfts[index].add_tail(model);
        }
        for dfts in &mut self.conversions {
            for ((index, _, _), dft) in plan.port_exits().zip(dfts.iter_mut()) {
                dft.add_tail(&modes[index]);
            }
        }
        for recording in &mut self.recordings {
            for (i, port) in recording.ports.iter().enumerate() {
                let [[_, ab], [_, bb]] = port.to_reference;
                // The drives have ended: only b goes on.
                recording.incident_dfts[i].add_tail(&modes[port.exit].scaled(ab));
                recording.outgoing_dfts[i].add_tail(&modes[port.exit].scaled(bb));
            }
        }
        let sources = 2 * histories.sources.iter().flatten().count();
        let mut overlaps = modes[exits + sources..].iter();
        for basis in &mut self.bases {
            for (dft, model) in basis
                .electric
                .iter_mut()
                .chain(&mut basis.magnetic)
                .zip(overlaps.by_ref())
            {
                dft.add_tail(model);
            }
        }
        let mut sources = modes[exits..exits + sources].chunks(2);
        for driven in &mut self.drives {
            if let Some(([voltage, current], _)) = &mut driven.delivered
                && let Some([v, i]) = sources.next()
            {
                voltage.add_tail(v);
                current.add_tail(i);
            }
        }
    }

    /// Records a step: `signal` is the reference signal and `values` each
    /// drive's value, at E's time.
    pub fn record(&mut self, plan: &Plan, fields: &impl Fields<f64>, signal: f64, values: &[f64]) {
        self.signal.add(signal);
        if !self.outgoing.is_empty() {
            fields.waves(&mut self.outgoing);
        }
        if !self.quadratures.is_empty() {
            // b(t) = x(t) − y(t − T/4) for b = X + jY at the mode
            // frequency.
            fields.quadrature_waves(&mut self.quadrature);
            for (exit, quarter, kept) in &mut self.quadratures {
                kept.pop_front();
                kept.push_back(self.quadrature[*exit]);
                let last = kept.len() - 1;
                let whole = quarter.floor() as usize;
                let part = *quarter - whole as f64;
                let late = (1.0 - part) * kept[last - whole] + part * kept[last - whole - 1];
                self.outgoing[*exit] -= late;
            }
        }
        if !self.bases.is_empty() {
            let (electric, magnetic) = &mut self.overlaps;
            fields.basis_waves(electric, magnetic);
            let mut at = 0;
            for basis in &mut self.bases {
                for (node, (e, m)) in basis
                    .electric
                    .iter_mut()
                    .zip(&mut basis.magnetic)
                    .enumerate()
                {
                    e.add(electric[at + node]);
                    m.add(magnetic[at + node]);
                }
                at += basis.electric.len();
            }
        }
        if let Some(histories) = &mut self.histories {
            for (history, &b) in histories.outgoing.iter_mut().zip(&self.outgoing) {
                history.push(b);
            }
            let (electric, magnetic) = &self.overlaps;
            let (mut at, mut kept) = (0, histories.bases.iter_mut());
            for basis in &self.bases {
                let count = basis.electric.len();
                for &value in electric[at..at + count]
                    .iter()
                    .chain(&magnetic[at..at + count])
                {
                    if let Some(history) = kept.next() {
                        history.push(value);
                    }
                }
                at += count;
            }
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
                if let Some(Some([voltages, currents])) = self
                    .histories
                    .as_mut()
                    .map(|histories| histories.sources[index].as_mut())
                {
                    voltages.push(v);
                    currents.push(i);
                }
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
        for recording in &mut self.recordings {
            recording.record(&self.drives, values, &self.outgoing);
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

    /// Per port signals output in the outputs' order, its result; `None`
    /// for one whose ports are not the plan's.
    pub fn port_signals(&self, plan: &Plan) -> Vec<Option<OutputData<Array>>> {
        let unit = wave_unit(plan.input.model.domain.dimension);
        let mut recordings = self.recordings.iter();
        plan.input
            .model
            .outputs
            .iter()
            .filter(|output| matches!(output.kind, OutputKind::PortSignals { .. }))
            .map(|output| {
                let OutputKind::PortSignals {
                    ports: Some(ids), ..
                } = &output.kind
                else {
                    return None;
                };
                plan.ports_of(ids).ok()?;
                recordings
                    .next()
                    .map(|recording| recording.data(self.dt, unit))
            })
            .collect()
    }

    /// Each exit's outgoing wave over the frequencies, divided by the
    /// signal's spectrum.
    pub fn spectra(&self, plan: &Plan) -> Vec<Vec<Complex>> {
        self.dfts
            .iter()
            .enumerate()
            .map(|(exit, dft)| match self.measured(plan, exit) {
                Some((_, outgoing)) => outgoing,
                None => dft.divided_by(&self.signal),
            })
            .collect()
    }

    /// The energy brought in, and the energy each exit took away.
    pub fn energies(&self) -> (f64, &[f64]) {
        (self.injected, &self.energies)
    }

    /// The power brought in at each frequency for the reference signal
    /// replaced by `cos(2πft)`: each wave's ½|a|², each source's
    /// ½ Re(V I*).
    pub fn incoming(&self, plan: &Plan) -> Vec<f64> {
        let mut incoming = vec![0.0; self.signal.sums().len()];
        for driven in &self.drives {
            let measured = driven.exit.and_then(|exit| self.measured(plan, exit));
            let powers: Vec<f64> = match (&driven.delivered, measured) {
                (_, Some((a, _))) => a.iter().map(|a| 0.5 * a.abs().powi(2)).collect(),
                (Some(([voltage, current], _)), None) => voltage
                    .divided_by(&self.signal)
                    .into_iter()
                    .zip(current.divided_by(&self.signal))
                    .map(|(v, i)| 0.5 * (v * i.conj()).re)
                    .collect(),
                (None, None) => {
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

    /// Per port mode, its incident wave over the reference signal, if the
    /// run drives it (a drive of amplitude 0 does not), and its outgoing
    /// one: power waves referred to its own wave impedance.
    pub fn port_waves(
        &self,
        plan: &Plan,
    ) -> HashMap<Terminal, (Option<Vec<Complex>>, Vec<Complex>)> {
        plan.port_exits()
            .map(|(index, terminal, _)| {
                let measured = self.measured(plan, index);
                let incident = self
                    .drives
                    .iter()
                    .find(|driven| driven.exit == Some(index))
                    .filter(|driven| driven.values.sums().iter().any(|sum| sum.abs() > 0.0))
                    .map(|driven| match &measured {
                        Some((a, _)) => a.clone(),
                        None => {
                            let a = unit_wave(driven.drive.incident);
                            driven
                                .values
                                .divided_by(&self.signal)
                                .into_iter()
                                .map(|value| value * a)
                                .collect()
                        }
                    });
                let outgoing = match measured {
                    Some((_, b)) => b,
                    None => self.dfts[index].divided_by(&self.signal),
                };
                (terminal, (incident, outgoing))
            })
            .collect()
    }

    /// What the drives bring in at `frequency`, for a far field: a lone
    /// plane wave's E; otherwise what ports bring in and what ports and
    /// sources deliver, linear between the plan's frequencies and `None`
    /// outside them.
    pub fn far_powers(&self, plan: &Plan, frequency: f64) -> FarPowers {
        let plane = |driven: &Driven| {
            plan.input.model.excitations.iter().any(|excitation| {
                excitation.has(driven.drive.terminal)
                    && matches!(excitation.kind, ExcitationKind::PlaneWave { .. })
            })
        };
        if let [driven] = self.drives.as_slice()
            && plane(driven)
        {
            return FarPowers {
                incident: Some(driven.drive.incident.amplitude().0.abs()),
                ..FarPowers::default()
            };
        }
        if self.drives.is_empty() || self.drives.iter().any(plane) {
            return FarPowers::default();
        }
        let at = |values: &[f64]| -> Option<f64> {
            let frequencies = &plan.frequencies;
            match frequencies.as_slice() {
                [] => None,
                [only] => ((only - frequency).abs() <= 1e-9 * only.abs()).then(|| values[0]),
                _ => {
                    let first = frequencies[0];
                    let last = frequencies[frequencies.len() - 1];
                    let slack = 1e-9 * (last - first).abs();
                    if frequency < first - slack || frequency > last + slack {
                        return None;
                    }
                    let index = frequencies
                        .windows(2)
                        .position(|pair| frequency <= pair[1])
                        .unwrap_or(frequencies.len() - 2);
                    let (f0, f1) = (frequencies[index], frequencies[index + 1]);
                    let share = ((frequency - f0) / (f1 - f0)).clamp(0.0, 1.0);
                    Some(values[index] * (1.0 - share) + values[index + 1] * share)
                }
            }
        };
        let incoming = self.incoming(plan);
        let excited = self.excited();
        let spectra = self.spectra(plan);
        let reflected: Vec<f64> = (0..incoming.len())
            .map(|k| {
                excited
                    .iter()
                    .map(|&exit| 0.5 * spectra[exit][k].abs().powi(2))
                    .sum()
            })
            .collect();
        let accepted: Vec<f64> = incoming
            .iter()
            .zip(&reflected)
            .map(|(a, b)| a - b)
            .collect();
        FarPowers {
            stimulated: if excited.is_empty() {
                None
            } else {
                at(&incoming)
            },
            accepted: at(&accepted),
            incident: None,
        }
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
            (Some(_), [driven]) => driven.exit.map(|exit| (exit, driven.drive.incident)),
            _ => None,
        };
        let column = alone.map(|(exit, incident)| {
            let a = Complex::new(unit_wave(incident), 0.0);
            // Measured, the incident wave is what the launch gave the mode
            // at each frequency.
            let incoming = self.measured(plan, exit).map(|(a, _)| a);
            let waves = plan
                .port_exits()
                .map(|(index, port, _)| {
                    let outgoing = match self.measured(plan, index) {
                        Some((_, b)) => b,
                        None => self.dfts[index].divided_by(&self.signal),
                    };
                    let wave = outgoing
                        .into_iter()
                        .enumerate()
                        .map(|(k, value)| match &incoming {
                            // Below a mode's cutoff nothing comes in.
                            Some(incoming) if incoming[k].abs() == 0.0 => Complex::ZERO,
                            Some(incoming) => value / incoming[k],
                            None => value / a,
                        })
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
        if let Some(PortSignalsDiagnostic { incident, outgoing }) = self.port_signals {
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

/// Each port's load's impedance at `frequencies` (`[frequency, port]`,
/// Ω), NaN for a port without one; `None` when none has one.
fn load_impedances(
    model: &crate::data::model::Model,
    ports: &[(usize, Terminal, &Exit)],
    frequencies: &[f64],
) -> Option<Array> {
    let loads: Vec<_> = ports
        .iter()
        .map(|(_, terminal, _)| {
            model
                .excitations
                .iter()
                .find(|excitation| excitation.has(*terminal))
                .and_then(|excitation| match &excitation.kind {
                    ExcitationKind::DiscretePort { load, .. } => load.as_ref(),
                    _ => None,
                })
        })
        .collect();
    if loads.iter().all(Option::is_none) {
        return None;
    }
    let nan = Complex::new(f64::NAN, f64::NAN);
    let values = frequencies
        .iter()
        .flat_map(|&f| {
            loads.iter().map(move |load| {
                load.and_then(|load| {
                    load.impedance(std::f64::consts::TAU * f, |value| value.constant())
                })
                .unwrap_or(nan)
            })
        })
        .collect();
    Some(Array::new(
        vec![frequencies.len(), ports.len()],
        "Ω",
        ArrayData::Complex(values),
    ))
}

/// The S-matrix of the modes of `ports` from the columns of their runs,
/// renormalized from each port's own impedance to its reference impedance,
/// and the matrix of the plan's conversion `conversion`, if one.
/// The F-parameters of `ports` from a joint run's `waves`, and the active
/// S-parameters of those it drives.
pub(super) fn active(
    plan: &Plan,
    ports: &[ExcitationId],
    waves: &HashMap<Terminal, (Option<Vec<Complex>>, Vec<Complex>)>,
) -> Result<OutputData<Array>, String> {
    let ports = plan.ports_of(ports)?;
    let mut columns = Vec::with_capacity(ports.len());
    for (_, terminal, exit) in &ports {
        let ExitKind::Port {
            reference: plane, ..
        } = &exit.kind
        else {
            unreachable!("ports_of gives ports");
        };
        let (a, b) = waves[terminal].clone();
        let at_plane = |waves: Vec<Complex>, outgoing: bool| -> Vec<Complex> {
            waves
                .into_iter()
                .zip(&plan.frequencies)
                .map(|(wave, &f)| {
                    let shift = plane.shift(f);
                    wave * if outgoing { shift } else { shift.conj() }
                })
                .collect()
        };
        let (own, reference) = (0..plan.frequencies.len())
            .map(|k| exit.impedances(k))
            .unzip();
        columns.push(PortWaves {
            terminal: *terminal,
            eta: own,
            reference,
            reported: exit.reference_at(plan.frequencies.len() / 2),
            incident: a.map(|a| at_plane(a, false)),
            outgoing: at_plane(b, true),
        });
    }
    Ok(port_results(
        plan.frequencies.clone(),
        columns,
        wave_unit(plan.input.model.domain.dimension),
    ))
}

/// The unit of a power wave: √W per unit area in 1D, per unit length in
/// 2D, √W in 3D.
pub fn wave_unit(dimension: crate::data::domain::Dimension) -> &'static str {
    match dimension {
        crate::data::domain::Dimension::One => "√(W/m²)",
        crate::data::domain::Dimension::Two => "√(W/m)",
        crate::data::domain::Dimension::Three => "√W",
    }
}

/// One port mode's waves over the frequencies, divided by the reference
/// signal: power waves against its own impedance `eta`, per frequency.
pub struct PortWaves {
    pub terminal: Terminal,
    /// Ω per frequency.
    pub eta: Vec<f64>,
    /// Ω per frequency: what the waves are referred to.
    pub reference: Vec<f64>,
    /// Ω: the reference impedance the result names.
    pub reported: f64,
    /// `None` when nothing drives it.
    pub incident: Option<Vec<Complex>>,
    pub outgoing: Vec<Complex>,
}

/// F-parameters of every port mode, and active S-parameters and impedances
/// of the driven ones, with the waves referred to each reference impedance.
pub fn port_results(frequencies: Vec<f64>, ports: Vec<PortWaves>, unit: &str) -> OutputData<Array> {
    let (count, n) = (frequencies.len(), ports.len());
    let mut incident = vec![Complex::ZERO; count * n];
    let mut outgoing = vec![Complex::ZERO; count * n];
    let mut driven = Vec::new();
    let mut active: Vec<(Vec<Complex>, Vec<Complex>)> = Vec::new();
    for (i, port) in ports.iter().enumerate() {
        let zero = vec![Complex::ZERO; count];
        let a = port.incident.as_ref().unwrap_or(&zero);
        let mut column = (Vec::new(), Vec::new());
        for (k, (&a, &b)) in a.iter().zip(&port.outgoing).enumerate() {
            // The port's voltage and current per unit impedance, then the
            // power waves referred to R: (V ± R I) / (2√R).
            let r = port.reference[k];
            let root = port.eta[k].sqrt();
            let scale = 1.0 / (2.0 * r.sqrt());
            let v = (a + b) * root;
            let current = (a - b) * (1.0 / root);
            incident[k * n + i] = (v + current * r) * scale;
            outgoing[k * n + i] = (v - current * r) * scale;
            column.0.push(outgoing[k * n + i] / incident[k * n + i]);
            column.1.push(v / current);
        }
        if port.incident.is_some() {
            driven.push(i);
            active.push(column);
        }
    }
    let m = driven.len();
    let mut values = vec![Complex::ZERO; count * m];
    let mut impedances = vec![Complex::ZERO; count * m];
    for (column, (s, z)) in active.into_iter().enumerate() {
        for k in 0..count {
            values[k * m + column] = s[k];
            impedances[k * m + column] = z[k];
        }
    }
    OutputData::ActiveSParameters(ActiveSParameters {
        terminals: ports.iter().map(|port| port.terminal).collect(),
        reference_impedances: ports.iter().map(|port| port.reported).collect(),
        frequencies: Array::real("Hz", frequencies),
        incident: Array::new(vec![count, n], unit, ArrayData::Complex(incident)),
        outgoing: Array::new(vec![count, n], unit, ArrayData::Complex(outgoing)),
        driven,
        values: Array::new(vec![count, m], "", ArrayData::Complex(values)),
        impedances: Array::new(vec![count, m], "Ω", ArrayData::Complex(impedances)),
    })
}

/// The S-matrix of the modes of `ports` from the columns of their runs,
/// moved to their reference planes and renormalized from each port's own
/// impedance to its reference impedance, and the matrix of the plan's
/// conversion `conversion`, if one.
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
    let mut planes = Vec::with_capacity(n);
    let cutoffs: Vec<f64> = ports.iter().map(|(_, _, exit)| exit.cutoff).collect();
    for (_, _, exit) in &ports {
        let ExitKind::Port {
            reference_impedance,
            reference: plane,
            ..
        } = &exit.kind
        else {
            unreachable!("ports_of gives ports");
        };
        eta.push(exit.eta);
        reference.push(*reference_impedance);
        planes.push(plane);
    }
    let count = plan.frequencies.len();
    let lined = ports.iter().any(|(_, _, exit)| exit.line.is_some());
    let follows = ports
        .iter()
        .any(|(_, _, exit)| exit.line.as_ref().is_some_and(|line| line.follows));
    let mut lines = Vec::with_capacity(if lined { count * n } else { 0 });
    let mut spectrum = Vec::with_capacity(if follows { count * n } else { 0 });
    // A part of a split job ran only some columns, and cannot refer them to
    // the reference impedances without the others.
    let driven: Vec<usize> = ports
        .iter()
        .enumerate()
        .filter(|(_, (_, port, _))| columns.contains_key(port))
        .map(|(j, _)| j)
        .collect();
    if driven.is_empty() {
        return Err("no port of the S-parameters was excited".into());
    }
    let part = driven.len() < n;
    let mut values = Vec::with_capacity(count * n * n);
    for (k, &f) in plan.frequencies.iter().enumerate() {
        // Along the port's own line the waves only turn in phase, so the
        // planes move before the impedances change.
        let mut s = vec![Complex::ZERO; n * n];
        for (j, (_, port_j, _)) in ports.iter().enumerate() {
            let Some(column) = columns.get(port_j) else {
                for i in 0..n {
                    s[i * n + j] = Complex::new(f64::NAN, f64::NAN);
                }
                continue;
            };
            for (i, (_, port_i, _)) in ports.iter().enumerate() {
                if f < cutoffs[i] || f < cutoffs[j] {
                    continue;
                }
                s[i * n + j] = column.waves[port_i][k] * planes[i].shift(f) * planes[j].shift(f);
            }
        }
        let (from, to): (Vec<f64>, Vec<f64>) =
            ports.iter().map(|(_, _, exit)| exit.impedances(k)).unzip();
        if part {
            values.extend(s);
        } else {
            values.extend(renormalize(&s, &from, &to));
        }
        for (_, _, exit) in &ports {
            if lined {
                lines.push(exit.line.as_ref().map_or(f64::NAN, |line| line.spectrum[k]));
            }
            if follows {
                spectrum.push(exit.reference_at(k));
            }
        }
    }
    let conversion = match conversion {
        Some(index) => {
            let shifted = &plan.conversions[index];
            let orders = shifted.orders.len();
            let mut values = vec![Complex::ZERO; orders * count * n * n];
            for (j, (_, port_j, _)) in ports.iter().enumerate() {
                let Some(column) = columns.get(port_j) else {
                    for at in 0..orders * count {
                        for i in 0..n {
                            values[(at * n + i) * n + j] = Complex::new(f64::NAN, f64::NAN);
                        }
                    }
                    continue;
                };
                let column = &column.conversions[index];
                for (i, (_, port_i, _)) in ports.iter().enumerate() {
                    for (at, &value) in column[port_i].iter().enumerate() {
                        // The outgoing wave at its own shifted frequency.
                        let shift = planes[i].shift(shifted.frequencies[at])
                            * planes[j].shift(plan.frequencies[at % count]);
                        values[(at * n + i) * n + j] = value * shift;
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
        line_impedances: lined.then(|| Array::new(vec![count, n], "Ω", ArrayData::Real(lines))),
        reference_impedance_spectrum: follows
            .then(|| Array::new(vec![count, n], "Ω", ArrayData::Real(spectrum))),
        load_impedances: load_impedances(plan.input.model, &ports, &plan.frequencies),
        wave_impedances: eta,
        reference_phases: planes
            .iter()
            .any(|plane| plane.phase(plan.frequencies[0]) != 0.0 || plane.phase(1.0) != 0.0)
            .then(|| {
                let phases = plan
                    .frequencies
                    .iter()
                    .flat_map(|&f| planes.iter().map(move |plane| plane.phase(f)))
                    .collect();
                Array::new(vec![count, n], "rad", ArrayData::Real(phases))
            }),
        conversion,
        cutoff_frequencies: if cutoffs.iter().any(|&f| f > 0.0) {
            cutoffs
        } else {
            Vec::new()
        },
        driven: if part { driven } else { Vec::new() },
    }))
}
