//! The model computed from a project definition on request.
//!
//! Edits to a project only mark its model dirty; [`Model::build`] runs when the
//! user (or a script) asks for an update. Colouring and the mesh will join
//! here.
//!
//! All model values are SI: metres, hertz, seconds. Project expressions are
//! written in the project's units and converted here.

use crate::{
    Real,
    data::{
        capability::Capabilities,
        domain::{Boundary, Dimension, Face, Faces},
        excitation::{Direction, ExcitationId, ExcitationKind, Excitations},
        field::{FieldSet, FieldSpec, Quantity, field_values},
        material::{MaterialId, MaterialKind},
        object::{ObjectId, Shape},
        output::{Component, OutputId, OutputKind, Outputs, Sampling},
        project::{FREQUENCY_END, FREQUENCY_START, ProjectDefinition},
        setup::{SetupId, SolverSetup},
        signal::{SignalId, SignalKind, Signals},
        units::{Interval, Units},
    },
    expressions::engine::{Engine, ExpressionErrorKind, ExpressionValue},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    /// Increases with every build of a project's model.
    pub revision: u64,
    /// The project's units. Setup settings stay in them: only the solver
    /// knows each setting's quantity.
    pub units: Units,
    /// In Hz.
    pub frequency_range: Interval<ExpressionValue>,
    pub domain: ModelDomain,
    /// Materials the domain and the objects use, in id order.
    pub materials: Vec<ModelMaterial>,
    /// Objects in id order.
    pub objects: Vec<ModelObject>,
    /// Signals the excitations use, in id order.
    pub signals: Vec<ModelSignal>,
    /// Excitations in id order.
    pub excitations: Vec<ModelExcitation>,
    /// Outputs in id order. S-parameters always list their ports here.
    pub outputs: Vec<ModelOutput>,
    /// Setups in id order. Their excitation lists are always resolved here.
    pub setups: Vec<ModelSetup>,
    /// Problems that make the model unusable for any solver run.
    pub issues: Vec<ModelIssue>,
    /// Problems with each setup's own fields. What its solver does not
    /// support, the job service checks against the solver. One entry per
    /// setup, in id order.
    pub setup_issues: Vec<SetupIssues>,
}

/// A setup with its settings in project units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelSetup {
    pub id: SetupId,
    pub name: String,
    pub setup: SolverSetup<ExpressionValue>,
}

/// The problems of one setup.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetupIssues {
    pub setup: SetupId,
    pub issues: Vec<ModelIssue>,
}

/// The computational domain, in metres.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelDomain {
    pub dimension: Dimension,
    pub background: MaterialId,
    pub padding: Faces<ExpressionValue>,
    pub boundaries: Faces<Boundary>,
    /// The z range: the objects' bounding box plus padding. `None` when it
    /// cannot be computed (no objects, or an issue in their bounds or the
    /// padding).
    pub extent: Option<Interval<Real>>,
}

/// A material with its properties in SI units. Varying properties carry a
/// preview value; a solver evaluates them where and when it needs them.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelMaterial {
    pub id: MaterialId,
    pub name: String,
    pub kind: MaterialKind<ExpressionValue>,
}

/// An object with its shape in metres.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelObject {
    pub id: ObjectId,
    pub name: String,
    pub material: MaterialId,
    pub shape: Shape<ExpressionValue>,
}

/// A signal with its fields in SI units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelSignal {
    pub id: SignalId,
    pub name: String,
    pub kind: SignalKind<ExpressionValue>,
    /// The frequency band the signal covers, in Hz, for solvers that work
    /// per frequency. `None` for waveform expressions, whose spectrum is not
    /// analysed, or when the band cannot be computed.
    pub band: Option<Interval<Real>>,
}

/// An excitation with its fields in SI units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelExcitation {
    pub id: ExcitationId,
    pub name: String,
    pub signal: SignalId,
    pub kind: ExcitationKind<ExpressionValue>,
}

/// An output with its fields in SI units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelOutput {
    pub id: OutputId,
    pub name: String,
    pub kind: OutputKind<ExpressionValue>,
}

/// A problem that makes the model unusable for a solver run.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelIssue {
    /// The entity the issue concerns.
    pub target: IssueTarget,
    /// The entity's field the issue concerns, if one: `start`,
    /// `electric_dispersion[0].delta`, …
    pub field: Option<String>,
    pub code: IssueCode,
    pub message: String,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IssueTarget {
    FrequencyRange,
    Domain,
    Material { id: MaterialId },
    Object { id: ObjectId },
    Signal { id: SignalId },
    Excitation { id: ExcitationId },
    Output { id: OutputId },
    Setup { id: SetupId },
}

/// Machine-readable kind of a [`ModelIssue`].
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueCode {
    /// A field depends on an application variable it may not use.
    VariableNotAllowed,
    /// A field has no value: a syntax error, unknown parameter, cycle,
    /// numerical error or similar.
    Unevaluable,
    /// An interval's start is not below its end.
    InvalidInterval,
    /// A value outside its allowed range, such as a negative frequency.
    OutOfRange,
    /// Two objects occupy the same space.
    Overlap,
    /// The domain has no extent: there are no objects to size it by.
    EmptyDomain,
    /// Boundaries that do not fit together, such as a periodic face whose
    /// opposite face is not periodic, or a port on a face that is not open.
    BoundaryMismatch,
    /// Two ports on the same face.
    PortConflict,
    /// Something the project's dimension does not have, such as the z
    /// component of a field in 1D.
    DimensionMismatch,
    /// A position outside the computational domain.
    OutsideDomain,
    /// A reference to the wrong kind of entity, such as S-parameters of an
    /// excitation that is not a port, or to none at all.
    InvalidReference,
    /// Something the setup's solver does not support.
    Unsupported,
    /// A setting the solver does not have, or a value of the wrong kind.
    InvalidSetting,
}

impl Model {
    /// Whether the project has no general issues. Setups have their own.
    pub fn is_valid(&self) -> bool {
        self.issues.is_empty()
    }

    /// Whether `setup` can run: no general issues and none of its own.
    pub fn can_run(&self, setup: SetupId) -> bool {
        self.is_valid()
            && self
                .setup_issues
                .iter()
                .any(|report| report.setup == setup && report.issues.is_empty())
    }

    /// What `setup` uses that a solver with `capabilities` does not support;
    /// `None` when there is no such setup. `solver` names it in the messages.
    pub fn unsupported(
        &self,
        setup: SetupId,
        solver: &str,
        capabilities: &Capabilities,
    ) -> Option<Vec<ModelIssue>> {
        let setup = self.setups.iter().find(|entry| entry.id == setup)?;
        let selected = setup.setup.excitations().unwrap_or_default();
        let mut issues = Vec::new();
        check_capabilities(
            solver,
            capabilities,
            &Selection {
                dimension: self.domain.dimension,
                boundaries: self.domain.boundaries,
                materials: &self.materials,
                excitations: self
                    .excitations
                    .iter()
                    .filter(|excitation| selected.contains(&excitation.id))
                    .collect(),
                signals: &self.signals,
                outputs: &self.outputs,
            },
            &mut issues,
        );
        Some(issues)
    }

    pub(crate) fn build(revision: u64, definition: &ProjectDefinition) -> Self {
        let ProjectDefinition {
            units,
            frequency_range,
            expressions: engine,
            materials,
            domain,
            objects,
            signals,
            excitations,
            outputs,
            setups,
            ..
        } = definition;
        let si = |quantity| units.si_factor(quantity);
        let mut issues = Vec::new();

        let frequency = si(Quantity::Frequency);
        let frequency_range = Interval::new(
            frequency_range
                .start
                .value(&FREQUENCY_START, engine)
                .scaled(frequency),
            frequency_range
                .end
                .value(&FREQUENCY_END, engine)
                .scaled(frequency),
        );
        let band = check_frequency_range(&frequency_range, &mut issues);

        let mut model_objects: Vec<_> = objects
            .iter()
            .map(|(id, object)| ModelObject {
                id,
                name: object.name().to_owned(),
                material: object.material(),
                shape: field_values(object.shape(), engine, si),
            })
            .collect();
        model_objects.sort_unstable_by_key(|object| object.id);

        let mut used: BTreeSet<_> = model_objects.iter().map(|object| object.material).collect();
        used.insert(domain.background());
        let model_materials: Vec<_> = used
            .into_iter()
            .filter_map(|id| {
                let material = materials.get(id)?;
                Some(ModelMaterial {
                    id,
                    name: material.name().to_owned(),
                    kind: field_values(material.kind(), engine, si),
                })
            })
            .collect();

        for material in &model_materials {
            check_fields(
                IssueTarget::Material { id: material.id },
                "",
                &material.kind,
                &mut issues,
            );
        }

        let padding = field_values(domain.padding(), engine, si);
        let padding_values = check_fields(IssueTarget::Domain, "padding.", &padding, &mut issues);
        let boundaries = domain.boundaries();
        if (boundaries.z_min == Boundary::Periodic) != (boundaries.z_max == Boundary::Periodic) {
            issues.push(ModelIssue {
                target: IssueTarget::Domain,
                field: Some("boundaries".into()),
                code: IssueCode::BoundaryMismatch,
                message: "a periodic boundary needs the opposite face to be periodic too".into(),
            });
        }

        let mut all_bounded = true;
        let mut intervals: Vec<(ObjectId, &str, Real, Real)> = Vec::new();
        for object in &model_objects {
            let target = IssueTarget::Object { id: object.id };
            let values = check_fields(target, "", &object.shape, &mut issues);
            let Shape::Interval { .. } = object.shape;
            let (Some(start), Some(end)) = (values[0], values[1]) else {
                all_bounded = false;
                continue;
            };
            if start >= end {
                issues.push(ModelIssue {
                    target,
                    field: None,
                    code: IssueCode::InvalidInterval,
                    message: format!(
                        "object '{}' starts at {start} m, not below its end {end} m",
                        object.name
                    ),
                });
                all_bounded = false;
                continue;
            }
            intervals.push((object.id, &object.name, start, end));
        }

        intervals.sort_by(|a, b| a.2.total_cmp(&b.2).then(a.0.cmp(&b.0)));
        for pair in intervals.windows(2) {
            let ((_, left, _, left_end), (right_id, right, right_start, _)) = (pair[0], pair[1]);
            if right_start < left_end {
                issues.push(ModelIssue {
                    target: IssueTarget::Object { id: right_id },
                    field: None,
                    code: IssueCode::Overlap,
                    message: format!("object '{right}' overlaps object '{left}'"),
                });
            }
        }

        let bounding_box = intervals
            .iter()
            .map(|&(_, _, start, end)| (start, end))
            .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)));
        if objects.iter().next().is_none() {
            issues.push(ModelIssue {
                target: IssueTarget::Domain,
                field: None,
                code: IssueCode::EmptyDomain,
                message: "the domain is empty: add an object to give it a size".into(),
            });
        }
        let extent = match (bounding_box, &padding_values[..]) {
            (Some((start, end)), &[Some(pad_min), Some(pad_max)]) if all_bounded => {
                Some(Interval::new(start - pad_min, end + pad_max))
            }
            _ => None,
        };

        let boundaries = domain.boundaries();
        let model_excitations = build_excitations(excitations, boundaries, engine, si, &mut issues);
        let model_outputs =
            build_outputs(outputs, &model_excitations, extent, engine, si, &mut issues);
        let model_signals =
            build_signals(signals, &model_excitations, band, engine, si, &mut issues);

        let mut model_setups = Vec::new();
        let mut setup_issues = Vec::new();
        for (id, setup) in setups.iter() {
            let target = IssueTarget::Setup { id };
            let mut issues = Vec::new();
            let mut values = field_values(setup.setup(), engine, si);
            check_fields(target, "", &values, &mut issues);
            let selected: Vec<_> = match values.excitations() {
                Some(list) => list.to_vec(),
                None => model_excitations
                    .iter()
                    .map(|excitation| excitation.id)
                    .collect(),
            };
            if selected.is_empty() {
                issues.push(ModelIssue {
                    target,
                    field: Some("excitations".into()),
                    code: IssueCode::InvalidReference,
                    message: "a run needs at least one excitation".into(),
                });
            }
            // Column j of an S-matrix comes from exciting port j.
            for output in &model_outputs {
                let OutputKind::SParameters { ports: Some(ports) } = &output.kind else {
                    continue;
                };
                for port in ports.iter().filter(|port| !selected.contains(port)) {
                    let name = model_excitations
                        .iter()
                        .find(|excitation| excitation.id == *port)
                        .map_or_else(|| port.to_string(), |excitation| excitation.name.clone());
                    issues.push(ModelIssue {
                        target,
                        field: Some("excitations".into()),
                        code: IssueCode::InvalidReference,
                        message: format!(
                            "S-parameters '{}' need port '{name}', which the setup does not excite",
                            output.name
                        ),
                    });
                }
            }
            *values.excitations_mut() = Some(selected);
            model_setups.push(ModelSetup {
                id,
                name: setup.name().to_owned(),
                setup: values,
            });
            setup_issues.push(SetupIssues { setup: id, issues });
        }

        Self {
            revision,
            units: *units,
            frequency_range,
            domain: ModelDomain {
                dimension: domain.dimension(),
                background: domain.background(),
                padding,
                boundaries,
                extent,
            },
            materials: model_materials,
            objects: model_objects,
            signals: model_signals,
            excitations: model_excitations,
            outputs: model_outputs,
            setups: model_setups,
            setup_issues,
            issues,
        }
    }
}

/// Checks every field of a group and returns their constant values, `None`
/// where a field has none (varying, or with an issue). `prefix` goes before
/// each field path in issues, such as `padding.`.
fn check_fields<T: FieldSet<ExpressionValue>>(
    target: IssueTarget,
    prefix: &str,
    group: &T,
    issues: &mut Vec<ModelIssue>,
) -> Vec<Option<Real>> {
    group
        .fields()
        .into_iter()
        .map(|(path, spec, value)| {
            check_value(target, &format!("{prefix}{path}"), spec, value, issues)
        })
        .collect()
}

/// Checks the frequency range and returns it when it is usable.
fn check_frequency_range(
    range: &Interval<ExpressionValue>,
    issues: &mut Vec<ModelIssue>,
) -> Option<Interval<Real>> {
    let target = IssueTarget::FrequencyRange;
    let (Some(start), Some(end)) = (
        check_value(target, "start", &FREQUENCY_START, &range.start, issues),
        check_value(target, "end", &FREQUENCY_END, &range.end, issues),
    ) else {
        return None;
    };
    if start >= end {
        issues.push(ModelIssue {
            target,
            field: None,
            code: IssueCode::InvalidInterval,
            message: format!("frequency range start {start} Hz is not below its end {end} Hz"),
        });
        return None;
    }
    Some(Interval::new(start, end))
}

fn build_excitations(
    excitations: &Excitations,
    boundaries: Faces<Boundary>,
    engine: &Engine,
    si: impl Fn(Quantity) -> Real + Copy,
    issues: &mut Vec<ModelIssue>,
) -> Vec<ModelExcitation> {
    let mut ports: Vec<(Face, crate::data::excitation::Polarization, &str)> = Vec::new();
    let mut model = Vec::new();
    for (id, excitation) in excitations.iter() {
        let target = IssueTarget::Excitation { id };
        let kind = field_values(excitation.kind(), engine, si);
        check_fields(target, "", &kind, issues);

        if let ExcitationKind::PlaneWave { direction, .. } = kind {
            // A plane wave comes from outside the domain, through the face
            // it travels away from.
            let face = match direction {
                Direction::PlusZ => Face::ZMin,
                Direction::MinusZ => Face::ZMax,
            };
            let boundary = *boundaries.get(face);
            if boundary != Boundary::Open {
                issues.push(ModelIssue {
                    target,
                    field: Some("direction".into()),
                    code: IssueCode::BoundaryMismatch,
                    message: format!(
                        "plane wave '{}' enters through {}, which must be open, not {}",
                        excitation.name(),
                        face.name(),
                        boundary.name()
                    ),
                });
            }
        }
        if let ExcitationKind::Port {
            face, polarization, ..
        } = kind
        {
            let boundary = *boundaries.get(face);
            if boundary != Boundary::Open {
                issues.push(ModelIssue {
                    target,
                    field: Some("face".into()),
                    code: IssueCode::BoundaryMismatch,
                    message: format!(
                        "port '{}' needs an open boundary at {}, not {}",
                        excitation.name(),
                        face.name(),
                        boundary.name()
                    ),
                });
            }
            if let Some((_, _, other)) = ports
                .iter()
                .find(|(used, polarized, _)| *used == face && *polarized == polarization)
            {
                issues.push(ModelIssue {
                    target,
                    field: Some("face".into()),
                    code: IssueCode::PortConflict,
                    message: format!(
                        "port '{}' is on {} with the same polarization as port '{other}'",
                        excitation.name(),
                        face.name()
                    ),
                });
            }
            ports.push((face, polarization, excitation.name()));
        }

        model.push(ModelExcitation {
            id,
            name: excitation.name().to_owned(),
            signal: excitation.signal(),
            kind,
        });
    }
    model
}

/// The signals the excitations use, with their bands.
fn build_signals(
    signals: &Signals,
    excitations: &[ModelExcitation],
    frequency_range: Option<Interval<Real>>,
    engine: &Engine,
    si: impl Fn(Quantity) -> Real + Copy,
    issues: &mut Vec<ModelIssue>,
) -> Vec<ModelSignal> {
    let used: BTreeSet<_> = excitations
        .iter()
        .map(|excitation| excitation.signal)
        .collect();
    let mut model = Vec::new();
    for id in used {
        let Some(signal) = signals.get(id) else {
            continue;
        };
        let target = IssueTarget::Signal { id };
        let kind = field_values(signal.kind(), engine, si);
        let values = check_fields(target, "", &kind, issues);

        let band = match (&kind, &values[..]) {
            (SignalKind::Gaussian, _) => frequency_range,
            (SignalKind::ModulatedGaussian { .. }, &[Some(center), Some(bandwidth)]) => {
                if bandwidth / 2.0 > center {
                    issues.push(ModelIssue {
                        target,
                        field: Some("bandwidth".into()),
                        code: IssueCode::OutOfRange,
                        message: format!(
                            "bandwidth {bandwidth} Hz reaches below 0 Hz: it must be at most \
                             twice the centre frequency {center} Hz"
                        ),
                    });
                    None
                } else {
                    Some(Interval::new(
                        center - bandwidth / 2.0,
                        center + bandwidth / 2.0,
                    ))
                }
            }
            _ => None,
        };

        model.push(ModelSignal {
            id,
            name: signal.name().to_owned(),
            kind,
            band,
        });
    }
    model
}

/// The constant SI value of a field, or `None` when it has none. Pushes an
/// issue when the field has an error or its value is out of range; a varying
/// value is fine, since fields only vary where their spec allows it.
fn check_value(
    target: IssueTarget,
    path: &str,
    spec: &FieldSpec,
    value: &ExpressionValue,
    issues: &mut Vec<ModelIssue>,
) -> Option<Real> {
    let (code, message) = match value {
        ExpressionValue::Value { value } if spec.range.contains(*value) => return Some(*value),
        ExpressionValue::Value { value } => (
            IssueCode::OutOfRange,
            format!("{path} {}, but is {value}", spec.range.requirement()),
        ),
        ExpressionValue::Varying { .. } => return None,
        ExpressionValue::Error {
            error: ExpressionErrorKind::VariableNotAllowed,
            message,
        } => (IssueCode::VariableNotAllowed, message.clone()),
        ExpressionValue::Error { message, .. } => {
            (IssueCode::Unevaluable, format!("{path}: {message}"))
        }
        ExpressionValue::Unevaluated => (
            IssueCode::Unevaluable,
            format!("{path} could not be evaluated"),
        ),
    };
    issues.push(ModelIssue {
        target,
        field: Some(path.to_owned()),
        code,
        message,
    });
    None
}

fn build_outputs(
    outputs: &Outputs,
    excitations: &[ModelExcitation],
    extent: Option<Interval<Real>>,
    engine: &Engine,
    si: impl Fn(Quantity) -> Real + Copy,
    issues: &mut Vec<ModelIssue>,
) -> Vec<ModelOutput> {
    let is_port =
        |excitation: &ModelExcitation| matches!(excitation.kind, ExcitationKind::Port { .. });
    let mut model = Vec::new();
    for (id, output) in outputs.iter() {
        let target = IssueTarget::Output { id };
        let mut kind = field_values(output.kind(), engine, si);
        let values = check_fields(target, "", &kind, issues);
        let mut issue = |field: Option<&str>, code, message: String| {
            issues.push(ModelIssue {
                target,
                field: field.map(str::to_owned),
                code,
                message,
            });
        };

        match &mut kind {
            OutputKind::FieldProbe { component, .. } => {
                if *component == Component::Z {
                    issue(
                        Some("component"),
                        IssueCode::DimensionMismatch,
                        "1D fields are transverse: their z component is always zero".into(),
                    );
                }
                if let (Some(position), Some(extent)) = (values[0], extent)
                    && !(extent.start..=extent.end).contains(&position)
                {
                    issue(
                        Some("position"),
                        IssueCode::OutsideDomain,
                        format!(
                            "position {position} m is outside the domain, {} to {} m",
                            extent.start, extent.end
                        ),
                    );
                }
            }
            OutputKind::FieldMonitor {
                at: Sampling::Times { .. },
                ..
            } => {
                if let [Some(start), Some(end), _] = values[..]
                    && end < start
                {
                    issue(
                        None,
                        IssueCode::InvalidInterval,
                        format!("monitor ends at {end} s, before its start {start} s"),
                    );
                }
            }
            OutputKind::FieldMonitor { .. } => {}
            OutputKind::SParameters { ports } => {
                for &excitation in ports.iter().flatten() {
                    let found = excitations.iter().find(|e| e.id == excitation);
                    if let Some(found) = found
                        && !is_port(found)
                    {
                        issue(
                            Some("ports"),
                            IssueCode::InvalidReference,
                            format!("excitation '{}' is not a port", found.name),
                        );
                    }
                }
                let resolved: Vec<_> = match ports {
                    Some(ports) => ports.clone(),
                    None => excitations
                        .iter()
                        .filter(|excitation| is_port(excitation))
                        .map(|excitation| excitation.id)
                        .collect(),
                };
                if resolved.is_empty() {
                    issue(
                        Some("ports"),
                        IssueCode::InvalidReference,
                        "S-parameters need at least one port".into(),
                    );
                }
                *ports = Some(resolved);
            }
        }

        model.push(ModelOutput {
            id,
            name: output.name().to_owned(),
            kind,
        });
    }
    model
}

/// How the API spells a unit enum value, such as `s_parameters`.
fn api_name(value: &impl Serialize) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The parts of the model a setup's run uses.
struct Selection<'a> {
    dimension: Dimension,
    boundaries: Faces<Boundary>,
    materials: &'a [ModelMaterial],
    excitations: Vec<&'a ModelExcitation>,
    signals: &'a [ModelSignal],
    outputs: &'a [ModelOutput],
}

/// Reports everything in `selection` that a solver with `capabilities` does
/// not support.
fn check_capabilities(
    solver: &str,
    capabilities: &Capabilities,
    selection: &Selection,
    issues: &mut Vec<ModelIssue>,
) {
    let mut unsupported = |target, field: Option<&str>, what: String| {
        issues.push(ModelIssue {
            target,
            field: field.map(str::to_owned),
            code: IssueCode::Unsupported,
            message: format!("{solver} does not support {what}"),
        });
    };

    if !capabilities.dimensions.contains(&selection.dimension) {
        unsupported(
            IssueTarget::Domain,
            None,
            format!("dimension '{}'", api_name(&selection.dimension)),
        );
    }
    for (face, boundary) in selection.boundaries.iter() {
        if !capabilities.boundaries.contains(boundary) {
            unsupported(
                IssueTarget::Domain,
                Some(&format!("boundaries.{face}")),
                format!("{} boundaries", boundary.name()),
            );
        }
    }

    for material in selection.materials {
        let target = IssueTarget::Material { id: material.id };
        for (path, _, value) in material.kind.fields() {
            let ExpressionValue::Varying { variables, .. } = value else {
                continue;
            };
            if variables.time && !capabilities.time_varying_materials {
                unsupported(
                    target,
                    Some(&path),
                    format!("time-varying materials ('{}' {path})", material.name),
                );
            }
            if (variables.x || variables.y || variables.z) && !capabilities.space_varying_materials
            {
                unsupported(
                    target,
                    Some(&path),
                    format!("space-varying materials ('{}' {path})", material.name),
                );
            }
        }
        if let MaterialKind::Normal(normal) = &material.kind
            && !(normal.electric_dispersion.is_empty() && normal.magnetic_dispersion.is_empty())
            && !capabilities.dispersion
        {
            unsupported(
                target,
                None,
                format!("dispersive materials ('{}')", material.name),
            );
        }
    }

    for excitation in &selection.excitations {
        let target = IssueTarget::Excitation { id: excitation.id };
        let kind = excitation.kind.kind_type();
        if !capabilities.excitations.contains(&kind) {
            unsupported(
                target,
                None,
                format!("{} excitations ('{}')", api_name(&kind), excitation.name),
            );
        }
        if let Some(signal) = selection
            .signals
            .iter()
            .find(|signal| signal.id == excitation.signal)
        {
            let kind = signal.kind.kind_type();
            if !capabilities.signals.contains(&kind) {
                unsupported(
                    IssueTarget::Signal { id: signal.id },
                    None,
                    format!(
                        "{} signals ('{}', used by '{}')",
                        api_name(&kind),
                        signal.name,
                        excitation.name
                    ),
                );
            }
        }
    }

    for output in selection.outputs {
        let kind = output.kind.kind_type();
        if !capabilities.outputs.contains(&kind) {
            unsupported(
                IssueTarget::Output { id: output.id },
                None,
                format!("{} outputs ('{}')", api_name(&kind), output.name),
            );
        }
    }
}
