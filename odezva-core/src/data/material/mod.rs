//! Materials: the project's material library.
//!
//! Material properties are expression fields. The bulk properties may use
//! `$t`, `$x`, `$y` and `$z`, which is how time- and space-varying materials
//! are defined; dispersion terms must be constant. Every project has two
//! built-in materials, Vacuum and PEC, that can be renamed and recolored but
//! not deleted or otherwise changed. Colors are expression fields too, for
//! clients only: they may vary like the properties, and never affect a run.

use crate::{
    data::{
        collection::{Collection, Entity, entity_id},
        field::{
            ExprField, ExprInfo, FieldSet, FieldSpec, Quantity, check_fields, create_fields,
            delete_fields, field_ids, field_infos, field_specs, field_values, replace_fields,
        },
        project::ProjectError,
    },
    expressions::{
        ExpressionId,
        engine::{ChangeSet, Engine, VariableDependencies},
    },
};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

mod color;
pub mod dispersion_table;
pub mod loss_tangent;
pub mod lossy_metal;

pub(crate) use color::wraps;
pub use color::{ColorInput, ColorScale, MaterialColor, PreviewColor, PreviewColorInput, Rgba};
pub use dispersion_table::{DispersionTable, TableFit, TablePoint};
pub use loss_tangent::{LossTangent, LossTangentFit};

entity_id!(MaterialId);

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuiltinMaterial {
    Vacuum,
    Pec,
}

/// What a material is. `F` is the field type: sources in requests, fields in
/// saved projects, values in the model.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MaterialKind<F> {
    /// Perfect electric conductor.
    Pec,
    /// Isotropic, linear material.
    Normal(NormalMaterial<F>),
    /// A good conductor, solved by its surface impedance.
    LossyMetal(lossy_metal::LossyMetal<F>),
}

/// An isotropic, linear material. With dispersion terms, `epsilon_r` and
/// `mu_r` are the values at infinite frequency; with a loss tangent,
/// `epsilon_r` (with a magnetic one, `mu_r`) is the real part at its
/// frequency.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NormalMaterial<F> {
    /// Relative permittivity; may use `$t $x $y $z`.
    pub epsilon_r: F,
    /// Relative permeability; may use `$t $x $y $z`.
    pub mu_r: F,
    /// Electric conductivity in S/m; may use `$t $x $y $z`.
    pub sigma: F,
    /// Magnetic conductivity in Ω/m; may use `$t $x $y $z`.
    pub sigma_m: F,
    #[serde(default = "Vec::new")]
    pub electric_dispersion: Vec<DispersionTerm<F>>,
    #[serde(default = "Vec::new")]
    pub magnetic_dispersion: Vec<DispersionTerm<F>>,
    /// Wideband dielectric loss given at one frequency; excludes electric
    /// dispersion terms and needs a constant `epsilon_r`.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub loss_tangent: Option<LossTangent<F>>,
    /// Wideband magnetic loss given at one frequency; excludes magnetic
    /// dispersion terms and needs a constant `mu_r`.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub magnetic_loss_tangent: Option<LossTangent<F>>,
    /// ε_r over frequency, as measured: the fit replaces `epsilon_r`, and
    /// excludes electric dispersion terms and a loss tangent.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub dispersion_table: Option<DispersionTable>,
    /// μ_r over frequency: the fit replaces `mu_r`, and excludes magnetic
    /// dispersion terms and a magnetic loss tangent.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub magnetic_dispersion_table: Option<DispersionTable>,
    /// Values along x, y and z that replace the bulk properties there, for
    /// a crystal with its axes along the coordinates; absent, the material
    /// is isotropic. Dispersion terms and loss tangents stay isotropic.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub anisotropy: Option<Anisotropy<F>>,
    /// An instantaneous nonlinear polarization added to D.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub nonlinear: Option<Nonlinear<F>>,
    /// A magnetized ferrite's gyrotropic permeability, added to `mu_r`;
    /// excludes magnetic dispersion terms, a magnetic loss tangent and
    /// table, and an anisotropic μ_r or σ_m, and needs a constant `mu_r`.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub ferrite: Option<Ferrite<F>>,
}

/// A ferrite saturated along `bias` by a static field, by the Polder
/// tensor with Gilbert damping. Across the bias, with ω₀ = 2π
/// `larmor_frequency`, ω_m = 2π `magnetization_frequency` and
/// Ω = ω₀ + jωα (time as e^{jωt}):
///
/// ```text
/// μ = μ_r + ω_m Ω / (Ω² − ω²),   κ = ω ω_m / (Ω² − ω²),   μ_xy = jκ = −μ_yx
/// ```
///
/// for a bias along z; along the bias μ stays `mu_r`. f₀ = γμ₀H₀/2π, H₀
/// the static field inside the ferrite, and f_m = γμ₀M_s/2π: 2.8 MHz per
/// oersted of H₀ and per gauss of 4πM_s, for g = 2. All constant.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ferrite<F> {
    /// The static field's direction; its length does not matter.
    pub bias: BiasDirection<F>,
    /// f₀, Hz: the precession frequency in the static field.
    pub larmor_frequency: F,
    /// f_m, Hz: γμ₀M_s / 2π, from the saturation magnetization.
    pub magnetization_frequency: F,
    /// α, Gilbert's damping: γμ₀ΔH / 2ω at a frequency where the linewidth
    /// ΔH was measured. Absent is lossless.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub damping: Option<F>,
}

/// A bias direction by its x, y and z parts.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BiasDirection<F> {
    pub x: F,
    pub y: F,
    pub z: F,
}

static BIAS: FieldSpec = FieldSpec::constant("bias", Quantity::Dimensionless);
static LARMOR_FREQUENCY: FieldSpec =
    FieldSpec::constant("larmor_frequency", Quantity::Frequency).non_negative();
static MAGNETIZATION_FREQUENCY: FieldSpec =
    FieldSpec::constant("magnetization_frequency", Quantity::Frequency).positive();
static GILBERT_DAMPING: FieldSpec =
    FieldSpec::constant("damping", Quantity::Dimensionless).non_negative();

/// D gains ε₀(χ⁽²⁾ E² + χ⁽³⁾ E³) along E: second-order and Kerr
/// nonlinearity, instantaneous and isotropic. Both in SI, m/V and m²/V²,
/// and constant.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Nonlinear<F> {
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub chi2: Option<F>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub chi3: Option<F>,
}

static CHI2: FieldSpec = FieldSpec::constant("chi2", Quantity::Dimensionless);
static CHI3: FieldSpec = FieldSpec::constant("chi3", Quantity::Dimensionless);

fn none<T>() -> Option<T> {
    None
}

/// Per-axis bulk properties: a diagonal tensor whose entries default to the
/// isotropic values. E along an axis sees that axis's `epsilon_r` and
/// `sigma`, H along it its `mu_r` and `sigma_m`.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anisotropy<F> {
    #[serde(default = "AxisProperties::none")]
    pub x: AxisProperties<F>,
    #[serde(default = "AxisProperties::none")]
    pub y: AxisProperties<F>,
    #[serde(default = "AxisProperties::none")]
    pub z: AxisProperties<F>,
}

/// The bulk properties along one axis; each absent one is the isotropic
/// value.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AxisProperties<F> {
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub epsilon_r: Option<F>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub mu_r: Option<F>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub sigma: Option<F>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub sigma_m: Option<F>,
}

impl<F> AxisProperties<F> {
    fn none() -> Self {
        Self {
            epsilon_r: None,
            mu_r: None,
            sigma: None,
            sigma_m: None,
        }
    }
}

/// The bulk properties one transverse field component sees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxisView<'a, F> {
    pub epsilon_r: &'a F,
    pub mu_r: &'a F,
    pub sigma: &'a F,
    pub sigma_m: &'a F,
}

impl<F> NormalMaterial<F> {
    /// What a field with E along `e` sees: ε and σ along E, μ and σ_m along
    /// H, which lies across E in the plane transverse to z. `e` is x or y.
    pub fn along(&self, e: crate::data::geometry::Axis) -> AxisView<'_, F> {
        use crate::data::geometry::Axis;
        let axes = self.anisotropy.as_ref();
        let (electric, magnetic) = match e {
            Axis::Y => (axes.map(|a| &a.y), axes.map(|a| &a.x)),
            _ => (axes.map(|a| &a.x), axes.map(|a| &a.y)),
        };
        AxisView {
            epsilon_r: electric
                .and_then(|a| a.epsilon_r.as_ref())
                .unwrap_or(&self.epsilon_r),
            sigma: electric
                .and_then(|a| a.sigma.as_ref())
                .unwrap_or(&self.sigma),
            mu_r: magnetic.and_then(|a| a.mu_r.as_ref()).unwrap_or(&self.mu_r),
            sigma_m: magnetic
                .and_then(|a| a.sigma_m.as_ref())
                .unwrap_or(&self.sigma_m),
        }
    }

    /// Whether any axis overrides a bulk property.
    pub fn is_anisotropic(&self) -> bool {
        self.anisotropy.as_ref().is_some_and(|anisotropy| {
            [&anisotropy.x, &anisotropy.y, &anisotropy.z]
                .iter()
                .any(|axis| {
                    axis.epsilon_r.is_some()
                        || axis.mu_r.is_some()
                        || axis.sigma.is_some()
                        || axis.sigma_m.is_some()
                })
        })
    }
}

/// One term of a dispersive response. Frequencies are ordinary
/// frequencies (Hz in SI), not angular ones. Fields may vary in time and
/// space, as ε_r may: the term then follows its equation of motion with the
/// values of the moment, its polarization and that polarization's rate of change
/// continuous across a change.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DispersionTerm<F> {
    Debye {
        /// Static minus infinite-frequency relative value.
        delta: F,
        relaxation_time: F,
    },
    Lorentz {
        delta: F,
        resonance_frequency: F,
        damping: F,
    },
    Drude {
        plasma_frequency: F,
        collision_frequency: F,
    },
}

const fn property(name: &'static str, quantity: Quantity) -> FieldSpec {
    FieldSpec::varying(name, quantity, VariableDependencies::ALL)
}

pub static EPSILON_R: FieldSpec = property("epsilon_r", Quantity::Dimensionless).positive();
pub static MU_R: FieldSpec = property("mu_r", Quantity::Dimensionless).positive();
pub static SIGMA: FieldSpec = property("sigma", Quantity::Conductivity).non_negative();
pub static SIGMA_M: FieldSpec = property("sigma_m", Quantity::MagneticConductivity).non_negative();

static DELTA: FieldSpec = property("delta", Quantity::Dimensionless);
static RELAXATION_TIME: FieldSpec = property("relaxation_time", Quantity::Time).positive();
static RESONANCE_FREQUENCY: FieldSpec =
    property("resonance_frequency", Quantity::Frequency).positive();
static DAMPING: FieldSpec = property("damping", Quantity::Frequency).non_negative();
// 0 is no plasma, so a plasma can switch on.
static PLASMA_FREQUENCY: FieldSpec =
    property("plasma_frequency", Quantity::Frequency).non_negative();
static COLLISION_FREQUENCY: FieldSpec =
    property("collision_frequency", Quantity::Frequency).non_negative();

impl<F> FieldSet<F> for MaterialKind<F> {
    type With<G> = MaterialKind<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        match self {
            MaterialKind::Pec => Vec::new(),
            MaterialKind::Normal(normal) => normal.fields(),
            MaterialKind::LossyMetal(metal) => metal.fields(),
        }
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> MaterialKind<G> {
        match self {
            MaterialKind::Pec => MaterialKind::Pec,
            MaterialKind::Normal(normal) => MaterialKind::Normal(normal.map(f)),
            MaterialKind::LossyMetal(metal) => MaterialKind::LossyMetal(metal.map(f)),
        }
    }
}

impl<F> FieldSet<F> for NormalMaterial<F> {
    type With<G> = NormalMaterial<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        let mut fields = vec![
            ("epsilon_r".to_owned(), &EPSILON_R, &self.epsilon_r),
            ("mu_r".to_owned(), &MU_R, &self.mu_r),
            ("sigma".to_owned(), &SIGMA, &self.sigma),
            ("sigma_m".to_owned(), &SIGMA_M, &self.sigma_m),
        ];
        for (list, terms) in [
            ("electric_dispersion", &self.electric_dispersion),
            ("magnetic_dispersion", &self.magnetic_dispersion),
        ] {
            for (index, term) in terms.iter().enumerate() {
                fields.extend(
                    term.fields().into_iter().map(|(name, spec, field)| {
                        (format!("{list}[{index}].{name}"), spec, field)
                    }),
                );
            }
        }
        for (group, loss_tangent) in [
            ("loss_tangent", &self.loss_tangent),
            ("magnetic_loss_tangent", &self.magnetic_loss_tangent),
        ] {
            if let Some(loss_tangent) = loss_tangent {
                fields.extend(
                    loss_tangent
                        .fields()
                        .into_iter()
                        .map(|(name, spec, field)| (format!("{group}.{name}"), spec, field)),
                );
            }
        }
        if let Some(nonlinear) = &self.nonlinear {
            for (name, spec, value) in [
                ("chi2", &CHI2, &nonlinear.chi2),
                ("chi3", &CHI3, &nonlinear.chi3),
            ] {
                if let Some(value) = value {
                    fields.push((format!("nonlinear.{name}"), spec, value));
                }
            }
        }
        if let Some(ferrite) = &self.ferrite {
            for (name, spec, value) in [
                ("bias.x", &BIAS, &ferrite.bias.x),
                ("bias.y", &BIAS, &ferrite.bias.y),
                ("bias.z", &BIAS, &ferrite.bias.z),
                (
                    "larmor_frequency",
                    &LARMOR_FREQUENCY,
                    &ferrite.larmor_frequency,
                ),
                (
                    "magnetization_frequency",
                    &MAGNETIZATION_FREQUENCY,
                    &ferrite.magnetization_frequency,
                ),
            ] {
                fields.push((format!("ferrite.{name}"), spec, value));
            }
            if let Some(damping) = &ferrite.damping {
                fields.push(("ferrite.damping".to_owned(), &GILBERT_DAMPING, damping));
            }
        }
        if let Some(anisotropy) = &self.anisotropy {
            for (axis, values) in [
                ("x", &anisotropy.x),
                ("y", &anisotropy.y),
                ("z", &anisotropy.z),
            ] {
                for (name, spec, value) in [
                    ("epsilon_r", &EPSILON_R, &values.epsilon_r),
                    ("mu_r", &MU_R, &values.mu_r),
                    ("sigma", &SIGMA, &values.sigma),
                    ("sigma_m", &SIGMA_M, &values.sigma_m),
                ] {
                    if let Some(value) = value {
                        fields.push((format!("anisotropy.{axis}.{name}"), spec, value));
                    }
                }
            }
        }
        fields
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> NormalMaterial<G> {
        NormalMaterial {
            epsilon_r: f(&EPSILON_R, self.epsilon_r),
            mu_r: f(&MU_R, self.mu_r),
            sigma: f(&SIGMA, self.sigma),
            sigma_m: f(&SIGMA_M, self.sigma_m),
            electric_dispersion: self
                .electric_dispersion
                .into_iter()
                .map(|term| term.map(f))
                .collect(),
            magnetic_dispersion: self
                .magnetic_dispersion
                .into_iter()
                .map(|term| term.map(f))
                .collect(),
            loss_tangent: self.loss_tangent.map(|loss_tangent| loss_tangent.map(f)),
            magnetic_loss_tangent: self
                .magnetic_loss_tangent
                .map(|loss_tangent| loss_tangent.map(f)),
            dispersion_table: self.dispersion_table,
            magnetic_dispersion_table: self.magnetic_dispersion_table,
            nonlinear: self.nonlinear.map(|nonlinear| Nonlinear {
                chi2: nonlinear.chi2.map(|value| f(&CHI2, value)),
                chi3: nonlinear.chi3.map(|value| f(&CHI3, value)),
            }),
            ferrite: self.ferrite.map(|ferrite| Ferrite {
                bias: BiasDirection {
                    x: f(&BIAS, ferrite.bias.x),
                    y: f(&BIAS, ferrite.bias.y),
                    z: f(&BIAS, ferrite.bias.z),
                },
                larmor_frequency: f(&LARMOR_FREQUENCY, ferrite.larmor_frequency),
                magnetization_frequency: f(
                    &MAGNETIZATION_FREQUENCY,
                    ferrite.magnetization_frequency,
                ),
                damping: ferrite.damping.map(|value| f(&GILBERT_DAMPING, value)),
            }),
            anisotropy: self.anisotropy.map(|anisotropy| {
                let mut axis = |values: AxisProperties<F>| AxisProperties {
                    epsilon_r: values.epsilon_r.map(|value| f(&EPSILON_R, value)),
                    mu_r: values.mu_r.map(|value| f(&MU_R, value)),
                    sigma: values.sigma.map(|value| f(&SIGMA, value)),
                    sigma_m: values.sigma_m.map(|value| f(&SIGMA_M, value)),
                };
                Anisotropy {
                    x: axis(anisotropy.x),
                    y: axis(anisotropy.y),
                    z: axis(anisotropy.z),
                }
            }),
        }
    }
}

impl<F> FieldSet<F> for DispersionTerm<F> {
    type With<G> = DispersionTerm<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        let fields: Vec<(&'static FieldSpec, &F)> = match self {
            DispersionTerm::Debye {
                delta,
                relaxation_time,
            } => vec![(&DELTA, delta), (&RELAXATION_TIME, relaxation_time)],
            DispersionTerm::Lorentz {
                delta,
                resonance_frequency,
                damping,
            } => vec![
                (&DELTA, delta),
                (&RESONANCE_FREQUENCY, resonance_frequency),
                (&DAMPING, damping),
            ],
            DispersionTerm::Drude {
                plasma_frequency,
                collision_frequency,
            } => vec![
                (&PLASMA_FREQUENCY, plasma_frequency),
                (&COLLISION_FREQUENCY, collision_frequency),
            ],
        };
        fields
            .into_iter()
            .map(|(spec, field)| (spec.name.to_owned(), spec, field))
            .collect()
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> DispersionTerm<G> {
        match self {
            DispersionTerm::Debye {
                delta,
                relaxation_time,
            } => DispersionTerm::Debye {
                delta: f(&DELTA, delta),
                relaxation_time: f(&RELAXATION_TIME, relaxation_time),
            },
            DispersionTerm::Lorentz {
                delta,
                resonance_frequency,
                damping,
            } => DispersionTerm::Lorentz {
                delta: f(&DELTA, delta),
                resonance_frequency: f(&RESONANCE_FREQUENCY, resonance_frequency),
                damping: f(&DAMPING, damping),
            },
            DispersionTerm::Drude {
                plasma_frequency,
                collision_frequency,
            } => DispersionTerm::Drude {
                plasma_frequency: f(&PLASMA_FREQUENCY, plasma_frequency),
                collision_frequency: f(&COLLISION_FREQUENCY, collision_frequency),
            },
        }
    }
}

/// A new material.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialInput {
    pub name: String,
    /// Picked from a palette when absent.
    #[serde(default)]
    pub preview_color: Option<PreviewColorInput>,
    pub kind: MaterialKind<String>,
}

/// Changes to a material; absent fields are kept. Built-in materials accept
/// only `name` and `preview_color`.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MaterialPatch {
    pub name: Option<String>,
    pub preview_color: Option<PreviewColorInput>,
    pub kind: Option<MaterialKind<String>>,
}

/// A material as clients see it, with its fields in project units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialInfo {
    pub id: MaterialId,
    pub name: String,
    pub preview_color: PreviewColor<ExprInfo>,
    /// The preview color as drawn where it is not sampled: varying channels
    /// at their preview values.
    pub rgba: Rgba,
    /// Set for Vacuum and PEC, which cannot be deleted or changed in kind.
    pub builtin: Option<BuiltinMaterial>,
    pub kind: MaterialKind<ExprInfo>,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Material {
    name: String,
    preview_color: PreviewColor<ExprField>,
    builtin: Option<BuiltinMaterial>,
    kind: MaterialKind<ExprField>,
}

impl Entity for Material {
    const KIND: &'static str = "material";

    fn name(&self) -> &str {
        &self.name
    }
}

impl Material {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn builtin(&self) -> Option<BuiltinMaterial> {
        self.builtin
    }

    pub fn kind(&self) -> &MaterialKind<ExprField> {
        &self.kind
    }

    pub fn preview_color(&self) -> &PreviewColor<ExprField> {
        &self.preview_color
    }

    /// `colors` is the engine colors evaluate in, see
    /// [`Materials::color_engine`].
    fn info(&self, id: MaterialId, engine: &Engine, colors: &Engine) -> MaterialInfo {
        // Shown as written, valued as substituted.
        let preview_color = self.preview_color.clone().map(&mut |spec, field| {
            let mut info = field.info(spec, colors);
            info.expression = field.source(engine).to_owned();
            info
        });
        MaterialInfo {
            id,
            name: self.name.clone(),
            preview_color,
            rgba: field_values(&self.preview_color.color, colors, angle_si).preview(),
            builtin: self.builtin,
            kind: field_infos(&self.kind, engine),
        }
    }
}

/// The variables a preview color may use for its material's own bulk
/// properties, each standing for the property's expression in project units.
pub const PROPERTY_VARIABLES: [&str; 4] = ["$eps_r", "$mu_r", "$sigma", "$sigma_m"];

/// The source of the property `name` stands for, in parentheses; `None` for
/// a material without it.
fn property_source(kind: &MaterialKind<ExprField>, name: &str, engine: &Engine) -> Option<String> {
    let field = match (kind, name) {
        (MaterialKind::Normal(normal), "$eps_r") => normal.epsilon_r,
        (MaterialKind::Normal(normal), "$mu_r") => normal.mu_r,
        (MaterialKind::Normal(normal), "$sigma") => normal.sigma,
        (MaterialKind::Normal(normal), "$sigma_m") => normal.sigma_m,
        (MaterialKind::LossyMetal(metal), "$mu_r") => metal.mu_r,
        (MaterialKind::LossyMetal(metal), "$sigma") => metal.sigma,
        _ => return None,
    };
    Some(format!("({})", field.source(engine)))
}

/// `source` with each property variable replaced by what `property` gives
/// for it; `None` when it uses none. A variable `property` has nothing for
/// stays, and fails to evaluate.
fn substitute_properties(
    source: &str,
    property: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    let mut used = false;
    while let Some(start) = rest.find('$') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let end = after
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(after.len());
        let name = &rest[start..start + 1 + end];
        match PROPERTY_VARIABLES
            .contains(&name)
            .then(|| property(name))
            .flatten()
        {
            Some(replacement) => {
                out.push_str(&replacement);
                used = true;
            }
            None => out.push_str(name),
        }
        rest = &after[end..];
    }
    out.push_str(rest);
    used.then_some(out)
}

/// SI factors for color channels, which are dimensionless but for hue, an
/// angle; no other unit of the project matters to them.
fn angle_si(quantity: Quantity) -> crate::Real {
    match quantity {
        Quantity::Angle => std::f64::consts::PI / 180.0,
        _ => 1.0,
    }
}

/// The material library. Ids are stable; names are unique.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Materials {
    pub(crate) items: Collection<MaterialId, Material>,
}

#[cfg(feature = "openapi")]
crate::data::collection::collection_schema!(Materials, Material);

impl Materials {
    /// A library with the built-in Vacuum (id 0) and PEC (id 1).
    pub fn with_builtins(engine: &mut Engine) -> (Self, ChangeSet) {
        let vacuum = MaterialKind::Normal(NormalMaterial {
            epsilon_r: "1".to_owned(),
            mu_r: "1".to_owned(),
            sigma: "0".to_owned(),
            sigma_m: "0".to_owned(),
            electric_dispersion: Vec::new(),
            magnetic_dispersion: Vec::new(),
            loss_tangent: None,
            magnetic_loss_tangent: None,
            dispersion_table: None,
            magnetic_dispersion_table: None,
            anisotropy: None,
            nonlinear: None,
            ferrite: None,
        });
        let mut materials = Self::default();
        let mut changes = ChangeSet::default();
        for (name, color, builtin, kind) in [
            (
                "Vacuum",
                ColorInput::rgba(0xd0, 0xe4, 0xf7, 0x40),
                BuiltinMaterial::Vacuum,
                vacuum,
            ),
            (
                "PEC",
                ColorInput::rgb(0xa0, 0xa0, 0xa8),
                BuiltinMaterial::Pec,
                MaterialKind::Pec,
            ),
        ] {
            let (kind, created) = create_fields(kind, engine).expect("constant built-ins");
            changes.merge(created);
            let input = PreviewColorInput::from(color);
            let (preview_color, created) =
                create_fields(PreviewColor::from(input), engine).expect("constant colors");
            changes.merge(created);
            materials.items.push(Material {
                name: name.to_owned(),
                preview_color,
                builtin: Some(builtin),
                kind,
            });
        }
        (materials, changes)
    }

    pub fn get(&self, id: MaterialId) -> Option<&Material> {
        self.items.get(id)
    }

    pub fn contains(&self, id: MaterialId) -> bool {
        self.items.contains(id)
    }

    /// Every material, in id order.
    pub fn iter(&self) -> impl Iterator<Item = (MaterialId, &Material)> {
        self.items.iter()
    }

    pub fn find_builtin(&self, builtin: BuiltinMaterial) -> Option<MaterialId> {
        self.iter()
            .find(|(_, material)| material.builtin == Some(builtin))
            .map(|(id, _)| id)
    }

    /// All materials, in id order.
    pub fn infos(&self, engine: &Engine) -> Vec<MaterialInfo> {
        let colors = self.color_engine(engine);
        self.iter()
            .map(|(id, material)| material.info(id, engine, &colors))
            .collect()
    }

    pub fn info(&self, id: MaterialId, engine: &Engine) -> Option<MaterialInfo> {
        let colors = self.color_engine(engine);
        Some(self.get(id)?.info(id, engine, &colors))
    }

    /// The engine preview colors are evaluated in: `engine` itself, or,
    /// when a color uses a [property variable](PROPERTY_VARIABLES), a copy
    /// with each such channel's source substituted.
    pub fn color_engine<'a>(&self, engine: &'a Engine) -> Cow<'a, Engine> {
        let mut substituted = Vec::new();
        for (_, material) in self.iter() {
            for (_, _, field) in material.preview_color.fields() {
                let property = |name: &str| property_source(&material.kind, name, engine);
                if let Some(source) = substitute_properties(field.source(engine), property) {
                    substituted.push((field.expression_id(), source));
                }
            }
        }
        if substituted.is_empty() {
            return Cow::Borrowed(engine);
        }
        let mut copy = engine.clone();
        for (id, source) in substituted {
            copy.set_expression(id, source)
                .expect("color expression disappeared");
        }
        copy.evaluate_pending();
        Cow::Owned(copy)
    }

    pub fn create(
        &mut self,
        input: MaterialInput,
        engine: &mut Engine,
    ) -> Result<(MaterialId, ChangeSet), ProjectError> {
        let name = self.items.check_name(&input.name, None)?;
        let color = PreviewColor::from(
            input
                .preview_color
                .unwrap_or_else(|| ColorInput::for_new(self.items.iter().count()).into()),
        );
        check_fields(&color)?;
        let (kind, mut changes) = create_fields(input.kind, engine)?;
        let (preview_color, created) = create_fields(color, engine)?;
        changes.merge(created);
        let id = self.items.push(Material {
            name,
            preview_color,
            builtin: None,
            kind,
        });
        Ok((id, changes))
    }

    /// Applies a patch, all of it or nothing.
    pub fn update(
        &mut self,
        id: MaterialId,
        patch: MaterialPatch,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        let material = self.get(id).ok_or(ProjectError::MaterialNotFound(id))?;
        if material.builtin.is_some() && patch.kind.is_some() {
            return Err(ProjectError::Builtin {
                entity: format!("material '{}'", material.name),
                action: "changed in kind",
            });
        }
        let name = patch
            .name
            .map(|name| self.items.check_name(&name, Some(id)))
            .transpose()?;
        if let Some(kind) = &patch.kind {
            check_fields(kind)?;
        }
        let color = patch.preview_color.map(PreviewColor::from);
        if let Some(color) = &color {
            check_fields(color)?;
        }

        let material = self.items.get_mut(id).expect("checked");
        if let Some(name) = name {
            material.name = name;
        }
        let mut changes = ChangeSet::default();
        if let Some(color) = color {
            changes.merge(replace_fields(&mut material.preview_color, color, engine)?);
        }
        if let Some(kind) = patch.kind {
            changes.merge(replace_fields(&mut material.kind, kind, engine)?);
        }
        Ok(changes)
    }

    /// Deletes a material. The caller checks that nothing uses it.
    pub fn delete(
        &mut self,
        id: MaterialId,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        let material = self.get(id).ok_or(ProjectError::MaterialNotFound(id))?;
        if material.builtin.is_some() {
            return Err(ProjectError::Builtin {
                entity: format!("material '{}'", material.name),
                action: "deleted",
            });
        }
        let material = self.items.remove(id).expect("checked");
        let mut changes = delete_fields(&material.kind, engine);
        changes.merge(delete_fields(&material.preview_color, engine));
        Ok(changes)
    }

    pub(crate) fn expression_ids(&self) -> impl Iterator<Item = ExpressionId> + '_ {
        self.iter().flat_map(|(_, material)| {
            field_ids(&material.kind)
                .into_iter()
                .chain(field_ids(&material.preview_color))
        })
    }

    /// Each expression with the material that owns it: `material 'name'`.
    pub(crate) fn expression_owners(&self) -> impl Iterator<Item = (ExpressionId, String)> + '_ {
        self.iter().flat_map(|(_, material)| {
            let owner = format!("material '{}'", material.name);
            field_ids(&material.kind)
                .into_iter()
                .chain(field_ids(&material.preview_color))
                .map(move |id| (id, owner.clone()))
        })
    }

    /// Every field with its spec.
    pub(crate) fn field_specs(&self) -> impl Iterator<Item = (ExprField, &'static FieldSpec)> + '_ {
        self.iter().flat_map(|(_, material)| {
            field_specs(&material.kind)
                .into_iter()
                .chain(field_specs(&material.preview_color))
        })
    }

    /// Checks a loaded library: valid unique names and both built-ins, once,
    /// with their kinds.
    pub(crate) fn validate(&self) -> Result<(), String> {
        self.items.validate_names()?;

        for builtin in [BuiltinMaterial::Vacuum, BuiltinMaterial::Pec] {
            let mut found = self
                .iter()
                .filter(|(_, material)| material.builtin == Some(builtin));
            let Some((_, material)) = found.next() else {
                return Err(format!("built-in material {builtin:?} is missing"));
            };
            if found.next().is_some() {
                return Err(format!("built-in material {builtin:?} appears twice"));
            }
            let kind_matches = matches!(
                (builtin, &material.kind),
                (BuiltinMaterial::Vacuum, MaterialKind::Normal(_))
                    | (BuiltinMaterial::Pec, MaterialKind::Pec)
            );
            if !kind_matches {
                return Err(format!("built-in material {builtin:?} has the wrong kind"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::geometry::Axis;

    #[test]
    fn each_field_sees_its_axis_and_the_bulk_elsewhere() {
        let material: NormalMaterial<String> = serde_json::from_str(
            r#"{ "epsilon_r": "2", "mu_r": "1", "sigma": "0", "sigma_m": "0",
                 "anisotropy": { "x": { "mu_r": "3" }, "y": { "epsilon_r": "5", "sigma": "0.1" } } }"#,
        )
        .unwrap();
        assert!(material.is_anisotropic());
        let along_x = material.along(Axis::X);
        assert_eq!(
            (
                along_x.epsilon_r.as_str(),
                along_x.mu_r.as_str(),
                along_x.sigma.as_str()
            ),
            ("2", "1", "0"),
            "E along x: ε_xx, σ_xx and μ_yy"
        );
        let along_y = material.along(Axis::Y);
        assert_eq!(
            (
                along_y.epsilon_r.as_str(),
                along_y.mu_r.as_str(),
                along_y.sigma.as_str()
            ),
            ("5", "3", "0.1"),
            "E along y: ε_yy, σ_yy and μ_xx"
        );
        let names: Vec<String> = material
            .fields()
            .into_iter()
            .map(|(name, ..)| name)
            .collect();
        assert!(names.contains(&"anisotropy.y.epsilon_r".to_owned()));

        // Unset axes are left out when written back.
        let json = serde_json::to_value(&material).unwrap();
        assert_eq!(json["anisotropy"]["z"], serde_json::json!({}));
        assert!(json["anisotropy"]["x"].get("epsilon_r").is_none());

        let empty: NormalMaterial<String> = serde_json::from_str(
            r#"{ "epsilon_r": "2", "mu_r": "1", "sigma": "0", "sigma_m": "0", "anisotropy": {} }"#,
        )
        .unwrap();
        assert!(!empty.is_anisotropic());
    }
}
