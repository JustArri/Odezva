//! Lumped elements: circuits at one place in the domain.
//!
//! An element is a resistor, inductor and capacitor, in series or in
//! parallel. In 1D it is a sheet across the domain at one z, its values per
//! square. Values may vary in time, as switches and varactors do.

use crate::{
    data::{
        collection::{Collection, Entity, entity_id},
        domain::Dimension,
        field::{
            ExprField, ExprInfo, FieldSet, FieldSpec, Quantity, check_fields, create_fields,
            delete_fields, field_ids, field_infos, replace_fields,
        },
        geometry::Point,
        project::ProjectError,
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
.positive();
pub static INDUCTANCE: FieldSpec = FieldSpec::varying(
    "inductance",
    Quantity::Inductance,
    VariableDependencies::TIME,
)
.positive();
pub static CAPACITANCE: FieldSpec = FieldSpec::varying(
    "capacitance",
    Quantity::Capacitance,
    VariableDependencies::TIME,
)
.positive();

impl<F> FieldSet<F> for Circuit<F> {
    type With<G> = Circuit<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        let Circuit::Rlc {
            resistance,
            inductance,
            capacitance,
            ..
        } = self;
        [
            (&RESISTANCE, resistance),
            (&INDUCTANCE, inductance),
            (&CAPACITANCE, capacitance),
        ]
        .into_iter()
        .filter_map(|(spec, value)| Some((spec.name.to_owned(), spec, value.as_ref()?)))
        .collect()
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> Circuit<G> {
        let Circuit::Rlc {
            topology,
            resistance,
            inductance,
            capacitance,
        } = self;
        Circuit::Rlc {
            topology,
            resistance: resistance.map(|value| f(&RESISTANCE, value)),
            inductance: inductance.map(|value| f(&INDUCTANCE, value)),
            capacitance: capacitance.map(|value| f(&CAPACITANCE, value)),
        }
    }
}

impl<F> Circuit<F> {
    /// Checks what fields cannot: an RLC circuit has at least one part.
    pub fn check_shape(&self) -> Result<(), ProjectError> {
        let Circuit::Rlc {
            resistance,
            inductance,
            capacitance,
            ..
        } = self;
        if resistance.is_none() && inductance.is_none() && capacitance.is_none() {
            return Err(ProjectError::InvalidElement(
                "an RLC circuit needs a resistance, an inductance or a capacitance".into(),
            ));
        }
        Ok(())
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

/// The element's fields: its position, prefixed `position.`, and its
/// circuit, prefixed `circuit.`.
struct Parts<F> {
    position: Point<F>,
    circuit: Circuit<F>,
}

impl<F> FieldSet<F> for Parts<F> {
    type With<G> = Parts<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        let mut fields = self.position.prefixed_fields("position.");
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
            circuit: self.circuit.map(f),
        }
    }
}

/// A new element.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ElementInput {
    pub name: String,
    /// `{ z }` in 1D.
    pub position: Point<String>,
    pub circuit: Circuit<String>,
}

/// Changes to an element; absent fields are kept.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ElementPatch {
    pub name: Option<String>,
    pub position: Option<Point<String>>,
    pub circuit: Option<Circuit<String>>,
}

/// An element as clients see it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ElementInfo {
    pub id: ElementId,
    pub name: String,
    pub position: Point<ExprInfo>,
    pub circuit: Circuit<ExprInfo>,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Element {
    name: String,
    position: Point<ExprField>,
    circuit: Circuit<ExprField>,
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

    pub fn circuit(&self) -> &Circuit<ExprField> {
        &self.circuit
    }

    fn parts(&self) -> Parts<ExprField> {
        Parts {
            position: self.position,
            circuit: self.circuit.clone(),
        }
    }

    fn info(&self, id: ElementId, engine: &Engine) -> ElementInfo {
        ElementInfo {
            id,
            name: self.name.clone(),
            position: field_infos(&self.position, engine),
            circuit: field_infos(&self.circuit, engine),
        }
    }
}

/// The project's lumped elements.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Elements {
    items: Collection<ElementId, Element>,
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
        check_parts(&input.position, &input.circuit, dimension)?;
        let (parts, changes) = create_fields(
            Parts {
                position: input.position,
                circuit: input.circuit,
            },
            engine,
        )?;
        let id = self.items.push(Element {
            name,
            position: parts.position,
            circuit: parts.circuit,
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
            check_fields(position)?;
        }
        if let Some(circuit) = &patch.circuit {
            circuit.check_shape()?;
            check_fields(circuit)?;
        }

        let element = self.items.get_mut(id).expect("checked");
        if let Some(name) = name {
            element.name = name;
        }
        let mut changes = ChangeSet::default();
        if let Some(position) = patch.position {
            changes.merge(replace_fields(&mut element.position, position, engine)?);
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

    /// Checks loaded elements: valid unique names, positions in the axes of
    /// `dimension` and circuits with a part.
    pub(crate) fn validate(&self, dimension: Dimension) -> Result<(), String> {
        self.items.validate_names()?;
        for (_, element) in self.iter() {
            check_parts(&element.position, &element.circuit, dimension)
                .map_err(|error| format!("element '{}': {error}", element.name))?;
        }
        Ok(())
    }
}

fn check_parts<F>(
    position: &Point<F>,
    circuit: &Circuit<F>,
    dimension: Dimension,
) -> Result<(), ProjectError> {
    position
        .check_axes(dimension, "position")
        .map_err(ProjectError::DimensionMismatch)?;
    circuit.check_shape()
}
