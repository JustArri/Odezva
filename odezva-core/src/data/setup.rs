//! Simulation setups: solver settings, kept apart from the project model.
//!
//! A project holds any number of setups, for example a coarse and a fine
//! run of one solver, or two solvers for comparison. A setup names its
//! solver by id and keeps that solver's settings by name. Which settings
//! exist, what they mean and what values they take is the solver's own
//! business ([`SettingSpec`](crate::data::capability::SettingSpec)): the
//! project only keeps them, as constant expressions in project units or as
//! chosen options, and the job service checks them against its solver.
//!
//! A setup solves its excitations one terminal at a time, or together in
//! one run when it has [`Simultaneous`] drives, each scaled and delayed.

use crate::{
    data::{
        collection::{Collection, Entity, entity_id},
        element::ElementId,
        excitation::{ExcitationId, Terminal},
        field::{
            ExprField, ExprInfo, FieldSet, FieldSpec, Quantity, check_fields, create_fields,
            delete_fields, field_ids, field_infos, replace_fields,
        },
        node::NodeId,
        output::OutputId,
        project::ProjectError,
        signal::SignalId,
    },
    expressions::{
        ExpressionId,
        engine::{ChangeSet, Engine},
    },
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

entity_id!(SetupId);

/// One solver's settings. `F` is the field type: sources in requests,
/// fields in saved projects, values in the model.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SolverSetup<F> {
    /// The solver's id, such as `fdtd_1d`.
    pub solver: String,

    /// Settings by key. A setting the solver has but the setup leaves out
    /// takes the solver's default.
    #[serde(default = "BTreeMap::new")]
    pub settings: BTreeMap<String, SettingValue<F>>,

    /// The excitations the run uses, one terminal at a time; absent or
    /// `null` means all of them. Left out when `simultaneous` is given.
    #[serde(default)]
    pub excitations: Option<Vec<ExcitationId>>,

    /// Excitations solved together in one run instead of one terminal at a
    /// time; absent means one at a time.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub simultaneous: Option<Simultaneous<F>>,

    /// The solver's diagnostics to produce, by id; none when absent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<String>,

    /// The project's entities this setup leaves out of its model.
    #[serde(default, skip_serializing_if = "Disabled::is_empty")]
    pub disabled: Disabled,

    /// Local mesh refinement, for solvers whose mesher takes it: each rule
    /// asks for cells over some geometry. Where rules overlap, the finest
    /// wins.
    #[serde(default = "Vec::new", skip_serializing_if = "Vec::is_empty")]
    pub mesh_rules: Vec<MeshRule<F>>,
}

/// Mesh refinement over a selection of geometry: its nodes (with all in
/// them) and the nodes of its tags. In the model, `nodes` lists every
/// selected node and `tags` is empty.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshRule<F> {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<NodeId>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,

    /// The largest cell over the selection's box, a length.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub step: Option<F>,

    /// At least this many cells across the selection's box along each
    /// axis.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub cells_across: Option<F>,

    /// Cells of this length around the selection's faces.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub edge_step: Option<F>,

    /// How many refined cells reach out around the box and the faces; 3
    /// when absent.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub buffer: Option<F>,

    /// The selection places no mesh lines of its own: its faces and its
    /// materials' wavelengths do not shape the mesh, which is left to the
    /// rest of the model and the rule's steps.
    #[serde(default, skip_serializing_if = "is_false")]
    pub ignore: bool,
}

fn is_false(value: &bool) -> bool {
    !value
}

impl<F> MeshRule<F> {
    /// An empty rule over `nodes`.
    pub fn over(nodes: Vec<NodeId>) -> Self {
        Self {
            nodes,
            tags: Vec::new(),
            step: None,
            cells_across: None,
            edge_step: None,
            buffer: None,
            ignore: false,
        }
    }
}

/// Entities a setup leaves out, by kind: its model is built as if they
/// were not in the project. A geometry node takes everything in it along.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Disabled {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub geometry: Vec<NodeId>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<ElementId>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excitations: Vec<ExcitationId>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<OutputId>,

    /// Tags: the nodes of each, and what is in them, a board's layers and
    /// nets among them (`layer:F.Cu`, `net:GND`), and the elements,
    /// excitations and outputs that carry one. A tag that nothing has
    /// leaves nothing out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

/// One entity a setup can leave out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switchable {
    Node(NodeId),
    Element(ElementId),
    Excitation(ExcitationId),
    Output(OutputId),
}

impl Disabled {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn contains(&self, entity: Switchable) -> bool {
        match entity {
            Switchable::Node(id) => self.geometry.contains(&id),
            Switchable::Element(id) => self.elements.contains(&id),
            Switchable::Excitation(id) => self.excitations.contains(&id),
            Switchable::Output(id) => self.outputs.contains(&id),
        }
    }

    /// Removes `entity` from its list; whether it was there.
    pub fn forget(&mut self, entity: Switchable) -> bool {
        fn remove<T: PartialEq>(list: &mut Vec<T>, id: T) -> bool {
            let before = list.len();
            list.retain(|item| *item != id);
            list.len() != before
        }
        match entity {
            Switchable::Node(id) => remove(&mut self.geometry, id),
            Switchable::Element(id) => remove(&mut self.elements, id),
            Switchable::Excitation(id) => remove(&mut self.excitations, id),
            Switchable::Output(id) => remove(&mut self.outputs, id),
        }
    }

    /// Every entity listed, in the lists' order.
    pub fn entities(&self) -> Vec<Switchable> {
        let geometry = self.geometry.iter().copied().map(Switchable::Node);
        let elements = self.elements.iter().copied().map(Switchable::Element);
        let excitations = self.excitations.iter().copied().map(Switchable::Excitation);
        let outputs = self.outputs.iter().copied().map(Switchable::Output);
        geometry
            .chain(elements)
            .chain(excitations)
            .chain(outputs)
            .collect()
    }
}

impl Switchable {
    /// The list it belongs in, as the API names it.
    pub fn list(self) -> &'static str {
        match self {
            Switchable::Node(_) => "geometry",
            Switchable::Element(_) => "elements",
            Switchable::Excitation(_) => "excitations",
            Switchable::Output(_) => "outputs",
        }
    }

    fn id(self) -> String {
        match self {
            Switchable::Node(id) => id.to_string(),
            Switchable::Element(id) => id.to_string(),
            Switchable::Excitation(id) => id.to_string(),
            Switchable::Output(id) => id.to_string(),
        }
    }
}

/// Terminals driven together in one run. Its spectra are divided by the
/// reference signal's, so they are what a drive of the reference signal
/// replaced by `cos(2πft)` gives.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Simultaneous<F> {
    /// At least one, each terminal once.
    pub drives: Vec<Drive<F>>,

    /// The signal spectra are referred to; absent means the first drive's
    /// excitation's signal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_signal: Option<SignalId>,

    /// Where drives' phases are taken, project frequency unit, positive;
    /// absent means the middle of the frequencies of interest.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub phase_frequency: Option<F>,
}

/// One terminal of a simultaneous run: its excitation's signal, times
/// `amplitude` (1 when absent, negative for the opposite sign), starting
/// `delay` later (project time unit, 0 when absent, not negative) and
/// later still by `phase` (degrees, 0 when absent) of a period at the
/// phase frequency. A drive of a copied excitation drives every copy, its
/// values evaluated with each copy's `$i`, `$j`, `$k` and `$n`, unless
/// `copy` picks one.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Drive<F> {
    pub excitation: ExcitationId,

    /// One copy of a copied excitation, by its number; absent, every copy.
    /// In the model, each drive names its copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<u32>,

    /// The port mode; 0 when absent, and for excitations without modes.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub mode: usize,

    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub amplitude: Option<F>,

    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub delay: Option<F>,

    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub phase: Option<F>,
}

impl<F> Drive<F> {
    /// Its terminal; in copy 0 when it names no copy.
    pub fn terminal(&self) -> Terminal {
        Terminal::of(self.excitation, self.copy.unwrap_or(0), self.mode)
    }
}

impl Simultaneous<crate::expressions::engine::ExpressionValue> {
    /// Each drive's delay, s: its own, and its phase's share of a period
    /// at the phase frequency, a negative phase taken as its turn up to
    /// 360°. `interest` is the frequencies of interest, Hz, whose middle
    /// is the phase frequency when the setup gives none.
    pub fn delays(&self, interest: (f64, f64)) -> Result<Vec<f64>, String> {
        let constant = |value: &crate::expressions::engine::ExpressionValue, what: &str| {
            value
                .constant()
                .ok_or_else(|| format!("{what} must be a constant"))
        };
        let frequency = match &self.phase_frequency {
            Some(value) => constant(value, "the phase frequency")?,
            None => (interest.0 + interest.1) / 2.0,
        };
        self.drives
            .iter()
            .map(|drive| {
                let delay = match &drive.delay {
                    Some(value) => constant(value, "a drive's delay")?,
                    None => 0.0,
                };
                let phase = match &drive.phase {
                    Some(value) => constant(value, "a drive's phase")?,
                    None => return Ok(delay),
                };
                if !(frequency.is_finite() && frequency > 0.0) {
                    return Err("phases need a positive phase frequency".into());
                }
                let turn = phase.rem_euclid(2.0 * std::f64::consts::PI);
                Ok(delay + turn / (2.0 * std::f64::consts::PI * frequency))
            })
            .collect()
    }
}

/// `None`, without the `Default` bound `#[serde(default)]` puts on `F`.
fn none<T>() -> Option<T> {
    None
}

fn is_zero(value: &usize) -> bool {
    *value == 0
}

/// A setting's value: a constant expression in project units, or one of
/// the setting's options.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SettingValue<F> {
    Choice { choice: String },
    Expression(F),
}

/// Every numeric setting. The project does not know a setting's quantity,
/// so values stay in project units; the job service converts them with the
/// quantity its solver declares.
pub static SETTING: FieldSpec = FieldSpec::constant("setting", Quantity::Dimensionless);
pub static DRIVE_AMPLITUDE: FieldSpec =
    FieldSpec::constant("amplitude", Quantity::Dimensionless).per_copy();
pub static DRIVE_DELAY: FieldSpec = FieldSpec::constant("delay", Quantity::Time)
    .non_negative()
    .per_copy();
pub static DRIVE_PHASE: FieldSpec = FieldSpec::constant("phase", Quantity::Angle).per_copy();
pub static PHASE_FREQUENCY: FieldSpec =
    FieldSpec::constant("phase_frequency", Quantity::Frequency).positive();
pub static RULE_STEP: FieldSpec = FieldSpec::constant("step", Quantity::Length).positive();
pub static RULE_CELLS_ACROSS: FieldSpec =
    FieldSpec::constant("cells_across", Quantity::Dimensionless).positive();
pub static RULE_EDGE_STEP: FieldSpec =
    FieldSpec::constant("edge_step", Quantity::Length).positive();
pub static RULE_BUFFER: FieldSpec =
    FieldSpec::constant("buffer", Quantity::Dimensionless).non_negative();

impl<F> FieldSet<F> for SolverSetup<F> {
    type With<G> = SolverSetup<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        let mut fields: Vec<_> = self
            .settings
            .iter()
            .filter_map(|(key, value)| match value {
                SettingValue::Expression(field) => {
                    Some((format!("settings.{key}"), &SETTING, field))
                }
                SettingValue::Choice { .. } => None,
            })
            .collect();
        for (index, drive) in self.drives().iter().enumerate() {
            let path = |name: &str| format!("simultaneous.drives[{index}].{name}");
            fields.extend(
                drive
                    .amplitude
                    .iter()
                    .map(|value| (path("amplitude"), &DRIVE_AMPLITUDE, value)),
            );
            fields.extend(
                drive
                    .delay
                    .iter()
                    .map(|value| (path("delay"), &DRIVE_DELAY, value)),
            );
            fields.extend(
                drive
                    .phase
                    .iter()
                    .map(|value| (path("phase"), &DRIVE_PHASE, value)),
            );
        }
        if let Some(frequency) = self
            .simultaneous
            .as_ref()
            .and_then(|simultaneous| simultaneous.phase_frequency.as_ref())
        {
            fields.push((
                "simultaneous.phase_frequency".into(),
                &PHASE_FREQUENCY,
                frequency,
            ));
        }
        for (index, rule) in self.mesh_rules.iter().enumerate() {
            let path = |name: &str| format!("mesh_rules[{index}].{name}");
            for (name, spec, value) in [
                ("step", &RULE_STEP, &rule.step),
                ("cells_across", &RULE_CELLS_ACROSS, &rule.cells_across),
                ("edge_step", &RULE_EDGE_STEP, &rule.edge_step),
                ("buffer", &RULE_BUFFER, &rule.buffer),
            ] {
                fields.extend(value.iter().map(|value| (path(name), spec, value)));
            }
        }
        fields
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> SolverSetup<G> {
        SolverSetup {
            solver: self.solver,
            settings: self
                .settings
                .into_iter()
                .map(|(key, value)| {
                    let value = match value {
                        SettingValue::Expression(field) => {
                            SettingValue::Expression(f(&SETTING, field))
                        }
                        SettingValue::Choice { choice } => SettingValue::Choice { choice },
                    };
                    (key, value)
                })
                .collect(),
            excitations: self.excitations,
            simultaneous: self.simultaneous.map(|simultaneous| Simultaneous {
                drives: simultaneous
                    .drives
                    .into_iter()
                    .map(|drive| Drive {
                        excitation: drive.excitation,
                        copy: drive.copy,
                        mode: drive.mode,
                        amplitude: drive.amplitude.map(|value| f(&DRIVE_AMPLITUDE, value)),
                        delay: drive.delay.map(|value| f(&DRIVE_DELAY, value)),
                        phase: drive.phase.map(|value| f(&DRIVE_PHASE, value)),
                    })
                    .collect(),
                reference_signal: simultaneous.reference_signal,
                phase_frequency: simultaneous
                    .phase_frequency
                    .map(|value| f(&PHASE_FREQUENCY, value)),
            }),
            diagnostics: self.diagnostics,
            disabled: self.disabled,
            mesh_rules: self
                .mesh_rules
                .into_iter()
                .map(|rule| MeshRule {
                    nodes: rule.nodes,
                    tags: rule.tags,
                    step: rule.step.map(|value| f(&RULE_STEP, value)),
                    cells_across: rule.cells_across.map(|value| f(&RULE_CELLS_ACROSS, value)),
                    edge_step: rule.edge_step.map(|value| f(&RULE_EDGE_STEP, value)),
                    buffer: rule.buffer.map(|value| f(&RULE_BUFFER, value)),
                    ignore: rule.ignore,
                })
                .collect(),
        }
    }
}

impl<F> SolverSetup<F> {
    /// The excitations the setup lists, or `None` for all of them.
    pub fn excitations(&self) -> Option<&[ExcitationId]> {
        self.excitations.as_deref()
    }

    pub(crate) fn excitations_mut(&mut self) -> &mut Option<Vec<ExcitationId>> {
        &mut self.excitations
    }

    /// The simultaneous drives, if the setup solves its excitations
    /// together.
    pub fn simultaneous(&self) -> Option<&Simultaneous<F>> {
        self.simultaneous.as_ref()
    }

    /// The simultaneous drives; none when it solves one at a time.
    pub fn drives(&self) -> &[Drive<F>] {
        self.simultaneous
            .as_ref()
            .map_or(&[], |simultaneous| &simultaneous.drives)
    }

    pub(crate) fn drives_mut(&mut self) -> Option<&mut Vec<Drive<F>>> {
        self.simultaneous
            .as_mut()
            .map(|simultaneous| &mut simultaneous.drives)
    }

    /// Every excitation the setup names, in its list or its drives.
    pub fn named_excitations(&self) -> Vec<ExcitationId> {
        let mut ids: Vec<_> = self.excitations().unwrap_or_default().to_vec();
        ids.extend(self.drives().iter().map(|drive| drive.excitation));
        ids
    }

    /// Checks what a project can check without knowing the solver: a solver
    /// id, setting keys and diagnostic ids that are identifiers.
    pub fn check_names(&self) -> Result<(), ProjectError> {
        if !is_key(&self.solver) {
            return Err(ProjectError::InvalidSetup(format!(
                "'{}' is not a solver id: use lowercase letters, digits and underscores",
                self.solver
            )));
        }
        if let Some(key) = self.settings.keys().find(|key| !is_key(key)) {
            return Err(ProjectError::InvalidSetup(format!(
                "'{key}' is not a setting key: use lowercase letters, digits and underscores"
            )));
        }
        if let Some(id) = self.diagnostics.iter().find(|id| !is_key(id)) {
            return Err(ProjectError::InvalidSetup(format!(
                "'{id}' is not a diagnostic id: use lowercase letters, digits and underscores"
            )));
        }
        for tag in &self.disabled.tags {
            crate::data::node::check_tag(tag)
                .map_err(|error| ProjectError::InvalidSetup(format!("disabled.tags: {error}")))?;
        }
        for (index, rule) in self.mesh_rules.iter().enumerate() {
            for tag in &rule.tags {
                crate::data::node::check_tag(tag).map_err(|error| {
                    ProjectError::InvalidSetup(format!("mesh_rules[{index}].tags: {error}"))
                })?;
            }
        }
        let entities = self.disabled.entities();
        match (1..entities.len()).find(|&i| entities[..i].contains(&entities[i])) {
            Some(i) => Err(ProjectError::InvalidSetup(format!(
                "disabled.{} lists {} twice",
                entities[i].list(),
                entities[i].id()
            ))),
            None => Ok(()),
        }
    }

    /// Checks that every entity the setup leaves out, and every node its
    /// mesh rules select, exists.
    pub fn check_disabled(&self, exists: impl Fn(Switchable) -> bool) -> Result<(), ProjectError> {
        for (index, rule) in self.mesh_rules.iter().enumerate() {
            if let Some(missing) = rule.nodes.iter().find(|&&id| !exists(Switchable::Node(id))) {
                return Err(ProjectError::InvalidSetup(format!(
                    "mesh_rules[{index}] selects node {missing}, which does not exist"
                )));
            }
        }
        match self.disabled.entities().into_iter().find(|&e| !exists(e)) {
            Some(missing) => Err(ProjectError::InvalidSetup(format!(
                "disabled.{} lists {}, which does not exist",
                missing.list(),
                missing.id()
            ))),
            None => Ok(()),
        }
    }
}

impl SolverSetup<String> {
    /// A setup for `solver` with every setting at its default and all
    /// excitations.
    pub fn new(solver: &str) -> Self {
        Self {
            solver: solver.to_owned(),
            settings: BTreeMap::new(),
            excitations: None,
            simultaneous: None,
            diagnostics: Vec::new(),
            disabled: Disabled::default(),
            mesh_rules: Vec::new(),
        }
    }

    /// The same setup solving `drives` together: `(excitation, mode,
    /// amplitude, delay)`.
    pub fn with_drives(mut self, drives: &[(ExcitationId, usize, &str, &str)]) -> Self {
        self.simultaneous = Some(Simultaneous {
            drives: drives
                .iter()
                .map(|&(excitation, mode, amplitude, delay)| Drive {
                    excitation,
                    copy: None,
                    mode,
                    amplitude: Some(amplitude.to_owned()),
                    delay: Some(delay.to_owned()),
                    phase: None,
                })
                .collect(),
            reference_signal: None,
            phase_frequency: None,
        });
        self
    }

    /// The same setup also asking for the diagnostic `id`.
    pub fn with_diagnostic(mut self, id: &str) -> Self {
        self.diagnostics.push(id.to_owned());
        self
    }

    /// The same setup with the expression `source` for setting `key`.
    pub fn with(mut self, key: &str, source: &str) -> Self {
        self.settings
            .insert(key.to_owned(), SettingValue::Expression(source.to_owned()));
        self
    }

    /// The same setup with option `choice` for setting `key`.
    pub fn with_choice(mut self, key: &str, choice: &str) -> Self {
        self.settings.insert(
            key.to_owned(),
            SettingValue::Choice {
                choice: choice.to_owned(),
            },
        );
        self
    }
}

fn is_key(text: &str) -> bool {
    text.chars()
        .next()
        .is_some_and(|first| first.is_ascii_lowercase())
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// A new setup.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetupInput {
    pub name: String,
    pub setup: SolverSetup<String>,
}

/// Changes to a setup; absent fields are kept.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SetupPatch {
    pub name: Option<String>,
    pub setup: Option<SolverSetup<String>>,
}

/// A setup as clients see it, with its fields in project units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetupInfo {
    pub id: SetupId,
    pub name: String,
    pub setup: SolverSetup<ExprInfo>,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Setup {
    name: String,
    setup: SolverSetup<ExprField>,
}

impl Entity for Setup {
    const KIND: &'static str = "setup";

    fn name(&self) -> &str {
        &self.name
    }
}

impl Setup {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn setup(&self) -> &SolverSetup<ExprField> {
        &self.setup
    }

    fn info(&self, id: SetupId, engine: &Engine) -> SetupInfo {
        SetupInfo {
            id,
            name: self.name.clone(),
            setup: field_infos(&self.setup, engine),
        }
    }
}

/// The project's setups. Excitation references are checked by the project.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Setups {
    pub(crate) items: Collection<SetupId, Setup>,
}

#[cfg(feature = "openapi")]
crate::data::collection::collection_schema!(Setups, Setup);

impl Setups {
    pub fn get(&self, id: SetupId) -> Option<&Setup> {
        self.items.get(id)
    }

    /// Every setup, in id order.
    pub fn iter(&self) -> impl Iterator<Item = (SetupId, &Setup)> {
        self.items.iter()
    }

    pub fn infos(&self, engine: &Engine) -> Vec<SetupInfo> {
        self.iter()
            .map(|(id, setup)| setup.info(id, engine))
            .collect()
    }

    pub fn info(&self, id: SetupId, engine: &Engine) -> Option<SetupInfo> {
        Some(self.get(id)?.info(id, engine))
    }

    /// Names of the setups that list or drive `excitation`, in id order.
    pub fn using_excitation(&self, excitation: ExcitationId) -> Vec<String> {
        self.iter()
            .filter(|(_, setup)| setup.setup.named_excitations().contains(&excitation))
            .map(|(_, setup)| setup.name.clone())
            .collect()
    }

    /// The setups that leave out `entity`, in id order.
    pub fn leaving_out(&self, entity: Switchable) -> Vec<SetupId> {
        self.iter()
            .filter(|(_, setup)| setup.setup.disabled.contains(entity))
            .map(|(id, _)| id)
            .collect()
    }

    /// Removes `entity` from every setup's disabled lists, as when it is
    /// deleted.
    pub(crate) fn forget(&mut self, entity: Switchable) {
        for id in self.leaving_out(entity) {
            let setup = self.items.get_mut(id).expect("listed");
            setup.setup.disabled.forget(entity);
        }
        if let Switchable::Node(node) = entity {
            let ids: Vec<_> = self.items.iter().map(|(id, _)| id).collect();
            for id in ids {
                for rule in &mut self.items.get_mut(id).expect("listed").setup.mesh_rules {
                    rule.nodes.retain(|&id| id != node);
                }
            }
        }
    }

    /// Empties every setup's list of geometry nodes, as when the geometry
    /// is replaced and the ids name new nodes.
    pub(crate) fn forget_geometry(&mut self) {
        let ids: Vec<_> = self.items.iter().map(|(id, _)| id).collect();
        for id in ids {
            let setup = &mut self.items.get_mut(id).expect("listed").setup;
            setup.disabled.geometry.clear();
            for rule in &mut setup.mesh_rules {
                rule.nodes.clear();
            }
        }
    }

    /// Names of the setups that refer their spectra to `signal`.
    pub fn using_signal(&self, signal: SignalId) -> Vec<String> {
        self.iter()
            .filter(|(_, setup)| {
                setup
                    .setup
                    .simultaneous()
                    .is_some_and(|simultaneous| simultaneous.reference_signal == Some(signal))
            })
            .map(|(_, setup)| setup.name.clone())
            .collect()
    }

    pub fn create(
        &mut self,
        input: SetupInput,
        engine: &mut Engine,
    ) -> Result<(SetupId, ChangeSet), ProjectError> {
        let name = self.items.check_name(&input.name, None)?;
        input.setup.check_names()?;
        let (setup, changes) = create_fields(input.setup, engine)?;
        let id = self.items.push(Setup { name, setup });
        Ok((id, changes))
    }

    /// Applies a patch, all of it or nothing.
    pub fn update(
        &mut self,
        id: SetupId,
        patch: SetupPatch,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        if !self.items.contains(id) {
            return Err(ProjectError::SetupNotFound(id));
        }
        let name = patch
            .name
            .map(|name| self.items.check_name(&name, Some(id)))
            .transpose()?;
        if let Some(setup) = &patch.setup {
            setup.check_names()?;
            check_fields(setup)?;
        }

        let entity = self.items.get_mut(id).expect("checked");
        if let Some(name) = name {
            entity.name = name;
        }
        Ok(match patch.setup {
            Some(setup) => replace_fields(&mut entity.setup, setup, engine)?,
            None => ChangeSet::default(),
        })
    }

    pub fn delete(&mut self, id: SetupId, engine: &mut Engine) -> Result<ChangeSet, ProjectError> {
        let setup = self
            .items
            .remove(id)
            .ok_or(ProjectError::SetupNotFound(id))?;
        Ok(delete_fields(&setup.setup, engine))
    }

    pub(crate) fn expression_ids(&self) -> impl Iterator<Item = ExpressionId> + '_ {
        self.iter().flat_map(|(_, setup)| field_ids(&setup.setup))
    }

    /// Each expression with the setup that owns it: `setup 'name'`.
    pub(crate) fn expression_owners(&self) -> impl Iterator<Item = (ExpressionId, String)> + '_ {
        self.iter().flat_map(|(_, setup)| {
            let owner = format!("setup '{}'", setup.name);
            field_ids(&setup.setup)
                .into_iter()
                .map(move |id| (id, owner.clone()))
        })
    }

    /// Every field with its spec, its quantity and a label to name it by.
    /// A setting's quantity is `quantity(solver, key)`, since only its
    /// solver knows it; `None` when that does not either.
    pub(crate) fn rescaled_fields(
        &self,
        quantity: &dyn Fn(&str, &str) -> Option<Quantity>,
    ) -> Vec<(ExprField, &'static FieldSpec, Option<Quantity>, String)> {
        self.iter()
            .flat_map(|(_, setup)| {
                setup
                    .setup
                    .fields()
                    .into_iter()
                    .map(|(path, spec, field)| {
                        let found = match path.strip_prefix("settings.") {
                            Some(key) => quantity(&setup.setup.solver, key),
                            None => Some(spec.quantity),
                        };
                        (
                            *field,
                            spec,
                            found,
                            format!("setup '{}' {path}", setup.name),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Checks loaded setups: valid unique names. Excitation references are
    /// checked by the project.
    pub(crate) fn validate(&self) -> Result<(), String> {
        self.items.validate_names()?;
        for (_, setup) in self.iter() {
            setup
                .setup
                .check_names()
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Drive, Simultaneous};
    use crate::{data::excitation::ExcitationId, expressions::engine::ExpressionValue};

    fn value(value: f64) -> ExpressionValue {
        ExpressionValue::Value { value }
    }

    fn drive(delay: Option<f64>, phase: Option<f64>) -> Drive<ExpressionValue> {
        Drive {
            excitation: ExcitationId(0),
            copy: None,
            mode: 0,
            amplitude: None,
            delay: delay.map(value),
            phase: phase.map(|degrees: f64| value(degrees.to_radians())),
        }
    }

    #[test]
    fn a_phase_is_its_share_of_a_period_at_the_phase_frequency() {
        let together = |phase_frequency: Option<f64>| Simultaneous {
            drives: vec![
                drive(None, None),
                drive(Some(1e-9), Some(90.0)),
                drive(None, Some(-90.0)),
            ],
            reference_signal: None,
            phase_frequency: phase_frequency.map(value),
        };
        let close = |a: &[f64], b: &[f64]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-18);
        // At 1 GHz a period is 1 ns: 90° adds 0.25 ns, −90° turns to 270°.
        let delays = together(Some(1e9)).delays((0.0, 0.0)).unwrap();
        assert!(close(&delays, &[0.0, 1.25e-9, 0.75e-9]), "{delays:?}");
        // Without one, the middle of the frequencies of interest.
        let delays = together(None).delays((1e9, 3e9)).unwrap();
        assert!(close(&delays, &[0.0, 1.125e-9, 0.375e-9]), "{delays:?}");
        assert!(together(None).delays((0.0, 0.0)).is_err());
    }
}
