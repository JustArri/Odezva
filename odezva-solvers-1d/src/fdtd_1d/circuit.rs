//! Circuit elements: one netlist solved by modified nodal analysis each
//! step, coupled to the field at its pin.
//!
//! The unknowns are the node voltages at the end of the step and the
//! currents of the branches that need one (voltage sources, controlled
//! voltage sources, inductors and the pin), averaged over the step. Every
//! component relates its mean current to its end voltages by the
//! trapezoidal rule in charge and flux, so time-varying values keep q = C V
//! and Φ = L I:
//!
//! - a resistor Ī = (G⁺u⁺ + i)/2, its last current i = G u;
//! - a capacitor Ī = (C⁺u⁺ − q)/Δt;
//! - inductors Φ⁺ = Φ + Δt (u⁺ + u)/2 and Ī = (L⁺⁻¹Φ⁺ + i)/2, coupled ones
//!   through the inductance matrix;
//! - a diode's junction Ī = (I(u) + I(u⁺))/2 + (q(u⁺) − q(u))/Δt, its
//!   series resistance and parallel capacitance as above.
//!
//! The field is a Thévenin source at the pin: E⁺ = E_free − cb J̄ with
//! V₁ = s p E and Ī₁ = s p J̄ give V₁⁺ + cb Ī₁ = s p E_free. Diodes make the
//! system nonlinear: Newton's method solves it, the junction voltages
//! limited as SPICE limits them. A conductance GMIN joins every node to
//! ground, as in SPICE, so no node floats. A run starts from the circuit's
//! DC operating point with the pin shorted, as the field is at rest:
//! capacitors open and inductors shorted.
//!
//! Its books count the deviation from the operating point, as a biased
//! diode's do: heat δu·δi and the energy the deviation holds, ½ C δu² and
//! its like, which is never negative. A linear circuit's sources then give
//! nothing; a nonlinear one's work shows in the modulation.
//!
//! A current-controlled voltage source relates the mean of its voltage to
//! the controlling mean current, as a resistor relates its own.

use super::{
    diode::{Biased, Diode},
    medium::Property,
};
use crate::{data::netlist, expressions::runtime::ExpressionRuntime};

/// SPICE's conductance from every node to ground at the operating point,
/// S.
const GMIN: f64 = 1e-12;

/// The pin's resistance at the operating point, Ω: nearly the short the
/// field at rest is, yet an inductor across the pin leaves a solution.
const REST_PIN: f64 = 1e-6;

/// Newton iterations per solve.
const ITERATIONS: usize = 200;

/// A node: `None` is ground.
type Node = Option<usize>;

/// What a component is, with the unknowns it adds.
#[derive(Debug, Clone)]
enum PartKind {
    Resistor,
    Capacitor,
    /// Its index among the inductors, and its branch.
    Inductor {
        index: usize,
        branch: usize,
    },
    VoltageSource {
        branch: usize,
    },
    CurrentSource,
    Vcvs {
        controls: [Node; 2],
        branch: usize,
    },
    Vccs {
        controls: [Node; 2],
    },
    /// The controlling voltage source's branch.
    Cccs {
        control: usize,
    },
    Ccvs {
        control: usize,
        branch: usize,
    },
    /// Its parameters in `DIODE_PARAMETERS`' order, and the node between
    /// its series resistance and junction, if it has one.
    Diode {
        parameters: Vec<Option<Property>>,
        internal: Option<usize>,
    },
}

/// A component as the solver sees it.
#[derive(Debug, Clone)]
pub(super) struct Part {
    name: String,
    nodes: [Node; 2],
    kind: PartKind,
    /// Its value in SI; a diode's are its parameters.
    value: Option<Property>,
}

/// A component as compiled from the model, before its unknowns are
/// numbered.
pub(super) enum Device {
    Resistor,
    Inductor,
    Capacitor,
    VoltageSource,
    CurrentSource,
    Vcvs([String; 2]),
    Vccs([String; 2]),
    Cccs(String),
    Ccvs(String),
    Diode(Vec<Option<Property>>),
}

/// One component to compile: its name, nodes, kind and value.
pub(super) struct Entry {
    pub name: String,
    pub nodes: [String; 2],
    pub device: Device,
    pub value: Option<Property>,
}

/// A circuit's netlist, its nodes and unknowns numbered.
#[derive(Debug, Clone)]
pub(super) struct Netlist {
    /// Radians from +x towards +y.
    pub angle: f64,
    /// m.
    pub pitch: f64,
    parts: Vec<Part>,
    /// Couplings: two inductor indices and k.
    couplings: Vec<(usize, usize, Property)>,
    inductors: usize,
    /// Nodes other than ground; node 0 is the pin.
    nodes: usize,
    /// Branch unknowns, the pin's last.
    branches: usize,
}

impl Netlist {
    /// Numbers the nodes and unknowns of `entries`, with `couplings`
    /// between inductors by name.
    pub fn new(
        angle: f64,
        pitch: f64,
        entries: Vec<Entry>,
        couplings: Vec<([String; 2], Property)>,
    ) -> Result<Self, String> {
        let mut names: Vec<String> = vec![netlist::PIN.to_owned()];
        let node = |name: &str, names: &mut Vec<String>| -> Node {
            if name == netlist::GROUND {
                return None;
            }
            Some(match names.iter().position(|known| known == name) {
                Some(index) => index,
                None => {
                    names.push(name.to_owned());
                    names.len() - 1
                }
            })
        };
        for entry in &entries {
            for name in &entry.nodes {
                node(name, &mut names);
            }
        }
        let joined = names.len();
        let known = |name: &str, names: &mut Vec<String>, part: &str| -> Result<Node, String> {
            if name == netlist::GROUND {
                return Ok(None);
            }
            names
                .iter()
                .take(joined)
                .position(|known| known == name)
                .map(Some)
                .ok_or_else(|| {
                    format!("'{part}' is controlled by node '{name}', which joins nothing")
                })
        };
        let mut branches = 0;
        let mut inductors = Vec::new();
        let mut voltage_sources = Vec::new();
        let mut parts = Vec::new();
        let mut pending = Vec::new();
        for entry in entries {
            let nodes = [
                node(&entry.nodes[0], &mut names),
                node(&entry.nodes[1], &mut names),
            ];
            let mut branch = || {
                branches += 1;
                branches - 1
            };
            let kind = match entry.device {
                Device::Resistor => PartKind::Resistor,
                Device::Capacitor => PartKind::Capacitor,
                Device::Inductor => {
                    inductors.push(entry.name.clone());
                    PartKind::Inductor {
                        index: inductors.len() - 1,
                        branch: branch(),
                    }
                }
                Device::VoltageSource => {
                    let branch = branch();
                    voltage_sources.push((entry.name.clone(), branch));
                    PartKind::VoltageSource { branch }
                }
                Device::CurrentSource => PartKind::CurrentSource,
                Device::Vcvs(controls) => PartKind::Vcvs {
                    controls: [
                        known(&controls[0], &mut names, &entry.name)?,
                        known(&controls[1], &mut names, &entry.name)?,
                    ],
                    branch: branch(),
                },
                Device::Vccs(controls) => PartKind::Vccs {
                    controls: [
                        known(&controls[0], &mut names, &entry.name)?,
                        known(&controls[1], &mut names, &entry.name)?,
                    ],
                },
                Device::Cccs(control) => {
                    pending.push((parts.len(), control));
                    PartKind::Cccs { control: 0 }
                }
                Device::Ccvs(control) => {
                    pending.push((parts.len(), control));
                    PartKind::Ccvs {
                        control: 0,
                        branch: branch(),
                    }
                }
                Device::Diode(parameters) => {
                    // A series resistance needs a node inside the diode.
                    let internal = parameters[2].is_some().then(|| {
                        names.push(format!("{}#junction", entry.name));
                        names.len() - 1
                    });
                    PartKind::Diode {
                        parameters,
                        internal,
                    }
                }
            };
            parts.push(Part {
                name: entry.name,
                nodes,
                kind,
                value: entry.value,
            });
        }
        for (index, control) in pending {
            let found = voltage_sources
                .iter()
                .find(|(name, _)| *name == control)
                .map(|&(_, branch)| branch)
                .ok_or_else(|| format!("'{control}' is not a voltage source"))?;
            match &mut parts[index].kind {
                PartKind::Cccs { control } | PartKind::Ccvs { control, .. } => *control = found,
                _ => unreachable!("only current-controlled sources wait for their control"),
            }
        }
        let couplings = couplings
            .into_iter()
            .map(|(pair, k)| {
                let index = |name: &str| {
                    inductors
                        .iter()
                        .position(|known| known == name)
                        .ok_or_else(|| format!("'{name}' is not an inductor"))
                };
                Ok((index(&pair[0])?, index(&pair[1])?, k))
            })
            .collect::<Result<_, String>>()?;
        Ok(Self {
            angle,
            pitch,
            parts,
            couplings,
            inductors: inductors.len(),
            nodes: names.len(),
            branches: branches + 1,
        })
    }

    fn unknowns(&self) -> usize {
        self.nodes + self.branches
    }

    fn pin_branch(&self) -> usize {
        self.nodes + self.branches - 1
    }

    /// The values at the runtime's time: each part's value and diode, and
    /// the inverse inductance matrix.
    pub fn values(
        &self,
        runtime: Option<&ExpressionRuntime>,
        diode: &mut DiodeAt,
    ) -> Result<Values, String> {
        let mut values = Vec::with_capacity(self.parts.len());
        let mut diodes = Vec::with_capacity(self.parts.len());
        let mut inductance = vec![0.0; self.inductors * self.inductors];
        for part in &self.parts {
            let value = part
                .value
                .as_ref()
                .map_or(0.0, |value| value.value(runtime, 0));
            let positive = matches!(
                part.kind,
                PartKind::Resistor | PartKind::Capacitor | PartKind::Inductor { .. }
            );
            if positive && (value.is_nan() || value <= 0.0) {
                return Err(format!(
                    "'{}' has value {value}; it must stay positive",
                    part.name
                ));
            }
            if let PartKind::Inductor { index, .. } = part.kind {
                inductance[index * self.inductors + index] = value;
            }
            diodes.push(match &part.kind {
                PartKind::Diode { parameters, .. } => {
                    let found = diode(parameters, &part.name)?;
                    if parameters[2].is_some()
                        && (found.series_resistance.is_nan() || found.series_resistance <= 0.0)
                    {
                        return Err(format!(
                            "'{}' has a series resistance of {}; in a circuit it must stay \
                             positive when given",
                            part.name, found.series_resistance
                        ));
                    }
                    Some(found)
                }
                _ => None,
            });
            values.push(value);
        }
        for &(a, b, ref k) in &self.couplings {
            let k = k.value(runtime, 0);
            let n = self.inductors;
            let mutual = k * (inductance[a * n + a] * inductance[b * n + b]).sqrt();
            inductance[a * n + b] += mutual;
            inductance[b * n + a] += mutual;
        }
        let inverse = invert(&inductance, self.inductors).ok_or(
            "its inductors' couplings leave no inverse inductance: keep each coefficient below 1",
        )?;
        Ok(Values {
            values,
            diodes,
            inductance,
            inverse,
        })
    }

    /// The circuit at rest at its DC operating point with the pin at 0 V,
    /// with `values` at time 0.
    pub fn rest(&self, values: &Values) -> Result<State, String> {
        let mut state = State {
            voltages: vec![0.0; self.nodes],
            means: vec![0.0; self.branches],
            parts: vec![PartState::default(); self.parts.len()],
            flux: vec![0.0; self.inductors],
            currents: vec![0.0; self.inductors],
            dissipated: 0.0,
            rest: Rest::default(),
        };
        let x = self.newton(&mut state, values, Mode::Rest)?;
        self.settle(&mut state, values, &x, Mode::Rest);
        state.rest = Rest {
            voltages: state.voltages.clone(),
            parts: state.parts.clone(),
            currents: state.currents.clone(),
        };
        Ok(state)
    }

    /// Advances the circuit one step: `free` the field the node would have
    /// without the sheet, `cb` the node's coefficient and `sign` ±1. Gives
    /// the pin's current averaged over the step, A.
    pub fn step(
        &self,
        state: &mut State,
        values: &Values,
        free: f64,
        cb: f64,
        sign: f64,
        dt: f64,
    ) -> Result<f64, String> {
        let mode = Mode::Step {
            dt,
            drive: sign * self.pitch * free,
            cb,
        };
        let x = self.newton(state, values, mode)?;
        let pin = x[self.pin_branch()];
        state.dissipated += self.dissipation(state, values, &x, dt);
        self.settle(state, values, &x, mode);
        Ok(pin)
    }

    /// What the deviation from the operating point turned to heat, and the
    /// energy it holds now, J per circuit.
    pub fn books(&self, state: &State, values: &Values) -> (f64, f64) {
        (state.dissipated, self.energy(state, values))
    }

    /// The voltage between two nodes in `x`.
    fn across(x: &[f64], nodes: [Node; 2]) -> f64 {
        nodes[0].map_or(0.0, |k| x[k]) - nodes[1].map_or(0.0, |k| x[k])
    }

    /// The nodes of a diode's junction: after its series resistance, to its
    /// cathode.
    fn junction(part: &Part, internal: Option<usize>) -> [Node; 2] {
        [internal.or(part.nodes[0]), part.nodes[1]]
    }

    /// Solves the step or the operating point, from the last state.
    fn newton(&self, state: &mut State, values: &Values, mode: Mode) -> Result<Vec<f64>, String> {
        let n = self.unknowns();
        let mut x: Vec<f64> = state.voltages.iter().chain(&state.means).copied().collect();
        let nonlinear = values.diodes.iter().any(Option::is_some);
        // Each diode's junction voltage the last linearization used.
        let mut linear: Vec<f64> = self
            .parts
            .iter()
            .map(|part| match &part.kind {
                PartKind::Diode { internal, .. } => {
                    Self::across(&state.voltages, Self::junction(part, *internal))
                }
                _ => 0.0,
            })
            .collect();
        for iteration in 0..ITERATIONS {
            let mut limited = false;
            for (index, part) in self.parts.iter().enumerate() {
                if let (PartKind::Diode { internal, .. }, Some(diode)) =
                    (&part.kind, &values.diodes[index])
                {
                    let u = Self::across(&x, Self::junction(part, *internal));
                    let (next, was) = limit(u, linear[index], diode);
                    limited |= was && iteration > 0;
                    linear[index] = next;
                }
            }
            let (residual, jacobian) = self.assemble(state, values, &x, &linear, mode);
            let step = solve(jacobian, residual.iter().map(|r| -r).collect(), n).ok_or(
                "its equations have no unique solution: a node without a path to the rest, \
                 or a loop of voltage sources and inductors",
            )?;
            let mut largest: f64 = 0.0;
            for (value, delta) in x.iter_mut().zip(&step) {
                *value += delta;
                largest = largest.max(delta.abs() / (1.0 + value.abs()));
            }
            if !nonlinear || (largest < 1e-12 && !limited) {
                return Ok(x);
            }
        }
        Err("its diodes did not converge".into())
    }

    /// The residual of every equation at `x` and its Jacobian, diodes
    /// linearized at their `linear` junction voltages.
    fn assemble(
        &self,
        state: &State,
        values: &Values,
        x: &[f64],
        linear: &[f64],
        mode: Mode,
    ) -> (Vec<f64>, Vec<f64>) {
        let n = self.unknowns();
        let mut residual = vec![0.0; n];
        let mut jacobian = vec![0.0; n * n];
        let rest = matches!(mode, Mode::Rest);
        let dt = match mode {
            Mode::Step { dt, .. } => dt,
            Mode::Rest => f64::INFINITY,
        };
        // A current `value` from `nodes[0]` to `nodes[1]`, with its slopes
        // against unknowns.
        let mut flow = |nodes: [Node; 2], value: f64, slopes: &[(usize, f64)]| {
            for (node, sign) in [(nodes[0], 1.0), (nodes[1], -1.0)] {
                if let Some(row) = node {
                    residual[row] += sign * value;
                    for &(column, slope) in slopes {
                        jacobian[row * n + column] += sign * slope;
                    }
                }
            }
        };
        // Slopes of the voltage between `nodes` times `factor`.
        let slopes_of = |nodes: [Node; 2], factor: f64| -> Vec<(usize, f64)> {
            let mut slopes = Vec::with_capacity(2);
            if let Some(k) = nodes[0] {
                slopes.push((k, factor));
            }
            if let Some(k) = nodes[1] {
                slopes.push((k, -factor));
            }
            slopes
        };
        let mut rows: Vec<Row> = Vec::new();
        for (index, part) in self.parts.iter().enumerate() {
            let value = values.values[index];
            let old = &state.parts[index];
            let u = Self::across(x, part.nodes);
            match &part.kind {
                PartKind::Resistor => {
                    let g = 1.0 / value;
                    if rest {
                        flow(part.nodes, g * u, &slopes_of(part.nodes, g));
                    } else {
                        flow(
                            part.nodes,
                            (g * u + old.current) / 2.0,
                            &slopes_of(part.nodes, g / 2.0),
                        );
                    }
                }
                PartKind::Capacitor => {
                    if !rest {
                        flow(
                            part.nodes,
                            (value * u - old.charge) / dt,
                            &slopes_of(part.nodes, value / dt),
                        );
                    }
                }
                &PartKind::Inductor { index, branch } => {
                    let column = self.nodes + branch;
                    flow(part.nodes, x[column], &[(column, 1.0)]);
                    if rest {
                        // A short.
                        rows.push((column, u, slopes_of(part.nodes, 1.0)));
                    } else {
                        // Ī − Σ Γ (Φ + Δt (u⁺ + u)/2)/2 − i/2 = 0.
                        let m = self.inductors;
                        let mut value = x[column] - state.currents[index] / 2.0;
                        let mut slopes = vec![(column, 1.0)];
                        for other in &self.parts {
                            let PartKind::Inductor { index: j, .. } = other.kind else {
                                continue;
                            };
                            let gamma = values.inverse[index * m + j];
                            if gamma == 0.0 {
                                continue;
                            }
                            let before = Self::across(&state.voltages, other.nodes);
                            let now = Self::across(x, other.nodes);
                            value -= gamma * (state.flux[j] + dt * (now + before) / 2.0) / 2.0;
                            slopes.extend(slopes_of(other.nodes, -gamma * dt / 4.0));
                        }
                        rows.push((column, value, slopes));
                    }
                }
                &PartKind::VoltageSource { branch } => {
                    let column = self.nodes + branch;
                    flow(part.nodes, x[column], &[(column, 1.0)]);
                    rows.push((column, u - value, slopes_of(part.nodes, 1.0)));
                }
                PartKind::CurrentSource => {
                    let mean = if rest {
                        value
                    } else {
                        (value + old.current) / 2.0
                    };
                    flow(part.nodes, mean, &[]);
                }
                &PartKind::Vcvs { controls, branch } => {
                    let column = self.nodes + branch;
                    flow(part.nodes, x[column], &[(column, 1.0)]);
                    let mut slopes = slopes_of(part.nodes, 1.0);
                    slopes.extend(slopes_of(controls, -value));
                    rows.push((column, u - value * Self::across(x, controls), slopes));
                }
                &PartKind::Vccs { controls } => {
                    let uc = Self::across(x, controls);
                    if rest {
                        flow(part.nodes, value * uc, &slopes_of(controls, value));
                    } else {
                        flow(
                            part.nodes,
                            (value * uc + old.current) / 2.0,
                            &slopes_of(controls, value / 2.0),
                        );
                    }
                }
                &PartKind::Cccs { control } => {
                    let column = self.nodes + control;
                    flow(part.nodes, value * x[column], &[(column, value)]);
                }
                &PartKind::Ccvs { control, branch } => {
                    // ū = r Ī, as a resistor's ū and Ī are related.
                    let column = self.nodes + branch;
                    let controlling = self.nodes + control;
                    flow(part.nodes, x[column], &[(column, 1.0)]);
                    let (mean, weight) = if rest {
                        (u, 1.0)
                    } else {
                        ((u + Self::across(&state.voltages, part.nodes)) / 2.0, 0.5)
                    };
                    let mut slopes = slopes_of(part.nodes, weight);
                    slopes.push((controlling, -value));
                    rows.push((column, mean - value * x[controlling], slopes));
                }
                PartKind::Diode { internal, .. } => {
                    let diode = values.diodes[index]
                        .as_ref()
                        .expect("a diode has its model");
                    let junction = Self::junction(part, *internal);
                    if let Some(inner) = *internal {
                        let resistor = [part.nodes[0], Some(inner)];
                        let g = 1.0 / diode.series_resistance;
                        let ur = Self::across(x, resistor);
                        if rest {
                            flow(resistor, g * ur, &slopes_of(resistor, g));
                        } else {
                            flow(
                                resistor,
                                (g * ur + old.extra_current) / 2.0,
                                &slopes_of(resistor, g / 2.0),
                            );
                        }
                    }
                    // Linearized at the limited junction voltage.
                    let v = linear[index];
                    let uj = Self::across(x, junction);
                    let (id, gd) = diode.current(v);
                    if rest {
                        flow(junction, id + gd * (uj - v), &slopes_of(junction, gd));
                    } else {
                        let (q, c) = diode.charge(v);
                        let mean = (old.current + id) / 2.0 + (q - old.charge) / dt;
                        let slope = gd / 2.0 + c / dt;
                        flow(
                            junction,
                            mean + slope * (uj - v),
                            &slopes_of(junction, slope),
                        );
                        let cp = diode.parallel_capacitance;
                        if cp > 0.0 {
                            flow(
                                part.nodes,
                                (cp * u - old.extra_charge) / dt,
                                &slopes_of(part.nodes, cp / dt),
                            );
                        }
                    }
                }
            }
        }
        for k in 0..self.nodes {
            if rest {
                residual[k] += GMIN * x[k];
                jacobian[k * n + k] += GMIN;
            } else {
                residual[k] += GMIN * (x[k] + state.voltages[k]) / 2.0;
                jacobian[k * n + k] += GMIN / 2.0;
            }
        }
        // The pin: its current enters node 0 from the field.
        let pin = self.pin_branch();
        residual[0] -= x[pin];
        jacobian[pin] -= 1.0;
        match mode {
            Mode::Rest => rows.push((
                pin,
                x[0] + REST_PIN * x[pin],
                vec![(0, 1.0), (pin, REST_PIN)],
            )),
            Mode::Step { drive, cb, .. } => {
                rows.push((pin, x[0] + cb * x[pin] - drive, vec![(0, 1.0), (pin, cb)]))
            }
        }
        for (row, value, slopes) in rows {
            residual[row] += value;
            for (column, slope) in slopes {
                jacobian[row * n + column] += slope;
            }
        }
        (residual, jacobian)
    }

    /// Takes `x` as the new state.
    fn settle(&self, state: &mut State, values: &Values, x: &[f64], mode: Mode) {
        let rest = matches!(mode, Mode::Rest);
        for (index, part) in self.parts.iter().enumerate() {
            let value = values.values[index];
            let u = Self::across(x, part.nodes);
            let saved = &mut state.parts[index];
            match &part.kind {
                PartKind::Resistor => saved.current = u / value,
                PartKind::Capacitor => saved.charge = value * u,
                PartKind::CurrentSource => saved.current = value,
                &PartKind::Vccs { controls } => {
                    saved.current = value * Self::across(x, controls);
                }
                PartKind::Diode { internal, .. } => {
                    let diode = values.diodes[index]
                        .as_ref()
                        .expect("a diode has its model");
                    let uj = Self::across(x, Self::junction(part, *internal));
                    saved.current = diode.current(uj).0;
                    saved.charge = diode.charge(uj).0;
                    if let Some(inner) = *internal {
                        saved.extra_current =
                            Self::across(x, [part.nodes[0], Some(inner)]) / diode.series_resistance;
                    }
                    saved.extra_charge = diode.parallel_capacitance * u;
                }
                _ => {}
            }
        }
        let m = self.inductors;
        if rest {
            for part in &self.parts {
                if let PartKind::Inductor { index, branch } = part.kind {
                    state.currents[index] = x[self.nodes + branch];
                }
            }
            for a in 0..m {
                state.flux[a] = (0..m)
                    .map(|b| values.inductance[a * m + b] * state.currents[b])
                    .sum();
            }
        } else if let Mode::Step { dt, .. } = mode {
            for part in &self.parts {
                if let PartKind::Inductor { index, .. } = part.kind {
                    let before = Self::across(&state.voltages, part.nodes);
                    let now = Self::across(x, part.nodes);
                    state.flux[index] += dt * (now + before) / 2.0;
                }
            }
            for a in 0..m {
                state.currents[a] = (0..m)
                    .map(|b| values.inverse[a * m + b] * state.flux[b])
                    .sum();
            }
        }
        state.voltages.copy_from_slice(&x[..self.nodes]);
        state.means.copy_from_slice(&x[self.nodes..]);
    }

    /// What the deviation turns to heat in resistors and junctions over the
    /// step to `x`, J.
    fn dissipation(&self, state: &State, values: &Values, x: &[f64], dt: f64) -> f64 {
        let rest = &state.rest;
        // The deviation's mean voltage across `nodes`.
        let mean = |nodes: [Node; 2]| {
            (Self::across(x, nodes) + Self::across(&state.voltages, nodes)) / 2.0
                - Self::across(&rest.voltages, nodes)
        };
        let mut heat: f64 = (0..self.nodes)
            .map(|k| {
                let deviation = mean([Some(k), None]);
                dt * GMIN * deviation * deviation
            })
            .sum();
        for (index, part) in self.parts.iter().enumerate() {
            let (old, at) = (&state.parts[index], &rest.parts[index]);
            match &part.kind {
                PartKind::Resistor => {
                    let u = Self::across(x, part.nodes);
                    let current = (u / values.values[index] + old.current) / 2.0;
                    heat += dt * mean(part.nodes) * (current - at.current);
                }
                PartKind::Diode { internal, .. } => {
                    let diode = values.diodes[index]
                        .as_ref()
                        .expect("a diode has its model");
                    let junction = Self::junction(part, *internal);
                    let id = diode.current(Self::across(x, junction)).0;
                    heat += dt * mean(junction) * ((old.current + id) / 2.0 - at.current);
                    if let Some(inner) = *internal {
                        let resistor = [part.nodes[0], Some(inner)];
                        let i = Self::across(x, resistor) / diode.series_resistance;
                        heat += dt
                            * mean(resistor)
                            * ((i + old.extra_current) / 2.0 - at.extra_current);
                    }
                }
                _ => {}
            }
        }
        heat
    }

    /// The energy the deviation from the operating point holds in `state`,
    /// J.
    fn energy(&self, state: &State, values: &Values) -> f64 {
        let (v, rest) = (&state.voltages, &state.rest);
        let deviation =
            |nodes: [Node; 2]| Self::across(v, nodes) - Self::across(&rest.voltages, nodes);
        let mut energy = 0.0;
        for (index, part) in self.parts.iter().enumerate() {
            let du = deviation(part.nodes);
            match &part.kind {
                PartKind::Capacitor => energy += values.values[index] * du * du / 2.0,
                PartKind::Diode { internal, .. } => {
                    let diode = values.diodes[index]
                        .as_ref()
                        .expect("a diode has its model");
                    let junction = Self::junction(part, *internal);
                    let at = Self::across(&rest.voltages, junction);
                    let biased = Biased { diode, at };
                    energy += biased.energy(Self::across(v, junction) - at)
                        + diode.parallel_capacitance * du * du / 2.0;
                }
                _ => {}
            }
        }
        let m = self.inductors;
        for a in 0..m {
            for b in 0..m {
                energy += values.inductance[a * m + b]
                    * (state.currents[a] - rest.currents[a])
                    * (state.currents[b] - rest.currents[b])
                    / 2.0;
            }
        }
        energy
    }
}

/// A branch equation: its row, residual and slopes against unknowns.
type Row = (usize, f64, Vec<(usize, f64)>);

/// Gives a diode's model from its parameters and name.
pub(super) type DiodeAt<'a> = dyn FnMut(&[Option<Property>], &str) -> Result<Diode, String> + 'a;

/// What the equations are solved for.
#[derive(Debug, Clone, Copy)]
enum Mode {
    /// The DC operating point with the pin at 0 V.
    Rest,
    /// One step, the field a source of `drive` behind `cb` at the pin.
    Step { dt: f64, drive: f64, cb: f64 },
}

/// A circuit's values at one time.
#[derive(Debug, Clone)]
pub(super) struct Values {
    values: Vec<f64>,
    diodes: Vec<Option<Diode>>,
    /// The inductance matrix, H, row-major.
    inductance: Vec<f64>,
    inverse: Vec<f64>,
}

/// What a part keeps between steps: its current and charge at the end of
/// the last step; a diode's junction ones, and its series resistance's
/// current and parallel capacitance's charge.
#[derive(Debug, Clone, Copy, Default)]
struct PartState {
    current: f64,
    charge: f64,
    extra_current: f64,
    extra_charge: f64,
}

/// A circuit during a run.
#[derive(Debug, Clone)]
pub(super) struct State {
    voltages: Vec<f64>,
    /// The branches' currents over the last step.
    means: Vec<f64>,
    parts: Vec<PartState>,
    /// The inductors' flux and current, Wb and A.
    flux: Vec<f64>,
    currents: Vec<f64>,
    /// What the deviation from the operating point turned to heat, J.
    dissipated: f64,
    rest: Rest,
}

/// The operating point a run starts from.
#[derive(Debug, Clone, Default)]
struct Rest {
    voltages: Vec<f64>,
    parts: Vec<PartState>,
    /// The inductors' currents, A.
    currents: Vec<f64>,
}

/// SPICE's limit on a junction voltage's change between iterations: past
/// the critical voltage, a step of the exponential's argument becomes a
/// step of its logarithm.
fn limit(new: f64, old: f64, diode: &Diode) -> (f64, bool) {
    let vt = diode.thermal();
    let critical = vt * (vt / (std::f64::consts::SQRT_2 * diode.saturation_current)).ln();
    if new > critical && (new - old).abs() > 2.0 * vt {
        let limited = if old > 0.0 {
            let argument = 1.0 + (new - old) / vt;
            if argument > 0.0 {
                old + vt * argument.ln()
            } else {
                critical
            }
        } else {
            vt * (new / vt).ln()
        };
        (limited, true)
    } else {
        (new, false)
    }
}

/// Solves `a x = b` for an n×n row-major `a` by elimination with partial
/// pivoting, its rows scaled to a largest entry of 1 first, so GMIN's rows
/// weigh as the rest; `None` if `a` is singular.
fn solve(mut a: Vec<f64>, mut b: Vec<f64>, n: usize) -> Option<Vec<f64>> {
    for r in 0..n {
        let scale = a[r * n..(r + 1) * n]
            .iter()
            .fold(0.0f64, |m, v| m.max(v.abs()));
        if scale == 0.0 {
            return None;
        }
        for value in &mut a[r * n..(r + 1) * n] {
            *value /= scale;
        }
        b[r] /= scale;
    }
    for k in 0..n {
        let pivot = (k..n).max_by(|&i, &j| a[i * n + k].abs().total_cmp(&a[j * n + k].abs()))?;
        if a[pivot * n + k].abs() <= 1e-13 {
            return None;
        }
        if pivot != k {
            for c in 0..n {
                a.swap(k * n + c, pivot * n + c);
            }
            b.swap(k, pivot);
        }
        let diagonal = a[k * n + k];
        for r in k + 1..n {
            let factor = a[r * n + k] / diagonal;
            if factor == 0.0 {
                continue;
            }
            for c in k..n {
                a[r * n + c] -= factor * a[k * n + c];
            }
            b[r] -= factor * b[k];
        }
    }
    for k in (0..n).rev() {
        let sum: f64 = (k + 1..n).map(|c| a[k * n + c] * b[c]).sum();
        b[k] = (b[k] - sum) / a[k * n + k];
    }
    Some(b)
}

/// The inverse of a symmetric positive-definite n×n matrix; `None` if it is
/// not positive definite.
fn invert(matrix: &[f64], n: usize) -> Option<Vec<f64>> {
    // Cholesky: positive definite exactly when every pivot is positive.
    let mut lower = vec![0.0; n * n];
    for i in 0..n {
        for j in 0..=i {
            let sum: f64 = (0..j).map(|k| lower[i * n + k] * lower[j * n + k]).sum();
            if i == j {
                let pivot = matrix[i * n + i] - sum;
                if pivot.is_nan() || pivot <= 1e-12 * matrix[i * n + i] {
                    return None;
                }
                lower[i * n + i] = pivot.sqrt();
            } else {
                lower[i * n + j] = (matrix[i * n + j] - sum) / lower[j * n + j];
            }
        }
    }
    let mut inverse = vec![0.0; n * n];
    for column in 0..n {
        let mut e = vec![0.0; n];
        e[column] = 1.0;
        let x = solve(matrix.to_vec(), e, n)?;
        for row in 0..n {
            inverse[row * n + column] = x[row];
        }
    }
    Some(inverse)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn constant(value: f64) -> Option<Property> {
        Some(Property::Constant(value))
    }

    fn entry(name: &str, nodes: [&str; 2], device: Device, value: f64) -> Entry {
        Entry {
            name: name.into(),
            nodes: nodes.map(str::to_owned),
            device,
            value: constant(value),
        }
    }

    fn no_diode(_: &[Option<Property>], _: &str) -> Result<Diode, String> {
        Ok(Diode::default())
    }

    #[test]
    fn a_divider_rests_at_its_dc_point() {
        // V1 = 2 V through 1 Ω and 3 Ω to ground; the pin at the middle is
        // held near 0 V, so the pin carries the 2 A of V1 through 1 Ω.
        let netlist = Netlist::new(
            0.0,
            1.0,
            vec![
                entry("V1", ["2", "0"], Device::VoltageSource, 2.0),
                entry("R1", ["2", "1"], Device::Resistor, 1.0),
                entry("R2", ["1", "0"], Device::Resistor, 3.0),
                entry("L1", ["1", "3"], Device::Inductor, 1e-9),
                entry("C1", ["3", "0"], Device::Capacitor, 1e-12),
            ],
            Vec::new(),
        )
        .unwrap();
        let values = netlist.values(None, &mut no_diode).unwrap();
        let state = netlist.rest(&values).unwrap();
        assert!(
            (state.means[netlist.branches - 1] + 2.0).abs() < 1e-5,
            "{state:?}"
        );
        assert!((state.voltages[1] - 2.0).abs() < 1e-9);
        assert_eq!(netlist.books(&state, &values), (0.0, 0.0));
    }

    #[test]
    fn a_resistor_steps_as_a_thevenin_divider() {
        // The field as 1 V behind cb = 1 Ω into 3 Ω: the pin at 0.75 V.
        let netlist = Netlist::new(
            0.0,
            1.0,
            vec![entry("R", ["1", "0"], Device::Resistor, 3.0)],
            Vec::new(),
        )
        .unwrap();
        let values = netlist.values(None, &mut no_diode).unwrap();
        let mut state = netlist.rest(&values).unwrap();
        let mean = netlist
            .step(&mut state, &values, 1.0, 1.0, 1.0, 1e-12)
            .unwrap();
        // The mean current is half the end current, the resistor's last
        // current being 0: Ī = (V/3)/2 and V = 1 − Ī.
        let v = state.voltages[0];
        assert!((v - 6.0 / 7.0).abs() < 1e-12, "{v}");
        assert!((mean - (1.0 - v)).abs() < 1e-12);
    }

    #[test]
    fn coupling_at_one_has_no_inverse() {
        let netlist = Netlist::new(
            0.0,
            1.0,
            vec![
                entry("L1", ["1", "0"], Device::Inductor, 1e-9),
                entry("L2", ["2", "0"], Device::Inductor, 1e-9),
                entry("R", ["2", "0"], Device::Resistor, 1.0),
            ],
            vec![(["L1".into(), "L2".into()], Property::Constant(1.0))],
        )
        .unwrap();
        assert!(netlist.values(None, &mut no_diode).is_err());
    }
}
