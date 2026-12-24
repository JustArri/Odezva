//! Lumped elements: circuits at one place in the domain.
//!
//! An element is a resistor, inductor and capacitor, in series or in
//! parallel, a diode, a one-port from a Touchstone file, or a circuit of
//! many components. In 1D it is a sheet across the domain at one z: RLC
//! values or the one-port's admittance per square, or an array of diodes
//! or circuits. RLC, diode and circuit values may vary in time, as switches
//! and varactors do.

use crate::{
    data::{
        anchors::{Placing, PlacingPatch},
        collection::{Collection, Entity, entity_id},
        domain::Dimension,
        field::{
            ExprField, ExprInfo, FieldSet, FieldSpec, Quantity, check_fields, create_fields,
            delete_fields, field_ids, field_infos, field_specs, replace_fields,
        },
        geometry::Point,
        netlist::Netlist,
        node::some_or_null,
        project::ProjectError,
        touchstone_block::TouchstoneBlock,
    },
    expressions::{
        ExpressionId,
        engine::{ChangeSet, Engine, VariableDependencies},
    },
};
use serde::{Deserialize, Serialize};

entity_id!(ElementId);

/// How the parts of an RLC circuit are joined.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Topology {
    /// Z = R + jωL + 1/(jωC); an absent part is a short.
    Series,
    /// Y = 1/R + 1/(jωL) + jωC; an absent part is open.
    Parallel,
}

/// The circuit of an element. `F` is the field type: sources in requests,
/// fields in saved projects, values in the model.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Circuit<F> {
    /// A resistance (Ω), inductance and capacitance (project units), at
    /// least one of them.
    Rlc {
        topology: Topology,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        resistance: Option<F>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        inductance: Option<F>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        capacitance: Option<F>,
    },
    /// A junction diode by the SPICE level-1 model, with a temperature, a
    /// shunt conductance and a parallel capacitance. Absent parameters take
    /// SPICE's defaults.
    Diode(Box<Diode<F>>),
    /// A one-port given by its S, Y or Z at frequencies, as a Touchstone
    /// file holds them: data in SI, not expressions.
    Touchstone(Box<TouchstoneBlock>),
    /// A netlist between pin `1` and ground `0`.
    Netlist(Box<Netlist<F>>),
}

/// A diode's orientation, its SPICE level-1 parameters, and what CST's
/// diode adds: a temperature, a shunt conductance and a capacitance across
/// the whole diode.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Diode<F> {
    /// The direction of forward current, from anode to cathode, in degrees
    /// from +x towards +y.
    pub angle: F,
    /// In 1D, the period of the square array of diodes the sheet is: each
    /// sees V = E·pitch and carries J·pitch.
    pub pitch: F,
    /// IS, A; 10⁻¹⁴ by default.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub saturation_current: Option<F>,
    /// N; 1 by default.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub emission_coefficient: Option<F>,
    /// RS, Ω; 0 by default.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub series_resistance: Option<F>,
    /// CJO, the zero-bias junction capacitance; 0 by default.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub junction_capacitance: Option<F>,
    /// VJ, V; 1 by default.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub junction_potential: Option<F>,
    /// M; 0.5 by default.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub grading_coefficient: Option<F>,
    /// FC, where the depletion capacitance turns linear, as a fraction of
    /// VJ; 0.5 by default.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub depletion_coefficient: Option<F>,
    /// TT; 0 by default.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub transit_time: Option<F>,
    /// BV, V; no breakdown by default.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub breakdown_voltage: Option<F>,
    /// IBV, A, the current at −BV; 10⁻³ by default.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub breakdown_current: Option<F>,
    /// T, K, which sets the thermal voltage kT/q; 300.15 K (27 °C) by
    /// default. IS and the rest are taken as given at T.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub temperature: Option<F>,
    /// GS, a conductance across the junction, inside RS; 0 by default.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub shunt_conductance: Option<F>,
    /// CP, a capacitance across the whole diode, RS included; 0 by default.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub parallel_capacitance: Option<F>,
    /// The operating point, as an ideal bias tee holds it; at rest when
    /// absent.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub bias: Option<DiodeBias<F>>,
}

/// A diode's operating point: the DC current through it, or the DC voltage
/// across it, series resistance included. Constant.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum DiodeBias<F> {
    /// A, forward positive.
    Current(F),
    /// V, forward positive.
    Voltage(F),
}

/// `None`, without the `Default` bound `#[serde(default)]` puts on `F`.
fn none<T>() -> Option<T> {
    None
}

pub static RESISTANCE: FieldSpec = FieldSpec::varying(
    "resistance",
    Quantity::Impedance,
    VariableDependencies::TIME,
)
.positive()
.per_copy();
pub static INDUCTANCE: FieldSpec = FieldSpec::varying(
    "inductance",
    Quantity::Inductance,
    VariableDependencies::TIME,
)
.positive()
.per_copy();
pub static CAPACITANCE: FieldSpec = FieldSpec::varying(
    "capacitance",
    Quantity::Capacitance,
    VariableDependencies::TIME,
)
.positive()
.per_copy();

pub static ANGLE: FieldSpec = FieldSpec::constant("angle", Quantity::Angle).per_copy();
pub static PITCH: FieldSpec = FieldSpec::constant("pitch", Quantity::Length)
    .positive()
    .per_copy();
pub static SATURATION_CURRENT: FieldSpec = FieldSpec::varying(
    "saturation_current",
    Quantity::Current,
    VariableDependencies::TIME,
)
.positive()
.per_copy();
pub static EMISSION_COEFFICIENT: FieldSpec = FieldSpec::varying(
    "emission_coefficient",
    Quantity::Dimensionless,
    VariableDependencies::TIME,
)
.positive()
.per_copy();
pub static SERIES_RESISTANCE: FieldSpec = FieldSpec::varying(
    "series_resistance",
    Quantity::Impedance,
    VariableDependencies::TIME,
)
.non_negative()
.per_copy();
pub static JUNCTION_CAPACITANCE: FieldSpec = FieldSpec::varying(
    "junction_capacitance",
    Quantity::Capacitance,
    VariableDependencies::TIME,
)
.non_negative()
.per_copy();
pub static JUNCTION_POTENTIAL: FieldSpec = FieldSpec::varying(
    "junction_potential",
    Quantity::Voltage,
    VariableDependencies::TIME,
)
.positive()
.per_copy();
pub static GRADING_COEFFICIENT: FieldSpec = FieldSpec::varying(
    "grading_coefficient",
    Quantity::Dimensionless,
    VariableDependencies::TIME,
)
.fraction()
.per_copy();
pub static DEPLETION_COEFFICIENT: FieldSpec = FieldSpec::varying(
    "depletion_coefficient",
    Quantity::Dimensionless,
    VariableDependencies::TIME,
)
.fraction()
.per_copy();
pub static TRANSIT_TIME: FieldSpec =
    FieldSpec::varying("transit_time", Quantity::Time, VariableDependencies::TIME)
        .non_negative()
        .per_copy();
pub static BREAKDOWN_VOLTAGE: FieldSpec = FieldSpec::varying(
    "breakdown_voltage",
    Quantity::Voltage,
    VariableDependencies::TIME,
)
.positive()
.per_copy();
pub static BREAKDOWN_CURRENT: FieldSpec = FieldSpec::varying(
    "breakdown_current",
    Quantity::Current,
    VariableDependencies::TIME,
)
.positive()
.per_copy();

pub static TEMPERATURE: FieldSpec = FieldSpec::varying(
    "temperature",
    Quantity::Temperature,
    VariableDependencies::TIME,
)
.positive()
.per_copy();
pub static SHUNT_CONDUCTANCE: FieldSpec = FieldSpec::varying(
    "shunt_conductance",
    Quantity::Conductance,
    VariableDependencies::TIME,
)
.non_negative()
.per_copy();
pub static PARALLEL_CAPACITANCE: FieldSpec = FieldSpec::varying(
    "parallel_capacitance",
    Quantity::Capacitance,
    VariableDependencies::TIME,
)
.non_negative()
.per_copy();

pub static BIAS_CURRENT: FieldSpec = FieldSpec::constant("current", Quantity::Current).per_copy();
pub static BIAS_VOLTAGE: FieldSpec = FieldSpec::constant("voltage", Quantity::Voltage).per_copy();

/// A diode's optional parameters: SPICE's in its order (IS, N, RS, CJO, VJ,
/// M, FC, TT, BV, IBV), then T, GS and CP.
pub static DIODE_PARAMETERS: [&FieldSpec; 13] = [
    &SATURATION_CURRENT,
    &EMISSION_COEFFICIENT,
    &SERIES_RESISTANCE,
    &JUNCTION_CAPACITANCE,
    &JUNCTION_POTENTIAL,
    &GRADING_COEFFICIENT,
    &DEPLETION_COEFFICIENT,
    &TRANSIT_TIME,
    &BREAKDOWN_VOLTAGE,
    &BREAKDOWN_CURRENT,
    &TEMPERATURE,
    &SHUNT_CONDUCTANCE,
    &PARALLEL_CAPACITANCE,
];

impl Diode<crate::expressions::engine::ExpressionValue> {
    /// Sets the parameters a SPICE model gives, by their field names, in
    /// SI; the others stay.
    pub fn set_parameters(&mut self, parameters: &std::collections::BTreeMap<String, f64>) {
        let fields = [
            ("saturation_current", &mut self.saturation_current),
            ("emission_coefficient", &mut self.emission_coefficient),
            ("series_resistance", &mut self.series_resistance),
            ("junction_capacitance", &mut self.junction_capacitance),
            ("junction_potential", &mut self.junction_potential),
            ("grading_coefficient", &mut self.grading_coefficient),
            ("depletion_coefficient", &mut self.depletion_coefficient),
            ("transit_time", &mut self.transit_time),
            ("breakdown_voltage", &mut self.breakdown_voltage),
            ("breakdown_current", &mut self.breakdown_current),
        ];
        for (name, field) in fields {
            if let Some(&value) = parameters.get(name) {
                *field = Some(crate::expressions::engine::ExpressionValue::Value { value });
            }
        }
    }
}

impl<F> Diode<F> {
    /// A diode along `angle` of SPICE's defaults, at rest.
    pub fn at_rest(angle: F, pitch: F) -> Self {
        Diode {
            angle,
            pitch,
            saturation_current: None,
            emission_coefficient: None,
            series_resistance: None,
            junction_capacitance: None,
            junction_potential: None,
            grading_coefficient: None,
            depletion_coefficient: None,
            transit_time: None,
            breakdown_voltage: None,
            breakdown_current: None,
            temperature: None,
            shunt_conductance: None,
            parallel_capacitance: None,
            bias: None,
        }
    }

    /// Its parameters a SPICE model gives, with their specs, mutable.
    pub fn spice_parameters_mut(&mut self) -> [(&'static FieldSpec, &mut Option<F>); 10] {
        let [a, b, c, d, e, f, g, h, i, j, ..] = DIODE_PARAMETERS;
        [
            (a, &mut self.saturation_current),
            (b, &mut self.emission_coefficient),
            (c, &mut self.series_resistance),
            (d, &mut self.junction_capacitance),
            (e, &mut self.junction_potential),
            (f, &mut self.grading_coefficient),
            (g, &mut self.depletion_coefficient),
            (h, &mut self.transit_time),
            (i, &mut self.breakdown_voltage),
            (j, &mut self.breakdown_current),
        ]
    }

    /// Its optional parameters with their specs, in [`DIODE_PARAMETERS`]'
    /// order.
    pub fn parameters(&self) -> [(&'static FieldSpec, &Option<F>); 13] {
        let values = [
            &self.saturation_current,
            &self.emission_coefficient,
            &self.series_resistance,
            &self.junction_capacitance,
            &self.junction_potential,
            &self.grading_coefficient,
            &self.depletion_coefficient,
            &self.transit_time,
            &self.breakdown_voltage,
            &self.breakdown_current,
            &self.temperature,
            &self.shunt_conductance,
            &self.parallel_capacitance,
        ];
        std::array::from_fn(|k| (DIODE_PARAMETERS[k], values[k]))
    }
}

impl<F> FieldSet<F> for Circuit<F> {
    type With<G> = Circuit<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        fn named<'a, F>(
            spec: &'static FieldSpec,
            value: &'a Option<F>,
        ) -> Option<(String, &'static FieldSpec, &'a F)> {
            value
                .as_ref()
                .map(|value| (spec.name.to_owned(), spec, value))
        }
        match self {
            Circuit::Rlc {
                resistance,
                inductance,
                capacitance,
                ..
            } => [
                (&RESISTANCE, resistance),
                (&INDUCTANCE, inductance),
                (&CAPACITANCE, capacitance),
            ]
            .into_iter()
            .filter_map(|(spec, value)| named(spec, value))
            .collect(),
            Circuit::Diode(diode) => {
                let mut fields = vec![
                    (ANGLE.name.to_owned(), &ANGLE, &diode.angle),
                    (PITCH.name.to_owned(), &PITCH, &diode.pitch),
                ];
                fields.extend(
                    diode
                        .parameters()
                        .into_iter()
                        .filter_map(|(spec, value)| named(spec, value)),
                );
                fields.extend(diode.bias.as_ref().map(|bias| match bias {
                    DiodeBias::Current(value) => ("bias.current".to_owned(), &BIAS_CURRENT, value),
                    DiodeBias::Voltage(value) => ("bias.voltage".to_owned(), &BIAS_VOLTAGE, value),
                }));
                fields
            }
            Circuit::Touchstone(_) => Vec::new(),
            Circuit::Netlist(netlist) => netlist.fields(),
        }
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> Circuit<G> {
        match self {
            Circuit::Rlc {
                topology,
                resistance,
                inductance,
                capacitance,
            } => Circuit::Rlc {
                topology,
                resistance: resistance.map(|value| f(&RESISTANCE, value)),
                inductance: inductance.map(|value| f(&INDUCTANCE, value)),
                capacitance: capacitance.map(|value| f(&CAPACITANCE, value)),
            },
            Circuit::Diode(diode) => {
                let diode = *diode;
                let angle = f(&ANGLE, diode.angle);
                let pitch = f(&PITCH, diode.pitch);
                let mut optional =
                    |spec: &'static FieldSpec, value: Option<F>| value.map(|value| f(spec, value));
                Circuit::Diode(Box::new(Diode {
                    angle,
                    pitch,
                    saturation_current: optional(&SATURATION_CURRENT, diode.saturation_current),
                    emission_coefficient: optional(
                        &EMISSION_COEFFICIENT,
                        diode.emission_coefficient,
                    ),
                    series_resistance: optional(&SERIES_RESISTANCE, diode.series_resistance),
                    junction_capacitance: optional(
                        &JUNCTION_CAPACITANCE,
                        diode.junction_capacitance,
                    ),
                    junction_potential: optional(&JUNCTION_POTENTIAL, diode.junction_potential),
                    grading_coefficient: optional(&GRADING_COEFFICIENT, diode.grading_coefficient),
                    depletion_coefficient: optional(
                        &DEPLETION_COEFFICIENT,
                        diode.depletion_coefficient,
                    ),
                    transit_time: optional(&TRANSIT_TIME, diode.transit_time),
                    breakdown_voltage: optional(&BREAKDOWN_VOLTAGE, diode.breakdown_voltage),
                    breakdown_current: optional(&BREAKDOWN_CURRENT, diode.breakdown_current),
                    temperature: optional(&TEMPERATURE, diode.temperature),
                    shunt_conductance: optional(&SHUNT_CONDUCTANCE, diode.shunt_conductance),
                    parallel_capacitance: optional(
                        &PARALLEL_CAPACITANCE,
                        diode.parallel_capacitance,
                    ),
                    bias: diode.bias.map(|bias| match bias {
                        DiodeBias::Current(value) => DiodeBias::Current(f(&BIAS_CURRENT, value)),
                        DiodeBias::Voltage(value) => DiodeBias::Voltage(f(&BIAS_VOLTAGE, value)),
                    }),
                }))
            }
            Circuit::Touchstone(block) => Circuit::Touchstone(block),
            Circuit::Netlist(netlist) => Circuit::Netlist(Box::new(netlist.map(f))),
        }
    }
}

impl<F> Circuit<F> {
    /// Checks what fields cannot: an RLC circuit has at least one part, and
    /// a block's data are complete.
    pub fn check_shape(&self) -> Result<(), ProjectError> {
        if let Circuit::Touchstone(block) = self {
            block.check().map_err(ProjectError::InvalidElement)?;
        }
        if let Circuit::Netlist(netlist) = self {
            netlist.check().map_err(ProjectError::InvalidElement)?;
        }
        if let Circuit::Rlc {
            resistance: None,
            inductance: None,
            capacitance: None,
            ..
        } = self
        {
            return Err(ProjectError::InvalidElement(
                "an RLC circuit needs a resistance, an inductance or a capacitance".into(),
            ));
        }
        Ok(())
    }

    /// Whether this is a diode, which needs a solver's `diodes` capability.
    pub fn is_diode(&self) -> bool {
        matches!(self, Circuit::Diode(_))
    }

    /// Whether this is a netlist, which needs a solver's `circuits`
    /// capability.
    pub fn is_netlist(&self) -> bool {
        matches!(self, Circuit::Netlist(_))
    }

    /// Whether runs with it cannot be combined linearly: a diode, or a
    /// circuit with a diode or a source.
    pub fn is_nonlinear(&self) -> bool {
        match self {
            Circuit::Diode(_) => true,
            Circuit::Netlist(netlist) => netlist.is_nonlinear(),
            _ => false,
        }
    }

    /// Whether this is a Touchstone block, which needs a solver's
    /// `touchstone_blocks` capability.
    pub fn is_touchstone(&self) -> bool {
        matches!(self, Circuit::Touchstone(_))
    }

    /// Its ports: a Touchstone block's, 1 for the rest.
    pub fn ports(&self) -> usize {
        match self {
            Circuit::Touchstone(block) => block.ports,
            _ => 1,
        }
    }
}

impl Circuit<String> {
    /// A resistor of `ohms`.
    pub fn resistor(ohms: &str) -> Self {
        Circuit::Rlc {
            topology: Topology::Parallel,
            resistance: Some(ohms.to_owned()),
            inductance: None,
            capacitance: None,
        }
    }
}

/// A multiport block's port past the first: the path its device spans, as
/// the element's own `position` and `end` span its first port's.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ElementPort<F> {
    pub position: Point<F>,
    pub end: Point<F>,
}

impl<F> FieldSet<F> for Vec<ElementPort<F>> {
    type With<G> = Vec<ElementPort<G>>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        self.iter()
            .enumerate()
            .flat_map(|(k, port)| {
                let mut fields = port.position.prefixed_fields(&format!("{k}.position."));
                fields.extend(port.end.prefixed_fields(&format!("{k}.end.")));
                fields
            })
            .collect()
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> Vec<ElementPort<G>> {
        self.into_iter()
            .map(|port| ElementPort {
                position: port.position.map(f),
                end: port.end.map(f),
            })
            .collect()
    }
}

/// The element's fields: its position, prefixed `position.`, its further
/// ports, `ports.`, and its circuit, `circuit.`.
struct Parts<F> {
    position: Point<F>,
    end: Option<Point<F>>,
    ports: Vec<ElementPort<F>>,
    circuit: Circuit<F>,
}

impl<F> FieldSet<F> for Parts<F> {
    type With<G> = Parts<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        let mut fields = self.position.prefixed_fields("position.");
        if let Some(end) = &self.end {
            fields.extend(end.prefixed_fields("end."));
        }
        fields.extend(
            self.ports
                .fields()
                .into_iter()
                .map(|(path, spec, value)| (format!("ports.{path}"), spec, value)),
        );
        fields.extend(
            self.circuit
                .fields()
                .into_iter()
                .map(|(path, spec, value)| (format!("circuit.{path}"), spec, value)),
        );
        fields
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> Parts<G> {
        Parts {
            position: self.position.map(f),
            end: self.end.map(|end| end.map(f)),
            ports: self.ports.map(f),
            circuit: self.circuit.map(f),
        }
    }
}

/// A new element.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ElementInput {
    pub name: String,
    /// `{ z }` in 1D, `{ x, z }` in 2D.
    pub position: Point<String>,
    /// In 2D, the other end of the edge it spans in the plane, along x or
    /// z; absent, it spans an edge along y through `position`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<Point<String>>,
    /// A multiport Touchstone block's ports past the first, in its file's
    /// order: 3D only, `position` and `end` being port 1's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<ElementPort<String>>,
    pub circuit: Circuit<String>,
    /// The part number of a [part model](crate::data::part_model) it runs
    /// as, when the project has one; its circuit is the stand-in otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The named state of its part model it runs as; absent, the model's
    /// first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(flatten)]
    pub placing: Placing,
}

/// Changes to an element; absent fields are kept.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ElementPatch {
    pub name: Option<String>,
    pub position: Option<Point<String>>,
    /// A point sets the end, `null` removes it.
    #[serde(default, deserialize_with = "some_or_null")]
    pub end: Option<Option<Point<String>>>,
    /// Replaces the ports past the first.
    pub ports: Option<Vec<ElementPort<String>>>,
    pub circuit: Option<Circuit<String>>,
    /// A part number sets the model, `null` removes it.
    #[serde(default, deserialize_with = "some_or_null")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>))]
    pub model: Option<Option<String>>,
    /// A state's name sets it, `null` removes it.
    #[serde(default, deserialize_with = "some_or_null")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>))]
    pub state: Option<Option<String>>,
    #[serde(flatten)]
    pub placing: PlacingPatch,
}

/// An element as clients see it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ElementInfo {
    pub id: ElementId,
    pub name: String,
    pub position: Point<ExprInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<Point<ExprInfo>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<ElementPort<ExprInfo>>,
    pub circuit: Circuit<ExprInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(flatten)]
    pub placing: Placing,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Element {
    name: String,
    position: Point<ExprField>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    end: Option<Point<ExprField>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ports: Vec<ElementPort<ExprField>>,
    circuit: Circuit<ExprField>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    state: Option<String>,
    #[serde(flatten)]
    placing: Placing,
}

impl Entity for Element {
    const KIND: &'static str = "element";

    fn name(&self) -> &str {
        &self.name
    }
}

impl Element {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn position(&self) -> &Point<ExprField> {
        &self.position
    }

    pub fn end(&self) -> Option<&Point<ExprField>> {
        self.end.as_ref()
    }

    /// A multiport block's ports past the first.
    pub fn ports(&self) -> &[ElementPort<ExprField>] {
        &self.ports
    }

    pub fn circuit(&self) -> &Circuit<ExprField> {
        &self.circuit
    }

    pub fn placing(&self) -> &Placing {
        &self.placing
    }

    /// The part model's part number it runs as, if any.
    pub fn model(&self) -> Option<&str> {
        self.model.as_deref()
    }

    /// The named state of its part model it runs as, if any.
    pub fn state(&self) -> Option<&str> {
        self.state.as_deref()
    }

    pub(crate) fn placing_mut(&mut self) -> &mut Placing {
        &mut self.placing
    }

    fn parts(&self) -> Parts<ExprField> {
        Parts {
            position: self.position.clone(),
            end: self.end.clone(),
            ports: self.ports.clone(),
            circuit: self.circuit.clone(),
        }
    }

    fn info(&self, id: ElementId, engine: &Engine) -> ElementInfo {
        ElementInfo {
            id,
            name: self.name.clone(),
            position: field_infos(&self.position, engine),
            end: self.end.as_ref().map(|end| field_infos(end, engine)),
            ports: field_infos(&self.ports, engine),
            circuit: field_infos(&self.circuit, engine),
            model: self.model.clone(),
            state: self.state.clone(),
            placing: self.placing.clone(),
        }
    }
}

/// A model's part number, trimmed; an empty one is refused.
fn check_model(model: Option<String>) -> Result<Option<String>, ProjectError> {
    match model {
        Some(number) if number.trim().is_empty() => Err(ProjectError::InvalidElement(
            "model: a part number is not empty".into(),
        )),
        Some(number) => Ok(Some(number.trim().to_owned())),
        None => Ok(None),
    }
}

/// A state's name, trimmed; an empty one is refused.
fn check_state(state: Option<String>) -> Result<Option<String>, ProjectError> {
    match state {
        Some(name) if name.trim().is_empty() => Err(ProjectError::InvalidElement(
            "state: a state's name is not empty".into(),
        )),
        Some(name) => Ok(Some(name.trim().to_owned())),
        None => Ok(None),
    }
}

/// The project's lumped elements.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Elements {
    pub(crate) items: Collection<ElementId, Element>,
}

#[cfg(feature = "openapi")]
crate::data::collection::collection_schema!(Elements, Element);

impl Elements {
    pub fn get(&self, id: ElementId) -> Option<&Element> {
        self.items.get(id)
    }

    /// Every element, in id order.
    pub fn iter(&self) -> impl Iterator<Item = (ElementId, &Element)> {
        self.items.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn infos(&self, engine: &Engine) -> Vec<ElementInfo> {
        self.iter()
            .map(|(id, element)| element.info(id, engine))
            .collect()
    }

    pub fn info(&self, id: ElementId, engine: &Engine) -> Option<ElementInfo> {
        Some(self.get(id)?.info(id, engine))
    }

    pub fn create(
        &mut self,
        input: ElementInput,
        dimension: Dimension,
        engine: &mut Engine,
    ) -> Result<(ElementId, ChangeSet), ProjectError> {
        let name = self.items.check_name(&input.name, None)?;
        check_parts(
            &input.position,
            input.end.as_ref(),
            &input.ports,
            &input.circuit,
            dimension,
        )?;
        let (parts, changes) = create_fields(
            Parts {
                position: input.position,
                end: input.end,
                ports: input.ports,
                circuit: input.circuit,
            },
            engine,
        )?;
        let id = self.items.push(Element {
            name,
            position: parts.position,
            end: parts.end,
            ports: parts.ports,
            circuit: parts.circuit,
            model: check_model(input.model)?,
            state: check_state(input.state)?,
            placing: input.placing,
        });
        Ok((id, changes))
    }

    /// Applies a patch, all of it or nothing.
    pub fn update(
        &mut self,
        id: ElementId,
        patch: ElementPatch,
        dimension: Dimension,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        if !self.items.contains(id) {
            return Err(ProjectError::ElementNotFound(id));
        }
        let name = patch
            .name
            .map(|name| self.items.check_name(&name, Some(id)))
            .transpose()?;
        if let Some(position) = &patch.position {
            position
                .check_axes(dimension, "position")
                .map_err(ProjectError::DimensionMismatch)?;
            check_fields(position).map_err(|error| {
                let path = format!("position.{}", error.field);
                error.at(path)
            })?;
        }
        if let Some(Some(end)) = &patch.end {
            check_end(end, dimension)?;
            check_fields(end).map_err(|error| {
                let path = format!("end.{}", error.field);
                error.at(path)
            })?;
        }
        if let Some(circuit) = &patch.circuit {
            circuit.check_shape()?;
            check_fields(circuit).map_err(|error| {
                let path = format!("circuit.{}", error.field);
                error.at(path)
            })?;
        }
        if let Some(ports) = &patch.ports {
            for port in ports {
                check_end(&port.position, dimension)?;
                check_end(&port.end, dimension)?;
            }
            check_fields(ports).map_err(|error| {
                let path = format!("ports.{}", error.field);
                error.at(path)
            })?;
        }
        {
            let stored = self.items.get(id).expect("checked");
            let count = patch.ports.as_ref().map_or(stored.ports.len(), Vec::len);
            let ports = patch
                .circuit
                .as_ref()
                .map_or(stored.circuit.ports(), Circuit::ports);
            let has_end = match &patch.end {
                Some(end) => end.is_some(),
                None => stored.end.is_some(),
            };
            check_port_count(ports, count, has_end)?;
        }

        let model = patch.model.map(check_model).transpose()?;
        let state = patch.state.map(check_state).transpose()?;
        let element = self.items.get_mut(id).expect("checked");
        if let Some(name) = name {
            element.name = name;
        }
        if let Some(model) = model {
            element.model = model;
        }
        if let Some(state) = state {
            element.state = state;
        }
        element.placing = patch.placing.applied(&element.placing);
        let mut changes = ChangeSet::default();
        if let Some(position) = patch.position {
            changes.merge(replace_fields(&mut element.position, position, engine)?);
        }
        match (patch.end, &mut element.end) {
            (Some(Some(end)), Some(current)) => {
                changes.merge(replace_fields(current, end, engine)?);
            }
            (Some(Some(end)), current @ None) => {
                let (end, created) = create_fields(end, engine)?;
                *current = Some(end);
                changes.merge(created);
            }
            (Some(None), current) => {
                if let Some(end) = current.take() {
                    changes.merge(delete_fields(&end, engine));
                }
            }
            (None, _) => {}
        }
        if let Some(ports) = patch.ports {
            changes.merge(replace_fields(&mut element.ports, ports, engine)?);
        }
        if let Some(circuit) = patch.circuit {
            changes.merge(replace_fields(&mut element.circuit, circuit, engine)?);
        }
        Ok(changes)
    }

    pub fn delete(
        &mut self,
        id: ElementId,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        let element = self
            .items
            .remove(id)
            .ok_or(ProjectError::ElementNotFound(id))?;
        Ok(delete_fields(&element.parts(), engine))
    }

    pub(crate) fn expression_ids(&self) -> impl Iterator<Item = ExpressionId> + '_ {
        self.iter()
            .flat_map(|(_, element)| field_ids(&element.parts()))
    }

    /// Each expression with the element that owns it: `element 'name'`.
    pub(crate) fn expression_owners(&self) -> impl Iterator<Item = (ExpressionId, String)> + '_ {
        self.iter().flat_map(|(_, element)| {
            let owner = format!("element '{}'", element.name);
            field_ids(&element.parts())
                .into_iter()
                .map(move |id| (id, owner.clone()))
        })
    }

    /// Every field with its spec.
    pub(crate) fn field_specs(&self) -> impl Iterator<Item = (ExprField, &'static FieldSpec)> + '_ {
        self.iter()
            .flat_map(|(_, element)| field_specs(&element.parts()))
    }

    /// Checks loaded elements: valid unique names, positions in the axes of
    /// `dimension` and circuits with a part.
    pub(crate) fn validate(&self, dimension: Dimension) -> Result<(), String> {
        self.items.validate_names()?;
        for (_, element) in self.iter() {
            check_parts(
                &element.position,
                element.end.as_ref(),
                &element.ports,
                &element.circuit,
                dimension,
            )
            .map_err(|error| format!("element '{}': {error}", element.name))?;
        }
        Ok(())
    }
}

fn check_parts<F>(
    position: &Point<F>,
    end: Option<&Point<F>>,
    ports: &[ElementPort<F>],
    circuit: &Circuit<F>,
    dimension: Dimension,
) -> Result<(), ProjectError> {
    position
        .check_axes(dimension, "position")
        .map_err(ProjectError::DimensionMismatch)?;
    if let Some(end) = end {
        check_end(end, dimension)?;
    }
    for port in ports {
        check_end(&port.position, dimension)?;
        check_end(&port.end, dimension)?;
    }
    circuit.check_shape()?;
    check_port_count(circuit.ports(), ports.len(), end.is_some())
}

/// A block of N ports takes `end` and N − 1 further ports; the rest none.
fn check_port_count(ports: usize, further: usize, has_end: bool) -> Result<(), ProjectError> {
    if ports == 1 && further > 0 {
        return Err(ProjectError::InvalidElement(
            "ports: only a Touchstone block of more than one port takes further ports".into(),
        ));
    }
    if ports > 1 && (further != ports - 1 || !has_end) {
        return Err(ProjectError::InvalidElement(format!(
            "a block of {ports} ports spans a path per port: `position` and `end` for port 1 \
             and {} more in `ports`, not {further}",
            ports - 1
        )));
    }
    Ok(())
}

/// Checks an edge's other end: 2D and 3D only, in its axes.
pub(crate) fn check_end<F>(end: &Point<F>, dimension: Dimension) -> Result<(), ProjectError> {
    if dimension == Dimension::One {
        return Err(ProjectError::DimensionMismatch(format!(
            "{} elements, discrete ports and sources sit at a point: they take no end",
            dimension.label()
        )));
    }
    end.check_axes(dimension, "end")
        .map_err(ProjectError::DimensionMismatch)
}
