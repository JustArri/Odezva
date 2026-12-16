//! Circuits: a netlist of our own as a lumped element, as CST's SPICE
//! circuit element is, with two pins: node `1`, and node `0`, the circuit's
//! ground. In 1D the element is a square array of the circuit of period
//! `pitch`: each copy sees V₁ − V₀ = E·pitch along `angle` and carries
//! J·pitch.
//!
//! Components are SPICE's: resistors, inductors, capacitors, couplings
//! between inductors, independent and controlled sources, and diodes by the
//! level-1 model. Values may vary in time.

use crate::{
    data::{
        element::{ANGLE, CAPACITANCE, DIODE_PARAMETERS, INDUCTANCE, PITCH, RESISTANCE},
        field::{FieldSpec, Quantity},
    },
    expressions::engine::VariableDependencies,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

/// The most components a circuit may have.
pub const MAX_COMPONENTS: usize = 500;

/// The node the circuit's first pin is.
pub const PIN: &str = "1";
/// The circuit's ground, its second pin.
pub const GROUND: &str = "0";

/// A circuit: its orientation and period in 1D, and its components.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Netlist<F> {
    /// The direction from pin 1 to pin 0 through the circuit, in degrees
    /// from +x towards +y.
    pub angle: F,
    /// In 1D, the period of the square array of circuits the sheet is.
    pub pitch: F,
    pub components: Vec<Component<F>>,
}

/// One component. Nodes are names; `1` is the element's first pin and `0`
/// its ground. Currents flow from a component's first node through it to
/// its second, as in SPICE.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Component<F> {
    /// `value` in the project's resistance unit.
    Resistor {
        name: String,
        nodes: [String; 2],
        value: F,
    },
    /// `value` in the project's inductance unit.
    Inductor {
        name: String,
        nodes: [String; 2],
        value: F,
    },
    /// `value` in the project's capacitance unit.
    Capacitor {
        name: String,
        nodes: [String; 2],
        value: F,
    },
    /// Two inductors' coupling coefficient k, 0 to below 1: M = k √(L₁L₂).
    Coupling {
        name: String,
        inductors: [String; 2],
        value: F,
    },
    /// V(first) − V(second) = `value`, V.
    VoltageSource {
        name: String,
        nodes: [String; 2],
        value: F,
    },
    /// `value` A through it, from its first node to its second.
    CurrentSource {
        name: String,
        nodes: [String; 2],
        value: F,
    },
    /// Voltage-controlled voltage source: V = gain · V(controls).
    Vcvs {
        name: String,
        nodes: [String; 2],
        controls: [String; 2],
        value: F,
    },
    /// Voltage-controlled current source: I = transconductance (S) ·
    /// V(controls).
    Vccs {
        name: String,
        nodes: [String; 2],
        controls: [String; 2],
        value: F,
    },
    /// Current-controlled current source: I = gain · the current through
    /// the voltage source `control`.
    Cccs {
        name: String,
        nodes: [String; 2],
        control: String,
        value: F,
    },
    /// Current-controlled voltage source: V = transresistance (Ω) · the
    /// current through the voltage source `control`.
    Ccvs {
        name: String,
        nodes: [String; 2],
        control: String,
        value: F,
    },
    /// A junction diode from anode to cathode, its parameters those of a
    /// diode element by name; absent ones take SPICE's defaults.
    Diode {
        name: String,
        nodes: [String; 2],
        #[serde(default = "BTreeMap::new", skip_serializing_if = "BTreeMap::is_empty")]
        parameters: BTreeMap<String, F>,
    },
}

pub static COUPLING: FieldSpec = FieldSpec::varying(
    "coupling",
    Quantity::Dimensionless,
    VariableDependencies::TIME,
)
.fraction();
pub static VOLTAGE: FieldSpec =
    FieldSpec::varying("voltage", Quantity::Voltage, VariableDependencies::TIME);
pub static CURRENT: FieldSpec =
    FieldSpec::varying("current", Quantity::Current, VariableDependencies::TIME);
pub static GAIN: FieldSpec =
    FieldSpec::varying("gain", Quantity::Dimensionless, VariableDependencies::TIME);
pub static TRANSCONDUCTANCE: FieldSpec = FieldSpec::varying(
    "transconductance",
    Quantity::Conductance,
    VariableDependencies::TIME,
);
pub static TRANSRESISTANCE: FieldSpec = FieldSpec::varying(
    "transresistance",
    Quantity::Impedance,
    VariableDependencies::TIME,
);

/// A diode parameter's spec by name.
pub fn diode_parameter(name: &str) -> Option<&'static FieldSpec> {
    DIODE_PARAMETERS
        .iter()
        .copied()
        .find(|spec| spec.name == name)
}

impl<F> Component<F> {
    pub fn name(&self) -> &str {
        match self {
            Component::Resistor { name, .. }
            | Component::Inductor { name, .. }
            | Component::Capacitor { name, .. }
            | Component::Coupling { name, .. }
            | Component::VoltageSource { name, .. }
            | Component::CurrentSource { name, .. }
            | Component::Vcvs { name, .. }
            | Component::Vccs { name, .. }
            | Component::Cccs { name, .. }
            | Component::Ccvs { name, .. }
            | Component::Diode { name, .. } => name,
        }
    }

    /// The nodes it joins; a coupling joins none.
    pub fn nodes(&self) -> Option<&[String; 2]> {
        match self {
            Component::Coupling { .. } => None,
            Component::Resistor { nodes, .. }
            | Component::Inductor { nodes, .. }
            | Component::Capacitor { nodes, .. }
            | Component::VoltageSource { nodes, .. }
            | Component::CurrentSource { nodes, .. }
            | Component::Vcvs { nodes, .. }
            | Component::Vccs { nodes, .. }
            | Component::Cccs { nodes, .. }
            | Component::Ccvs { nodes, .. }
            | Component::Diode { nodes, .. } => Some(nodes),
        }
    }

    /// Its value and the value's spec; a diode has none.
    pub fn value(&self) -> Option<(&'static FieldSpec, &F)> {
        match self {
            Component::Resistor { value, .. } => Some((&RESISTANCE, value)),
            Component::Inductor { value, .. } => Some((&INDUCTANCE, value)),
            Component::Capacitor { value, .. } => Some((&CAPACITANCE, value)),
            Component::Coupling { value, .. } => Some((&COUPLING, value)),
            Component::VoltageSource { value, .. } => Some((&VOLTAGE, value)),
            Component::CurrentSource { value, .. } => Some((&CURRENT, value)),
            Component::Vcvs { value, .. } | Component::Cccs { value, .. } => Some((&GAIN, value)),
            Component::Vccs { value, .. } => Some((&TRANSCONDUCTANCE, value)),
            Component::Ccvs { value, .. } => Some((&TRANSRESISTANCE, value)),
            Component::Diode { .. } => None,
        }
    }

    /// Whether it is an independent source.
    pub fn is_source(&self) -> bool {
        matches!(
            self,
            Component::VoltageSource { .. } | Component::CurrentSource { .. }
        )
    }

    pub fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> Component<G> {
        match self {
            Component::Resistor { name, nodes, value } => Component::Resistor {
                name,
                nodes,
                value: f(&RESISTANCE, value),
            },
            Component::Inductor { name, nodes, value } => Component::Inductor {
                name,
                nodes,
                value: f(&INDUCTANCE, value),
            },
            Component::Capacitor { name, nodes, value } => Component::Capacitor {
                name,
                nodes,
                value: f(&CAPACITANCE, value),
            },
            Component::Coupling {
                name,
                inductors,
                value,
            } => Component::Coupling {
                name,
                inductors,
                value: f(&COUPLING, value),
            },
            Component::VoltageSource { name, nodes, value } => Component::VoltageSource {
                name,
                nodes,
                value: f(&VOLTAGE, value),
            },
            Component::CurrentSource { name, nodes, value } => Component::CurrentSource {
                name,
                nodes,
                value: f(&CURRENT, value),
            },
            Component::Vcvs {
                name,
                nodes,
                controls,
                value,
            } => Component::Vcvs {
                name,
                nodes,
                controls,
                value: f(&GAIN, value),
            },
            Component::Vccs {
                name,
                nodes,
                controls,
                value,
            } => Component::Vccs {
                name,
                nodes,
                controls,
                value: f(&TRANSCONDUCTANCE, value),
            },
            Component::Cccs {
                name,
                nodes,
                control,
                value,
            } => Component::Cccs {
                name,
                nodes,
                control,
                value: f(&GAIN, value),
            },
            Component::Ccvs {
                name,
                nodes,
                control,
                value,
            } => Component::Ccvs {
                name,
                nodes,
                control,
                value: f(&TRANSRESISTANCE, value),
            },
            Component::Diode {
                name,
                nodes,
                parameters,
            } => Component::Diode {
                name,
                nodes,
                parameters: parameters
                    .into_iter()
                    .map(|(key, value)| {
                        // Unknown names are refused by `check` first.
                        let spec = diode_parameter(&key).unwrap_or(DIODE_PARAMETERS[0]);
                        let value = f(spec, value);
                        (key, value)
                    })
                    .collect(),
            },
        }
    }
}

impl<F> Netlist<F> {
    /// Its fields, paths relative to the circuit.
    pub fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        let mut fields = vec![
            (ANGLE.name.to_owned(), &ANGLE, &self.angle),
            (PITCH.name.to_owned(), &PITCH, &self.pitch),
        ];
        for (index, component) in self.components.iter().enumerate() {
            if let Some((spec, value)) = component.value() {
                fields.push((format!("components.{index}.value"), spec, value));
            }
            if let Component::Diode { parameters, .. } = component {
                for (key, value) in parameters {
                    if let Some(spec) = diode_parameter(key) {
                        fields.push((format!("components.{index}.parameters.{key}"), spec, value));
                    }
                }
            }
        }
        fields
    }

    pub fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> Netlist<G> {
        Netlist {
            angle: f(&ANGLE, self.angle),
            pitch: f(&PITCH, self.pitch),
            components: self
                .components
                .into_iter()
                .map(|component| component.map(f))
                .collect(),
        }
    }

    /// Whether it has a diode or a source, so that runs cannot be combined
    /// linearly.
    pub fn is_nonlinear(&self) -> bool {
        self.components
            .iter()
            .any(|component| component.is_source() || matches!(component, Component::Diode { .. }))
    }

    /// Why the circuit cannot be built as it is: what fields cannot say.
    pub fn check(&self) -> Result<(), String> {
        if self.components.is_empty() {
            return Err("a circuit needs a component".into());
        }
        if self.components.len() > MAX_COMPONENTS {
            return Err(format!("a circuit has at most {MAX_COMPONENTS} components"));
        }
        let mut names = HashSet::new();
        for component in &self.components {
            let name = component.name();
            if name.trim().is_empty() {
                return Err("every component needs a name".into());
            }
            if !names.insert(name) {
                return Err(format!("two components are named '{name}'"));
            }
        }
        let kind = |name: &str| {
            self.components
                .iter()
                .find(|component| component.name() == name)
        };
        let mut pinned = false;
        for component in &self.components {
            let name = component.name();
            if let Some(nodes) = component.nodes() {
                if nodes.iter().any(|node| node.trim().is_empty()) {
                    return Err(format!("'{name}' has a node without a name"));
                }
                if nodes[0] == nodes[1] {
                    return Err(format!("'{name}' has both ends on node '{}'", nodes[0]));
                }
                pinned |= nodes.iter().any(|node| node == PIN);
            }
            match component {
                Component::Coupling { inductors, .. } => {
                    for inductor in inductors {
                        if !matches!(kind(inductor), Some(Component::Inductor { .. })) {
                            return Err(format!("'{name}' couples '{inductor}', not an inductor"));
                        }
                    }
                    if inductors[0] == inductors[1] {
                        return Err(format!("'{name}' couples '{}' to itself", inductors[0]));
                    }
                }
                Component::Vcvs { controls, .. } | Component::Vccs { controls, .. } => {
                    for control in controls {
                        let joined = control == GROUND
                            || self
                                .components
                                .iter()
                                .filter_map(Component::nodes)
                                .any(|nodes| nodes.contains(control));
                        if !joined {
                            return Err(format!(
                                "'{name}' is controlled by node '{control}', which joins nothing"
                            ));
                        }
                    }
                }
                Component::Cccs { control, .. } | Component::Ccvs { control, .. } => {
                    if !matches!(kind(control), Some(Component::VoltageSource { .. })) {
                        return Err(format!(
                            "'{name}' is controlled by '{control}', which must be a voltage \
                             source"
                        ));
                    }
                }
                Component::Diode { parameters, .. } => {
                    if let Some(key) = parameters.keys().find(|key| diode_parameter(key).is_none())
                    {
                        return Err(format!("'{name}' has no diode parameter '{key}'"));
                    }
                }
                _ => {}
            }
        }
        if !pinned {
            return Err(format!("no component reaches pin '{PIN}'"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn netlist(components: serde_json::Value) -> Netlist<String> {
        serde_json::from_value(serde_json::json!({
            "angle": "0", "pitch": "1", "components": components
        }))
        .unwrap()
    }

    #[test]
    fn a_netlist_reads_as_spice_does() {
        let circuit = netlist(serde_json::json!([
            { "type": "resistor", "name": "R1", "nodes": ["1", "2"], "value": "50" },
            { "type": "inductor", "name": "L1", "nodes": ["2", "0"], "value": "10" },
            { "type": "inductor", "name": "L2", "nodes": ["3", "0"], "value": "10" },
            { "type": "coupling", "name": "K1", "inductors": ["L1", "L2"], "value": "0.9" },
            { "type": "voltage_source", "name": "V1", "nodes": ["4", "0"], "value": "1" },
            { "type": "ccvs", "name": "H1", "nodes": ["3", "0"], "control": "V1", "value": "5" },
            { "type": "diode", "name": "D1", "nodes": ["4", "1"],
              "parameters": { "saturation_current": "1e-14" } }
        ]));
        circuit.check().unwrap();
        assert!(circuit.is_nonlinear());
        let paths: Vec<String> = circuit
            .fields()
            .into_iter()
            .map(|(path, ..)| path)
            .collect();
        assert!(paths.contains(&"components.3.value".to_owned()));
        assert!(paths.contains(&"components.6.parameters.saturation_current".to_owned()));
    }

    #[test]
    fn bad_netlists_say_why() {
        let refused = |components| netlist(components).check().unwrap_err();
        assert!(refused(serde_json::json!([])).contains("needs a component"));
        assert!(
            refused(serde_json::json!([
                { "type": "resistor", "name": "R", "nodes": ["2", "0"], "value": "1" }
            ]))
            .contains("pin")
        );
        assert!(
            refused(serde_json::json!([
                { "type": "resistor", "name": "R", "nodes": ["1", "0"], "value": "1" },
                { "type": "resistor", "name": "R", "nodes": ["1", "0"], "value": "1" }
            ]))
            .contains("two components")
        );
        assert!(
            refused(serde_json::json!([
                { "type": "resistor", "name": "R", "nodes": ["1", "0"], "value": "1" },
                { "type": "cccs", "name": "F", "nodes": ["1", "0"], "control": "R", "value": "1" }
            ]))
            .contains("voltage source")
        );
        assert!(
            refused(serde_json::json!([
                { "type": "diode", "name": "D", "nodes": ["1", "0"],
                  "parameters": { "color": "1" } }
            ]))
            .contains("color")
        );
        assert!(
            refused(serde_json::json!([
                { "type": "resistor", "name": "R", "nodes": ["1", "1"], "value": "1" }
            ]))
            .contains("both ends")
        );
        assert!(
            refused(serde_json::json!([
                { "type": "vccs", "name": "G", "nodes": ["1", "0"], "controls": ["7", "0"],
                  "value": "1" }
            ]))
            .contains("joins nothing")
        );
    }
}
