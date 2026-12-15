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
    jobs::results::{Array, ArrayData, Complex, DiagnosticResult, OutputData, SMatrix},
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

/// Per step: the incident E at the excited port, and each port mode's
/// outgoing one (b √η).
struct PortSignals {
    incident: Option<Vec<f64>>,
    outgoing: Vec<Vec<f64>>,
}

pub(super) struct TimeWaves {
    incident: Incident,
    excited: Option<usize>,
    dt: f64,
    /// The signal's DFT at E's steps.
    signal: Dft,
    outgoing: Vec<f64>,
    dfts: Vec<Dft>,
    /// Σ a² dt, or Σ V I dt of a source, and Σ b² dt per exit.
    injected: f64,
    /// A source's voltage at each step and current over it, and the
    /// voltage at the step before.
    delivered: Option<([Dft; 2], f64)>,
    energies: Vec<f64>,
    /// Per S-parameter conversion, each port mode's outgoing wave at its
    /// shifted frequencies.
    conversions: Vec<Vec<Dft>>,
    port_signals: Option<PortSignals>,
    /// The injected signal per step.
    excitation: Option<Vec<f64>>,
}

impl TimeWaves {
    pub fn new(plan: &Plan, terminal: Terminal, incident: Incident, dt: f64) -> Self {
        let signal = Dft::new(&plan.frequencies, 0.0, dt);
        let excited = excited(plan, terminal);
        let ports = plan.port_exits().count();
        Self {
            incident,
            excited,
            dt,
            dfts: vec![signal.clone(); plan.exits.len()],
            signal,
            outgoing: vec![0.0; plan.exits.len()],
            injected: 0.0,
            delivered: matches!(incident, Incident::Source { .. }).then(|| {
                let voltage = Dft::new(&plan.frequencies, 0.0, dt);
                let current = Dft::new(&plan.frequencies, -dt / 2.0, dt);
                ([voltage, current], 0.0)
            }),
            energies: vec![0.0; plan.exits.len()],
            conversions: plan
                .conversions
                .iter()
                .map(|shifted| vec![Dft::new(&shifted.frequencies, 0.0, dt); ports])
                .collect(),
            port_signals: (plan.input.wants(PORT_SIGNALS) && ports > 0).then(|| PortSignals {
                incident: excited.map(|_| Vec::new()),
                outgoing: vec![Vec::new(); ports],
            }),
            excitation: plan.input.wants(EXCITATION).then(Vec::new),
        }
    }

    pub fn record(&mut self, plan: &Plan, fields: &impl Fields<f64>, signal: f64) {
        self.signal.add(signal);
        if !self.outgoing.is_empty() {
            fields.waves(&mut self.outgoing);
        }
        let a = unit_wave(self.incident) * signal;
        self.injected += a * a * self.dt;
        if let Some(([voltage, current], last)) = &mut self.delivered {
            let (v, i) = fields.source().unwrap_or_default();
            // The step's mean voltage, as the source's books have it.
            self.injected += (*last + v) / 2.0 * i * self.dt;
            *last = v;
            voltage.add(v);
            current.add(i);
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
        let incident = self.incident.amplitude().0 * signal;
        if let Some(signals) = &mut self.port_signals {
            if let Some(values) = &mut signals.incident {
                values.push(incident);
            }
            for ((index, _, exit), values) in plan.port_exits().zip(&mut signals.outgoing) {
                values.push(self.outgoing[index] * exit.eta.sqrt());
            }
        }
        if let Some(values) = &mut self.excitation {
            values.push(incident);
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

    /// The power brought in at each frequency for a signal of 1: ½|a|², or
    /// a source's ½ Re(V I*).
    pub fn incoming(&self) -> Vec<f64> {
        match &self.delivered {
            Some(([voltage, current], _)) => voltage
                .divided_by(&self.signal)
                .into_iter()
                .zip(current.divided_by(&self.signal))
                .map(|(v, i)| 0.5 * (v * i.conj()).re)
                .collect(),
            None => incoming_wave(self.incident, self.signal.sums().len()),
        }
    }

    /// The exit of the port mode the run drives, if a port drives it.
    pub fn excited(&self) -> Option<usize> {
        self.excited
    }

    pub fn finish(
        self,
        plan: &Plan,
        terminal: Terminal,
    ) -> (Option<Column>, Vec<DiagnosticResult<Array>>) {
        // b_i / a_j: the outgoing waves for a unit incident one.
        let column = self.excited.map(|_| {
            let a = Complex::new(unit_wave(self.incident), 0.0);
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
        let mut diagnostics = Vec::new();
        if let Some(PortSignals {
            incident,
            outgoing: ports,
        }) = self.port_signals
        {
            let samples = ports.first().map_or(0, Vec::len);
            let mut result = DiagnosticResult::new(PORT_SIGNALS, "Port signals", Some(terminal))
                .array("time", Array::real("s", times(samples)), &[]);
            if let Some(values) = incident {
                result = result.array("incident", Array::real("V/m", values), &["time"]);
            }
            for ((_, port, _), values) in plan.port_exits().zip(ports) {
                result = result.array(
                    &format!("outgoing.{port}"),
                    Array::real("V/m", values),
                    &["time"],
                );
            }
            diagnostics.push(result);
        }
        if let Some(values) = self.excitation {
            let (amplitude, unit) = self.incident.amplitude();
            let scale = amplitude * dt;
            let spectrum = self.signal.sums().iter().map(|&sum| sum * scale).collect();
            diagnostics.push(
                DiagnosticResult::new(EXCITATION, "Excitation", Some(terminal))
                    .number("amplitude", amplitude, unit)
                    .array("time", Array::real("s", times(values.len())), &[])
                    .array("incident", Array::real(unit, values), &["time"])
                    .array(
                        "frequency",
                        Array::real("Hz", plan.frequencies.clone()),
                        &[],
                    )
                    .array(
                        "spectrum",
                        Array::complex(&format!("{unit}·s"), spectrum),
                        &["frequency"],
                    ),
            );
        }
        (column, diagnostics)
    }
}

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
        if let (Incident::Source { .. }, Some((v, i))) = (self.incident, fields.source()) {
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
    pub fn excited(&self) -> Option<usize> {
        self.excited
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
