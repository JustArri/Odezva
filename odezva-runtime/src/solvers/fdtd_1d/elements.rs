//! Lumped elements: sheets of RLC circuit at nodes.
//!
//! A sheet at node i carries a surface current J (A/m) along E. The node's
//! update `ε d (E⁺ − E)/Δt = −ΔH − σ d Ē − J̄` takes the current averaged
//! over the step, and the element's own relations advance by the
//! trapezoidal rule, so J̄ = α E⁺ + β and the node solves for E⁺ exactly:
//! second order, and stable for any values.
//!
//! Time-varying values work in charge and flux (q = C V, Φ = L I), so the
//! energy the modulation gives is what the element's books do not hold:
//! dissipated + stored − delivered.
//!
//! A discrete port is a sheet too: a resistor R in series with a source
//! V_s, so J = (E − V_s)/R. Its resistance belongs to the port, so it is
//! left out of the elements' books and energy balance rows.
//!
//! A voltage or current source is a sheet too: a square array of ideal
//! sources of period p along a direction. Driven, a voltage source sets
//! E = V/p at its node and a current source carries J = −I/p; idle, the
//! first is a short along its direction and the second open. What they
//! deliver is the run's incoming power, not an element's.
//!
//! A lossy metal's face is a sheet too: its surface admittance as series
//! R–L branches in parallel, each with its own current. Their heat is the
//! metal's, so the balance gives it the material's row.
//!
//! A Touchstone block is a sheet of its fitted admittance per square,
//! J = (G + sC + Σ rₖ/(s − pₖ)) E: a state per pole, i' = p i + r E, by the
//! trapezoidal rule as the rest, a pair's current 2 Re i. Its books have no
//! circuit to split delivered energy into heat and storage, so they count
//! what C does not hold as dissipated: exact once the block has let go.
//!
//! A circuit is a square array of a netlist of period p along a direction,
//! as a diode sheet is: each copy sees V₁ − V₀ = ±E·p and carries ±J·p. Its
//! modified nodal analysis ([`circuit`]) takes the node as a Thévenin
//! source and solves for the pin's mean current, so the node's E⁺ follows.
//! Its books count the deviation from its DC operating point, so a bias
//! network's own steady heat is left out.
//!
//! A diode sheet is a square array of diodes of period p along a direction
//! in the plane: each sees V = ±E·p and carries ±J·p, the sign by its
//! direction against the run's polarization. Its junction voltage solves
//! the step with a bracketed Newton iteration: the junction charge by the
//! change over the step, its current and the series resistance by the
//! trapezoidal rule.

use super::{
    circuit::{self, Device, Entry},
    diode::{Biased, Diode},
    grid::Grid,
    medium::Property,
};
use crate::{
    data::{
        element::{Circuit, DIODE_PARAMETERS, DiodeBias, ElementId, Topology},
        excitation::{ExcitationId, ExcitationKind},
        field::{ExprField, Quantity},
        material::{
            MaterialId,
            lossy_metal::{self, Branch},
        },
        model::Model,
        netlist::Component,
    },
    expressions::{
        ExpressionId,
        engine::ExpressionValue,
        runtime::{Coordinate, ExpressionRuntime},
    },
    jobs::{results::Complex, solver::SolverInput},
};

/// What a sheet is in the project.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Owner {
    Element(ElementId),
    Port(ExcitationId),
    Source(ExcitationId),
    /// The face of a lossy metal.
    Surface(MaterialId),
}

/// An element or a discrete port as the solver sees it.
pub(super) struct Lumped {
    pub owner: Owner,
    pub name: String,
    /// Its position, m.
    pub z: f64,
    /// The node it sits on, once the grid is built.
    pub node: usize,
    kind: Kind,
}

/// What a sheet holds.
enum Kind {
    Rlc {
        topology: Topology,
        resistance: Option<Property>,
        inductance: Option<Property>,
        capacitance: Option<Property>,
    },
    Diode(Box<DiodeSheet>),
    Source(SourceSheet),
    Surface(Vec<Branch>),
    Block(Box<BlockSheet>),
    Circuit(Box<circuit::Netlist>),
}

/// A Touchstone block's fitted admittance per square.
struct BlockSheet {
    /// S.
    conductance: f64,
    /// F.
    capacitance: f64,
    /// Pole and residue, rad/s, and how many it stands for: 2 for a pair.
    poles: Vec<(Complex, Complex, f64)>,
}

impl BlockSheet {
    /// A pole's state update `i⁺ = α i + β (E⁺ + E)`.
    fn coefficients(pole: Complex, residue: Complex, dt: f64) -> (Complex, Complex) {
        let one = Complex::new(1.0, 0.0);
        let denominator = one - pole * (dt / 2.0);
        (
            (one + pole * (dt / 2.0)) / denominator,
            residue * (dt / 2.0) / denominator,
        )
    }
}

/// A sheet of ideal sources.
struct SourceSheet {
    /// A voltage source, or else a current source.
    voltage: bool,
    /// Radians from +x towards +y.
    angle: f64,
    /// m.
    pitch: f64,
    /// Peak V or A for the signal's peak.
    amplitude: f64,
}

/// A sheet of diodes: their direction and period, and their parameters in
/// the order of [`element::Diode::parameters`], absent ones `None`.
struct DiodeSheet {
    /// Radians from +x towards +y.
    angle: f64,
    /// m.
    pitch: f64,
    parameters: Vec<Option<Property>>,
    bias: Option<DiodeBias<f64>>,
}

impl Lumped {
    /// "element 'tank'" or "discrete port 'feed'", for messages.
    fn what(&self) -> String {
        let noun = match (&self.owner, &self.kind) {
            (Owner::Element(_), Kind::Block(_)) => "Touchstone block",
            (Owner::Element(_), Kind::Circuit(_)) => "circuit",
            (Owner::Element(_), _) => "element",
            (Owner::Surface(_), _) => "lossy metal",
            (Owner::Port(_), _) => "discrete port",
            (Owner::Source(_), Kind::Source(SourceSheet { voltage: true, .. })) => "voltage source",
            (Owner::Source(_), _) => "current source",
        };
        format!("{noun} '{}'", self.name)
    }

    /// Whether it belongs to an excitation, whose books are not an
    /// element's.
    pub fn is_excitation(&self) -> bool {
        matches!(self.owner, Owner::Port(_) | Owner::Source(_))
    }
}

/// A discrete port's impedance when the project gives none, Ω.
const DEFAULT_IMPEDANCE: f64 = 50.0;

/// The lowest frequency a lossy metal's surface admittance is fitted
/// from, as a fraction of the highest.
const SURFACE_BAND: f64 = 1e-4;

/// A sheet's values at one time.
#[derive(Debug, Clone, Copy)]
enum Values {
    Rlc(RlcValues),
    Diode(Diode),
}

impl Values {
    fn rlc(&self) -> RlcValues {
        match self {
            Values::Rlc(values) => *values,
            Values::Diode(_) => RlcValues::default(),
        }
    }
}

/// Resistance (Ω), inductance (H) and capacitance (F) at one time; absent
/// parts are `None`.
#[derive(Debug, Clone, Copy, Default)]
struct RlcValues {
    resistance: Option<f64>,
    inductance: Option<f64>,
    capacitance: Option<f64>,
}

impl RlcValues {
    /// 1/R, 1/L and C of a parallel circuit, absent parts open.
    fn parallel(self) -> (f64, f64, f64) {
        (
            self.resistance.map_or(0.0, |r| 1.0 / r),
            self.inductance.map_or(0.0, |l| 1.0 / l),
            self.capacitance.unwrap_or(0.0),
        )
    }

    /// R, L and 1/C of a series circuit, absent parts shorted.
    fn series(self) -> (f64, f64, f64) {
        (
            self.resistance.unwrap_or(0.0),
            self.inductance.unwrap_or(0.0),
            self.capacitance.map_or(0.0, |c| 1.0 / c),
        )
    }
}

/// The project's elements, with a runtime for their time-varying values.
pub(super) struct Elements {
    pub list: Vec<Lumped>,
    expressions: Vec<ExpressionId>,
    /// Project time units per second, for `$t`.
    time_scale: f64,
}

impl Elements {
    /// Whether any value varies in time.
    pub fn time_varying(&self) -> bool {
        !self.expressions.is_empty()
    }

    pub fn new(input: &SolverInput, model: &Model) -> Result<Self, String> {
        let units = input.project.units();
        let definitions = input.project.definition().elements();
        let mut expressions: Vec<ExpressionId> = Vec::new();
        let mut list = Vec::new();
        for element in &model.elements {
            let defined = definitions
                .get(element.id)
                .ok_or_else(|| format!("element '{}' is not in the project", element.name))?;
            let mut property = |value: Option<&ExpressionValue>,
                                field: Option<&ExprField>,
                                quantity: Quantity|
             -> Result<Option<Property>, String> {
                let (Some(value), Some(field)) = (value, field) else {
                    return Ok(None);
                };
                match value {
                    ExpressionValue::Varying { .. } => {
                        let id = field.expression_id();
                        let output = expressions
                            .iter()
                            .position(|&known| known == id)
                            .unwrap_or_else(|| {
                                expressions.push(id);
                                expressions.len() - 1
                            });
                        Ok(Some(Property::Varying {
                            output,
                            scale: units.si_factor(quantity),
                        }))
                    }
                    value => value
                        .constant()
                        .map(|value| Some(Property::Constant(value)))
                        .ok_or_else(|| {
                            format!("element '{}' has a value without a value", element.name)
                        }),
                }
            };
            let kind = match (defined.circuit(), &element.circuit) {
                (
                    Circuit::Rlc {
                        resistance: defined_r,
                        inductance: defined_l,
                        capacitance: defined_c,
                        ..
                    },
                    Circuit::Rlc {
                        topology,
                        resistance,
                        inductance,
                        capacitance,
                    },
                ) => Kind::Rlc {
                    topology: *topology,
                    resistance: property(
                        resistance.as_ref(),
                        defined_r.as_ref(),
                        Quantity::Impedance,
                    )?,
                    inductance: property(
                        inductance.as_ref(),
                        defined_l.as_ref(),
                        Quantity::Inductance,
                    )?,
                    capacitance: property(
                        capacitance.as_ref(),
                        defined_c.as_ref(),
                        Quantity::Capacitance,
                    )?,
                },
                (Circuit::Diode(defined), Circuit::Diode(diode)) => {
                    let constant = |value: &ExpressionValue, what: &str| {
                        value.constant().ok_or_else(|| {
                            format!("element '{}' has no constant {what}", element.name)
                        })
                    };
                    let parameters = defined
                        .parameters()
                        .into_iter()
                        .zip(diode.parameters())
                        .map(|((spec, field), (_, value))| {
                            property(value.as_ref(), field.as_ref(), spec.quantity)
                        })
                        .collect::<Result<_, _>>()?;
                    let bias = match &diode.bias {
                        None => None,
                        Some(DiodeBias::Current(value)) => {
                            Some(DiodeBias::Current(constant(value, "bias current")?))
                        }
                        Some(DiodeBias::Voltage(value)) => {
                            Some(DiodeBias::Voltage(constant(value, "bias voltage")?))
                        }
                    };
                    Kind::Diode(Box::new(DiodeSheet {
                        angle: constant(&diode.angle, "angle")?,
                        pitch: constant(&diode.pitch, "pitch")?,
                        parameters,
                        bias,
                    }))
                }
                (Circuit::Netlist(defined), Circuit::Netlist(netlist)) => {
                    let constant = |value: &ExpressionValue, what: &str| {
                        value.constant().ok_or_else(|| {
                            format!("circuit '{}' has no constant {what}", element.name)
                        })
                    };
                    let mut entries = Vec::new();
                    let mut couplings = Vec::new();
                    for (defined, component) in defined.components.iter().zip(&netlist.components) {
                        let value = match (defined.value(), component.value()) {
                            (Some((spec, field)), Some((_, value))) => {
                                property(Some(value), Some(field), spec.quantity)?
                            }
                            _ => None,
                        };
                        let device = match component {
                            Component::Resistor { .. } => Device::Resistor,
                            Component::Inductor { .. } => Device::Inductor,
                            Component::Capacitor { .. } => Device::Capacitor,
                            Component::VoltageSource { .. } => Device::VoltageSource,
                            Component::CurrentSource { .. } => Device::CurrentSource,
                            Component::Vcvs { controls, .. } => Device::Vcvs(controls.clone()),
                            Component::Vccs { controls, .. } => Device::Vccs(controls.clone()),
                            Component::Cccs { control, .. } => Device::Cccs(control.clone()),
                            Component::Ccvs { control, .. } => Device::Ccvs(control.clone()),
                            Component::Coupling { inductors, .. } => {
                                let k = value.ok_or_else(|| {
                                    format!(
                                        "circuit '{}' has a coupling without a value",
                                        element.name
                                    )
                                })?;
                                couplings.push((inductors.clone(), k));
                                continue;
                            }
                            Component::Diode { parameters, .. } => {
                                let Component::Diode {
                                    parameters: fields, ..
                                } = defined
                                else {
                                    return Err(format!(
                                        "circuit '{}' changed since the model was built",
                                        element.name
                                    ));
                                };
                                Device::Diode(
                                    DIODE_PARAMETERS
                                        .iter()
                                        .map(|spec| {
                                            property(
                                                parameters.get(spec.name),
                                                fields.get(spec.name),
                                                spec.quantity,
                                            )
                                        })
                                        .collect::<Result<_, _>>()?,
                                )
                            }
                        };
                        let nodes = component.nodes().cloned().unwrap_or_default();
                        entries.push(Entry {
                            name: component.name().to_owned(),
                            nodes,
                            device,
                            value,
                        });
                    }
                    Kind::Circuit(Box::new(
                        circuit::Netlist::new(
                            constant(&netlist.angle, "angle")?,
                            constant(&netlist.pitch, "pitch")?,
                            entries,
                            couplings,
                        )
                        .map_err(|error| format!("circuit '{}': {error}", element.name))?,
                    ))
                }
                (Circuit::Touchstone(_), Circuit::Touchstone(_)) => {
                    let fit = element
                        .block_fit
                        .as_ref()
                        .ok_or_else(|| format!("Touchstone block '{}' has no fit", element.name))?;
                    Kind::Block(Box::new(BlockSheet {
                        conductance: fit.conductance,
                        capacitance: fit.capacitance,
                        poles: fit
                            .poles
                            .iter()
                            .map(|pole| {
                                let pair = pole.pole.im != 0.0;
                                let residue = if pair {
                                    pole.residue
                                } else {
                                    Complex::new(pole.residue.re, 0.0)
                                };
                                (pole.pole, residue, if pair { 2.0 } else { 1.0 })
                            })
                            .collect(),
                    }))
                }
                _ => {
                    return Err(format!(
                        "element '{}' changed its kind since the model was built",
                        element.name
                    ));
                }
            };
            let z = element
                .position
                .z
                .as_ref()
                .and_then(ExpressionValue::constant)
                .ok_or_else(|| format!("element '{}' has no constant z", element.name))?;
            list.push(Lumped {
                owner: Owner::Element(element.id),
                name: element.name.clone(),
                z,
                node: 0,
                kind,
            });
        }
        for excitation in &model.excitations {
            let Some(position) = excitation.kind.position() else {
                continue;
            };
            let constant = |value: &ExpressionValue, what: &str| {
                value.constant().ok_or_else(|| {
                    format!("excitation '{}' has no constant {what}", excitation.name)
                })
            };
            let z = constant(position.z.as_ref().ok_or("a position needs z")?, "z")?;
            let source = |voltage: bool, angle: &ExpressionValue, pitch, amplitude| {
                Ok::<_, String>(Kind::Source(SourceSheet {
                    voltage,
                    angle: constant(angle, "polarization")?,
                    pitch: constant(pitch, "pitch")?,
                    amplitude: constant(amplitude, if voltage { "voltage" } else { "current" })?,
                }))
            };
            let (owner, kind) = match &excitation.kind {
                ExcitationKind::DiscretePort { impedance, .. } => {
                    let resistance = match impedance {
                        Some(value) => constant(value, "impedance")?,
                        None => DEFAULT_IMPEDANCE,
                    };
                    (
                        Owner::Port(excitation.id),
                        Kind::Rlc {
                            topology: Topology::Parallel,
                            resistance: Some(Property::Constant(resistance)),
                            inductance: None,
                            capacitance: None,
                        },
                    )
                }
                ExcitationKind::VoltageSource {
                    polarization,
                    pitch,
                    voltage,
                    ..
                } => (
                    Owner::Source(excitation.id),
                    source(true, &polarization.angle, pitch, voltage)?,
                ),
                ExcitationKind::CurrentSource {
                    polarization,
                    pitch,
                    current,
                    ..
                } => (
                    Owner::Source(excitation.id),
                    source(false, &polarization.angle, pitch, current)?,
                ),
                ExcitationKind::PlaneWave { .. }
                | ExcitationKind::WaveguidePort { .. }
                | ExcitationKind::CurrentDensity { .. }
                | ExcitationKind::FieldSource { .. } => continue,
            };
            list.push(Lumped {
                owner,
                name: excitation.name.clone(),
                z,
                node: 0,
                kind,
            });
        }
        Ok(Self {
            list,
            expressions,
            time_scale: 1.0 / units.si_factor(Quantity::Time),
        })
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The sheet of the discrete port `id`, and its resistance, Ω.
    pub fn port(&self, id: ExcitationId) -> Option<(usize, f64)> {
        self.list
            .iter()
            .enumerate()
            .find_map(|(index, sheet)| match (sheet.owner, &sheet.kind) {
                (
                    Owner::Port(owner),
                    Kind::Rlc {
                        resistance: Some(Property::Constant(r)),
                        ..
                    },
                ) if owner == id => Some((index, *r)),
                _ => None,
            })
    }

    /// The sheet of the voltage or current source `id`, and its direction,
    /// radians from +x towards +y.
    pub fn source(&self, id: ExcitationId) -> Option<(usize, f64)> {
        self.list
            .iter()
            .enumerate()
            .find_map(|(index, sheet)| match (sheet.owner, &sheet.kind) {
                (Owner::Source(owner), Kind::Source(source)) if owner == id => {
                    Some((index, source.angle))
                }
                _ => None,
            })
    }

    /// Where the elements are, m, for the mesh.
    pub fn positions(&self) -> Vec<f64> {
        self.list.iter().map(|element| element.z).collect()
    }

    /// Adds a surface sheet on every node where a lossy metal meets
    /// another material, fitted up to `max_frequency` (Hz). `metal` gives a
    /// material index's id, name, σ (S/m) and μ_r when it is a lossy metal.
    /// Call before [`Elements::attach`], which checks their nodes with the
    /// rest.
    pub fn add_surfaces(
        &mut self,
        grid: &Grid,
        metal: impl Fn(usize) -> Option<(MaterialId, String, f64, f64)>,
        max_frequency: f64,
    ) {
        for i in grid.first..=grid.last {
            if grid.node_pec[i] {
                continue;
            }
            let sides = [i.checked_sub(1), (i < grid.h.len()).then_some(i)];
            let Some((id, name, sigma, mu_r)) = sides
                .into_iter()
                .flatten()
                .find_map(|j| metal(grid.cells[j].material))
            else {
                continue;
            };
            self.list.push(Lumped {
                owner: Owner::Surface(id),
                name,
                z: grid.x[i],
                node: i,
                kind: Kind::Surface(lossy_metal::fit(
                    sigma,
                    mu_r,
                    max_frequency * SURFACE_BAND,
                    max_frequency,
                )),
            });
        }
    }

    /// Puts each element on the node nearest its position, which the mesh
    /// made a breakpoint, and checks the node can take it: not a perfect
    /// conductor, and of a constant, non-dispersive material.
    pub fn attach(&mut self, grid: &Grid, general: impl Fn(usize) -> bool) -> Result<(), String> {
        let mut used: Vec<usize> = Vec::new();
        for element in &mut self.list {
            if let Owner::Surface(_) = element.owner {
                if general(element.node) {
                    return Err(format!(
                        "{} meets a time-varying, space-varying or dispersive material, \
                         which its 1D FDTD surface cannot share a node with; put a constant \
                         material between them",
                        element.what()
                    ));
                }
                if used.contains(&element.node) {
                    return Err(format!(
                        "{} has an element or port on its face; move it off the metal",
                        element.what()
                    ));
                }
                used.push(element.node);
                continue;
            }
            let node = (grid.first..=grid.last)
                .min_by(|&a, &b| {
                    (grid.x[a] - element.z)
                        .abs()
                        .total_cmp(&(grid.x[b] - element.z).abs())
                })
                .ok_or("the grid has no nodes")?;
            if node == grid.first || node == grid.last {
                return Err(format!(
                    "{} lands on the domain's face; move it inside",
                    element.what()
                ));
            }
            if grid.node_pec[node] {
                return Err(format!("{} sits on a perfect conductor", element.what()));
            }
            if general(node) {
                return Err(format!(
                    "{} sits on a node of a time-varying, space-varying or dispersive \
                     material, which 1D FDTD sheets cannot share; move it to a constant \
                     material",
                    element.what()
                ));
            }
            if used.contains(&node) {
                return Err(format!(
                    "{} lands on the same node as another element or port; move them apart",
                    element.what()
                ));
            }
            used.push(node);
            element.node = node;
        }
        Ok(())
    }

    /// The state of every element for one run, its values at time 0. A
    /// run's E points along `polarization`, (cos α, sin α); a diode or a
    /// source must lie along it or across it.
    pub fn run(&self, input: &SolverInput, polarization: (f64, f64)) -> Result<Run<'_>, String> {
        let runtime = if self.expressions.is_empty() {
            None
        } else {
            Some(
                input
                    .runtime(
                        self.expressions.iter().copied(),
                        [Coordinate::new(0.0, 0.0, 0.0)],
                    )
                    .map_err(|error| format!("element expressions: {error}"))?,
            )
        };
        let signs = self
            .list
            .iter()
            .map(|element| {
                let (angle, noun) = match &element.kind {
                    Kind::Rlc { .. } | Kind::Surface(_) | Kind::Block(_) => return Ok(1.0),
                    Kind::Diode(sheet) => (sheet.angle, "diode"),
                    Kind::Source(sheet) => (sheet.angle, "source"),
                    Kind::Circuit(netlist) => (netlist.angle, "circuit"),
                };
                let (sin, cos) = angle.sin_cos();
                let along = cos * polarization.0 + sin * polarization.1;
                if (along.abs() - 1.0).abs() < 1e-9 {
                    Ok(along.signum())
                } else if along.abs() < 1e-9 {
                    Ok(0.0)
                } else {
                    Err(format!(
                        "{} is at {:.1}° to the run's polarization; in 1D a {noun} must lie \
                         along E or across it",
                        element.what(),
                        along.clamp(-1.0, 1.0).acos().to_degrees()
                    ))
                }
            })
            .collect::<Result<_, String>>()?;
        let mut run = Run {
            elements: self,
            runtime,
            branches: self
                .list
                .iter()
                .map(|element| match &element.kind {
                    Kind::Surface(branches) => vec![0.0; branches.len()],
                    _ => Vec::new(),
                })
                .collect(),
            poles: self
                .list
                .iter()
                .map(|element| match &element.kind {
                    Kind::Block(sheet) => vec![Complex::default(); sheet.poles.len()],
                    _ => Vec::new(),
                })
                .collect(),
            circuits: self.list.iter().map(|_| None).collect(),
            signs,
            operating: vec![0.0; self.list.len()],
            values: Vec::new(),
            states: vec![State::default(); self.list.len()],
        };
        run.values = run.evaluate(0.0)?;
        for (index, element) in self.list.iter().enumerate() {
            let Kind::Circuit(netlist) = &element.kind else {
                continue;
            };
            let values = circuit_values(run.runtime.as_ref(), netlist, &element.what(), 0.0)?;
            let state = netlist
                .rest(&values)
                .map_err(|error| format!("{} at rest: {error}", element.what()))?;
            run.circuits[index] = Some(CircuitRun { state, values });
        }
        for (index, element) in self.list.iter().enumerate() {
            let (Kind::Diode(sheet), Values::Diode(diode)) = (&element.kind, &run.values[index])
            else {
                continue;
            };
            let Some(bias) = sheet.bias else {
                continue;
            };
            if sheet.parameters.iter().flatten().any(Property::is_varying) {
                return Err(format!(
                    "{} has a bias and parameters that vary in time; a biased diode's \
                     parameters must be constant, so its operating point holds still",
                    element.what()
                ));
            }
            run.operating[index] = diode
                .operating_point(bias)
                .map_err(|error| format!("{}: {error}", element.what()))?;
        }
        Ok(run)
    }
}

/// An element's state: the flux of a parallel inductance, the current
/// and charge of a series branch, or a diode's junction voltage, and its
/// books.
#[derive(Debug, Clone, Copy, Default)]
struct State {
    /// Parallel: ∫E dt, V·s/m.
    flux: f64,
    /// Series: the branch current, A/m.
    current: f64,
    /// Series: the charge on its capacitance, C/m.
    charge: f64,
    /// Diode: the junction voltage, V.
    junction: f64,
    /// The current over the last step, A/m.
    last: f64,
    /// E and the current one step back, both at a whole step: the current
    /// the mean of the two steps around it. The energy balance takes them
    /// together, so the delay cancels in their power.
    lagged: (f64, f64),
    /// Energy the field gave the element, J/m².
    delivered: f64,
    /// Energy its resistance turned to heat, J/m².
    dissipated: f64,
}

/// A circuit during one run: its state and its values at the last whole
/// step.
struct CircuitRun {
    state: circuit::State,
    values: circuit::Values,
}

/// The elements during one run.
pub(super) struct Run<'a> {
    elements: &'a Elements,
    runtime: Option<ExpressionRuntime>,
    /// Per sheet: a surface's branch currents, A/m.
    branches: Vec<Vec<f64>>,
    /// Per sheet: a block's pole currents, A/m.
    poles: Vec<Vec<Complex>>,
    /// Per sheet: a circuit's state and values.
    circuits: Vec<Option<CircuitRun>>,
    /// Per sheet: a diode's V over E·p, ±1 along the run's polarization, 0
    /// across it; 1 for the rest.
    signs: Vec<f64>,
    /// Per sheet: a diode's junction voltage at its bias, which the run's
    /// junction voltages count from; 0 for the rest.
    operating: Vec<f64>,
    /// At the last whole step.
    values: Vec<Values>,
    states: Vec<State>,
}

impl Run<'_> {
    fn evaluate(&mut self, time: f64) -> Result<Vec<Values>, String> {
        if let Some(runtime) = &mut self.runtime {
            runtime
                .evaluate_all(time * self.elements.time_scale)
                .map_err(|error| format!("evaluating an element failed: {error}"))?;
        }
        let runtime = self.runtime.as_ref();
        self.elements
            .list
            .iter()
            .map(|element| {
                let checked = |property: &Option<Property>,
                               what: &str,
                               allowed: fn(f64) -> bool,
                               requirement: &str| {
                    let Some(property) = property else {
                        return Ok(None);
                    };
                    let value = property.value(runtime, 0);
                    if allowed(value) {
                        Ok(Some(value))
                    } else {
                        Err(format!(
                            "{} has {what} {value} at t = {time} s; it must {requirement}",
                            element.what()
                        ))
                    }
                };
                let positive = |value: f64| value > 0.0;
                match &element.kind {
                    Kind::Source(_) | Kind::Surface(_) | Kind::Block(_) | Kind::Circuit(_) => {
                        Ok(Values::Rlc(RlcValues::default()))
                    }
                    Kind::Rlc {
                        resistance,
                        inductance,
                        capacitance,
                        ..
                    } => Ok(Values::Rlc(RlcValues {
                        resistance: checked(resistance, "resistance", positive, "stay positive")?,
                        inductance: checked(inductance, "inductance", positive, "stay positive")?,
                        capacitance: checked(
                            capacitance,
                            "capacitance",
                            positive,
                            "stay positive",
                        )?,
                    })),
                    Kind::Diode(sheet) => Ok(Values::Diode(diode_at(
                        &sheet.parameters,
                        runtime,
                        &element.what(),
                        time,
                    )?)),
                }
            })
            .collect()
    }

    /// The nodes' E before the E update, to step from.
    pub fn before(&self, e: &[f64]) -> Vec<f64> {
        self.elements.list.iter().map(|el| e[el.node]).collect()
    }

    /// Advances every element to `time` with E: `before` the update, and
    /// in `e` as the update left it without the elements. `drive` lists
    /// the driven sheets, discrete ports or sources, and their source before
    /// and after the step: V/m, or A/m for a current source.
    pub fn step(
        &mut self,
        grid: &Grid,
        e: &mut [f64],
        before: &[f64],
        time: f64,
        drive: &[(usize, f64, f64)],
    ) -> Result<(), String> {
        let next = self.evaluate(time)?;
        let dt = grid.dt;
        for (index, (((element, state), (old, new)), &e0)) in self
            .elements
            .list
            .iter()
            .zip(&mut self.states)
            .zip(self.values.iter().zip(&next))
            .zip(before)
            .enumerate()
        {
            let i = element.node;
            let cb = grid.cb[i];
            let free = e[i];
            let (e1, current) = match (&element.kind, old, new) {
                (
                    Kind::Rlc {
                        topology: Topology::Parallel,
                        ..
                    },
                    old,
                    new,
                ) => {
                    let (old, new) = (old.rlc(), new.rlc());
                    // A driven port's source, as the current −V̄_s/R.
                    let source = match drive.iter().find(|(sheet, ..)| *sheet == index) {
                        Some((_, v0, v1)) => -(v0 + v1) / 2.0 * new.parallel().0,
                        None => 0.0,
                    };
                    let (g0, gamma0, c0) = old.parallel();
                    let (g1, gamma1, c1) = new.parallel();
                    // J̄ = (G₁E⁺ + G₀E)/2 + (C₁E⁺ − C₀E)/Δt + (Φ⁺/L₁ + Φ/L₀)/2,
                    // Φ⁺ = Φ + Δt (E⁺ + E)/2.
                    let alpha = g1 / 2.0 + c1 / dt + gamma1 * dt / 4.0;
                    let beta = g0 * e0 / 2.0 - c0 * e0 / dt
                        + gamma1 * (state.flux + dt * e0 / 2.0) / 2.0
                        + gamma0 * state.flux / 2.0
                        + source;
                    let e1 = (free - cb * beta) / (1.0 + cb * alpha);
                    let current = alpha * e1 + beta;
                    let mean = (e1 + e0) / 2.0;
                    state.dissipated += dt * mean * (g1 * e1 + g0 * e0) / 2.0;
                    state.flux += dt * mean;
                    (e1, current)
                }
                (
                    Kind::Rlc {
                        topology: Topology::Series,
                        ..
                    },
                    old,
                    new,
                ) => {
                    let (old, new) = (old.rlc(), new.rlc());
                    let (r0, _, s0) = old.series();
                    let (r1, l1, s1) = new.series();
                    // L₁I⁺ − LI = Δt [Ē − (R₁I⁺ + R₀I)/2 − (S₁q⁺ + S₀q)/2],
                    // q⁺ = q + Δt (I⁺ + I)/2, with S = 1/C.
                    let (i0, q0) = (state.current, state.charge);
                    let k = l1 + dt * r1 / 2.0 + dt * dt * s1 / 4.0;
                    let a = old.inductance.unwrap_or(0.0) * i0 + dt * e0 / 2.0
                        - dt * r0 * i0 / 2.0
                        - dt * s1 * (q0 + dt * i0 / 2.0) / 2.0
                        - dt * s0 * q0 / 2.0;
                    let alpha = dt / (4.0 * k);
                    let beta = (a / k + i0) / 2.0;
                    let e1 = (free - cb * beta) / (1.0 + cb * alpha);
                    let i1 = (a + dt * e1 / 2.0) / k;
                    let current = (i1 + i0) / 2.0;
                    state.dissipated += dt * (r1 * i1 + r0 * i0) / 2.0 * current;
                    state.charge = q0 + dt * current;
                    state.current = i1;
                    (e1, current)
                }
                (Kind::Diode(sheet), Values::Diode(old), Values::Diode(new)) => {
                    let sign = self.signs[index];
                    if sign == 0.0 {
                        (free, 0.0)
                    } else {
                        let p = sheet.pitch;
                        let at = self.operating[index];
                        // CP sees the sheet's E·p and carries its J·p, so per
                        // square it is a capacitance CP across the node, in
                        // charge: J̄_P = (C₁E⁺ − C₀E)/Δt. Folded into the node,
                        // E⁺ = free′ − cb′ J̄_d.
                        let (c0, c1) = (old.parallel_capacitance, new.parallel_capacitance);
                        let fold = 1.0 + cb * c1 / dt;
                        let free_folded = (free + cb * c0 * e0 / dt) / fold;
                        let cb_folded = cb / fold;
                        let step = diode_step(
                            Biased { diode: old, at },
                            Biased { diode: new, at },
                            state.junction,
                            sign * p * (e0 + free_folded) / 2.0,
                            cb_folded,
                            dt,
                        )
                        .map_err(|error| format!("{} at t = {time} s: {error}", element.what()))?;
                        let area = p * p;
                        state.dissipated += dt * step.dissipated / area;
                        state.junction = step.junction;
                        let diode = sign * step.current / p;
                        let e1 = free_folded - cb_folded * diode;
                        (e1, diode + (c1 * e1 - c0 * e0) / dt)
                    }
                }
                (Kind::Surface(branches), _, _) => {
                    // Each branch as a series R–L: L I⁺ − L I =
                    // Δt [Ē − R (I⁺ + I)/2], so Ī = α E⁺ + β summed.
                    let currents = &mut self.branches[index];
                    let (mut alpha, mut beta) = (0.0, 0.0);
                    for (branch, &i0) in branches.iter().zip(currents.iter()) {
                        let k = branch.inductance + dt * branch.resistance / 2.0;
                        let a = branch.inductance * i0 + dt * e0 / 2.0
                            - dt * branch.resistance * i0 / 2.0;
                        alpha += dt / (4.0 * k);
                        beta += (a / k + i0) / 2.0;
                    }
                    let e1 = (free - cb * beta) / (1.0 + cb * alpha);
                    let mut current = 0.0;
                    for (branch, i) in branches.iter().zip(currents.iter_mut()) {
                        let k = branch.inductance + dt * branch.resistance / 2.0;
                        let a = branch.inductance * *i + dt * e0 / 2.0
                            - dt * branch.resistance * *i / 2.0;
                        let i1 = (a + dt * e1 / 2.0) / k;
                        let mean = (i1 + *i) / 2.0;
                        state.dissipated += dt * branch.resistance * mean * mean;
                        current += mean;
                        *i = i1;
                    }
                    (e1, current)
                }
                (Kind::Block(sheet), _, _) => {
                    // J̄ = G (E⁺ + E)/2 + C (E⁺ − E)/Δt + Σ w Re (i⁺ + i)/2.
                    let states = &mut self.poles[index];
                    let (g, c) = (sheet.conductance, sheet.capacitance);
                    let one = Complex::new(1.0, 0.0);
                    let mut alpha = g / 2.0 + c / dt;
                    let mut beta = g * e0 / 2.0 - c * e0 / dt;
                    for (&(pole, residue, weight), &i) in sheet.poles.iter().zip(states.iter()) {
                        let (a, b) = BlockSheet::coefficients(pole, residue, dt);
                        alpha += weight * b.re / 2.0;
                        beta += weight * ((a + one) * i + b * e0).re / 2.0;
                    }
                    let e1 = (free - cb * beta) / (1.0 + cb * alpha);
                    for (&(pole, residue, _), i) in sheet.poles.iter().zip(states.iter_mut()) {
                        let (a, b) = BlockSheet::coefficients(pole, residue, dt);
                        *i = a * *i + b * (e1 + e0);
                    }
                    (e1, alpha * e1 + beta)
                }
                (Kind::Circuit(netlist), _, _) => {
                    let sign = self.signs[index];
                    if sign == 0.0 {
                        (free, 0.0)
                    } else {
                        let values =
                            circuit_values(self.runtime.as_ref(), netlist, &element.what(), time)?;
                        let run = self.circuits[index]
                            .as_mut()
                            .expect("a circuit has its state from the start");
                        let mean = netlist
                            .step(&mut run.state, &values, free, cb, sign, dt)
                            .map_err(|error| {
                                format!("{} at t = {time} s: {error}", element.what())
                            })?;
                        run.values = values;
                        let area = netlist.pitch * netlist.pitch;
                        let (dissipated, _) = netlist.books(&run.state, &run.values);
                        state.dissipated = dissipated / area;
                        let current = sign * mean / netlist.pitch;
                        (free - cb * current, current)
                    }
                }
                (Kind::Source(sheet), _, _) => {
                    let sign = self.signs[index];
                    let driven = drive
                        .iter()
                        .find(|(sheet, ..)| *sheet == index)
                        .map(|&(_, v0, v1)| (v0, v1));
                    match (sheet.voltage, driven) {
                        _ if sign == 0.0 => (free, 0.0),
                        // E⁺ = free − cb J̄ holds the source's E, or 0 idle.
                        (true, driven) => {
                            let e1 = sign * driven.map_or(0.0, |(_, v1)| v1);
                            (e1, (free - e1) / cb)
                        }
                        (false, Some((i0, i1))) => {
                            let current = -sign * (i0 + i1) / 2.0;
                            (free - cb * current, current)
                        }
                        (false, None) => (free, 0.0),
                    }
                }
                _ => unreachable!("a sheet's values match its kind"),
            };
            e[i] = e1;
            state.delivered += dt * (e1 + e0) / 2.0 * current;
            state.lagged = (e0, (state.last + current) / 2.0);
            state.last = current;
        }
        self.values = next;
        Ok(())
    }

    /// The energy each element holds now, J/m².
    fn stored(&self, index: usize, e: &[f64]) -> f64 {
        let (element, state, values) = (
            &self.elements.list[index],
            &self.states[index],
            &self.values[index],
        );
        match (&element.kind, values) {
            (
                Kind::Rlc {
                    topology: Topology::Parallel,
                    ..
                },
                values,
            ) => {
                let (_, gamma, c) = values.rlc().parallel();
                let v = e[element.node];
                (c * v * v + gamma * state.flux * state.flux) / 2.0
            }
            (
                Kind::Rlc {
                    topology: Topology::Series,
                    ..
                },
                values,
            ) => {
                let (_, l, s) = values.rlc().series();
                (l * state.current * state.current + s * state.charge * state.charge) / 2.0
            }
            (Kind::Diode(sheet), Values::Diode(diode)) => {
                let biased = Biased {
                    diode,
                    at: self.operating[index],
                };
                let v = e[element.node];
                biased.energy(state.junction) / (sheet.pitch * sheet.pitch)
                    + diode.parallel_capacitance * v * v / 2.0
            }
            (Kind::Source(_), _) => 0.0,
            (Kind::Circuit(netlist), _) => self.circuits[index].as_ref().map_or(0.0, |run| {
                netlist.books(&run.state, &run.values).1 / (netlist.pitch * netlist.pitch)
            }),
            (Kind::Block(sheet), _) => {
                let v = e[element.node];
                sheet.capacitance * v * v / 2.0
            }
            (Kind::Surface(branches), _) => branches
                .iter()
                .zip(&self.branches[index])
                .map(|(branch, i)| branch.inductance * i * i / 2.0)
                .sum(),
            _ => unreachable!("a sheet's values match its kind"),
        }
    }

    /// The energy all elements hold now, J/m².
    pub fn energy(&self, e: &[f64]) -> f64 {
        (0..self.states.len()).map(|k| self.stored(k, e)).sum()
    }

    /// What the discrete port or source with sheet `index` drives for a
    /// signal of `signal`, per square. A port's V_s = 2√R per unit signal,
    /// so that it brings in a = 1 √(W/m²); a source's V/p (V/m) or I/p
    /// (A/m).
    pub fn source(&self, index: usize, signal: f64) -> f64 {
        match &self.elements.list[index].kind {
            Kind::Source(sheet) => sheet.amplitude / sheet.pitch * signal,
            _ => 2.0 * self.values[index].rlc().resistance.unwrap_or(0.0).sqrt() * signal,
        }
    }

    /// A driven source's E now and the current it drove into the
    /// structure over the last step: V/m and A/m.
    pub fn delivered(&self, index: usize, e: &[f64]) -> (f64, f64) {
        (e[self.elements.list[index].node], -self.states[index].last)
    }

    /// Whether the sheet `index` acts on this run's axis: a diode or a
    /// source across it does not.
    pub fn acts(&self, index: usize) -> bool {
        self.signs[index] != 0.0
    }

    /// An element's E and current one step back, for the energy balance.
    pub fn loss(&self, index: usize) -> (f64, f64) {
        self.states[index].lagged
    }

    /// The run's books: what the elements dissipated, hold now, and what
    /// their modulation gave them, J/m².
    pub fn totals(&self, e: &[f64]) -> Totals {
        let mut totals = Totals::default();
        for (k, state) in self.states.iter().enumerate() {
            if self.elements.list[k].is_excitation() {
                continue;
            }
            let stored = self.stored(k, e);
            if matches!(self.elements.list[k].kind, Kind::Block(_)) {
                totals.dissipated += state.delivered - stored;
                totals.stored += stored;
                continue;
            }
            totals.dissipated += state.dissipated;
            totals.stored += stored;
            // A surface's values never change: its books close exactly, up
            // to rounding.
            if !matches!(self.elements.list[k].kind, Kind::Surface(_)) {
                totals.modulation += state.dissipated + stored - state.delivered;
            }
        }
        totals
    }
}

/// A circuit's values at `time`, the runtime already there.
fn circuit_values(
    runtime: Option<&ExpressionRuntime>,
    netlist: &circuit::Netlist,
    what: &str,
    time: f64,
) -> Result<circuit::Values, String> {
    netlist
        .values(runtime, &mut |parameters, name| {
            diode_at(
                parameters,
                runtime,
                &format!("{what}'s diode '{name}'"),
                time,
            )
        })
        .map_err(|error| format!("{what} at t = {time} s: {error}"))
}

/// A diode's model at `time` from its parameters in [`DIODE_PARAMETERS`]'
/// order, absent ones SPICE's defaults; `what` names it in messages.
fn diode_at(
    parameters: &[Option<Property>],
    runtime: Option<&ExpressionRuntime>,
    what: &str,
    time: f64,
) -> Result<Diode, String> {
    let mut values = [None; 13];
    for ((value, property), spec) in values.iter_mut().zip(parameters).zip(DIODE_PARAMETERS) {
        let range = spec.range;
        *value = match property {
            None => None,
            Some(property) => {
                let value = property.value(runtime, 0);
                if !range.contains(value) {
                    return Err(format!(
                        "{what} has {} {value} at t = {time} s; it {}",
                        spec.name,
                        range.requirement()
                    ));
                }
                Some(value)
            }
        };
    }
    let defaults = Diode::default();
    let [is, n, rs, cjo, vj, m, fc, tt, bv, ibv, t, gs, cp] = values;
    Ok(Diode {
        saturation_current: is.unwrap_or(defaults.saturation_current),
        emission_coefficient: n.unwrap_or(defaults.emission_coefficient),
        series_resistance: rs.unwrap_or(defaults.series_resistance),
        junction_capacitance: cjo.unwrap_or(defaults.junction_capacitance),
        junction_potential: vj.unwrap_or(defaults.junction_potential),
        grading_coefficient: m.unwrap_or(defaults.grading_coefficient),
        depletion_coefficient: fc.unwrap_or(defaults.depletion_coefficient),
        transit_time: tt.unwrap_or(defaults.transit_time),
        breakdown_voltage: bv,
        breakdown_current: ibv.unwrap_or(defaults.breakdown_current),
        temperature: t.unwrap_or(defaults.temperature),
        shunt_conductance: gs.unwrap_or(defaults.shunt_conductance),
        parallel_capacitance: cp.unwrap_or(defaults.parallel_capacitance),
    })
}

/// One diode over one step.
struct DiodeStep {
    /// The junction voltage after the step, V.
    junction: f64,
    /// The diode's current averaged over the step, A.
    current: f64,
    /// What its junction and series resistance turned to heat, W averaged
    /// over the step.
    dissipated: f64,
}

/// Solves one diode over a step: `old` and `new` its parameters before and
/// after, `junction` its junction voltage before, `applied` the mean of its
/// voltage before and of the voltage the node would have without it, and
/// `cb` the node's update coefficient, so that its voltage after is
/// `applied`-based less cb·Ī/2 per unit pitch.
///
/// With V̄ = Ē·p, the mean junction voltage V̄j, the mean current
/// Ī = (Id + Id⁺)/2 + (q⁺ − q)/Δt and R̄s the mean series resistance,
/// V̄ = V̄j + R̄s Ī and E⁺ = E_free − cb Ī/p give one equation in the
/// junction voltage after the step, g(V⁺j) = applied − V̄j − (cb/2 + R̄s) Ī = 0,
/// whose g is strictly decreasing: a bracket around its root always exists,
/// and Newton steps that leave it are replaced by bisection.
fn diode_step(
    old: Biased,
    new: Biased,
    junction: f64,
    applied: f64,
    cb: f64,
    dt: f64,
) -> Result<DiodeStep, String> {
    let (id0, _) = old.current(junction);
    let (q0, _) = old.charge(junction);
    let rs = (old.series_resistance() + new.series_resistance()) / 2.0;
    let k = cb / 2.0 + rs;
    let current = |v: f64| {
        let (id, gd) = new.current(v);
        let (q, c) = new.charge(v);
        ((id0 + id) / 2.0 + (q - q0) / dt, gd / 2.0 + c / dt)
    };
    let g = |v: f64| {
        let (i, di) = current(v);
        (applied - (junction + v) / 2.0 - k * i, -0.5 - k * di)
    };
    // A bracket [lo, hi] with g(lo) > 0 > g(hi), widened from the last
    // junction voltage.
    let (value, _) = g(junction);
    let (mut lo, mut hi) = (junction, junction);
    let mut reach = 0.1;
    let mut widened = 0;
    if value > 0.0 {
        loop {
            hi = junction + reach;
            if g(hi).0 <= 0.0 {
                break;
            }
            lo = hi;
            reach *= 2.0;
            widened += 1;
            if widened > 200 {
                return Err("its junction voltage found no bound".into());
            }
        }
    } else {
        loop {
            lo = junction - reach;
            if g(lo).0 >= 0.0 {
                break;
            }
            hi = lo;
            reach *= 2.0;
            widened += 1;
            if widened > 200 {
                return Err("its junction voltage found no bound".into());
            }
        }
    }
    let mut v = junction.clamp(lo, hi);
    for _ in 0..200 {
        let (value, slope) = g(v);
        if value == 0.0 {
            lo = v;
            hi = v;
        } else if value > 0.0 {
            lo = v;
        } else {
            hi = v;
        }
        let newton = v - value / slope;
        let next = if newton > lo && newton < hi {
            newton
        } else {
            (lo + hi) / 2.0
        };
        let tolerance = 1e-13 * (1.0 + next.abs());
        if (next - v).abs() <= tolerance || hi - lo <= tolerance {
            v = next;
            let (mean, _) = current(v);
            let (id1, _) = new.current(v);
            let junction_mean = (junction + v) / 2.0;
            return Ok(DiodeStep {
                junction: v,
                current: mean,
                dissipated: junction_mean * (id0 + id1) / 2.0 + rs * mean * mean,
            });
        }
        v = next;
    }
    Err("its junction voltage did not converge".into())
}

/// What the elements did over a run, J/m².
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Totals {
    pub dissipated: f64,
    pub stored: f64,
    /// What their time-varying values gave the elements, and so the field.
    pub modulation: f64,
}
