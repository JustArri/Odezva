//! The computational domain: dimension, background material, padding and
//! boundaries.
//!
//! The domain's extent is the objects' bounding box plus padding. In 1D the
//! domain is a segment of the z axis with two faces, z-min and z-max; 2D
//! adds x-min and x-max.

use crate::{
    data::{
        field::{
            ExprField, ExprInfo, FieldSet, FieldSpec, Quantity, check_fields, create_fields,
            field_ids, field_infos, field_specs, replace_fields,
        },
        geometry::Axis,
        material::{BuiltinMaterial, MaterialId, Materials},
        project::ProjectError,
    },
    expressions::{
        ExpressionId,
        engine::{ChangeSet, Engine, ExpressionValue},
    },
};
use serde::{Deserialize, Serialize};

/// The project's dimension, fixed at creation. 3D comes with its shapes.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dimension {
    /// Along z; objects are intervals and fields are transverse.
    #[default]
    One,
    /// The x–z plane; everything is invariant along y.
    Two,
    /// x, y and z.
    Three,
}

/// What happens to fields at a domain face.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Boundary {
    /// Perfect electric conductor: tangential E vanishes.
    Electric,
    /// Perfect magnetic conductor: tangential H vanishes.
    Magnetic,
    /// Absorbing: waves leave the domain.
    Open,
    /// Fields wrap around to the opposite face, which must be periodic too.
    Periodic,
}

/// A face of the domain.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Face {
    XMin,
    XMax,
    YMin,
    YMax,
    ZMin,
    ZMax,
}

impl Face {
    pub fn name(self) -> &'static str {
        match self {
            Face::XMin => "x_min",
            Face::XMax => "x_max",
            Face::YMin => "y_min",
            Face::YMax => "y_max",
            Face::ZMin => "z_min",
            Face::ZMax => "z_max",
        }
    }

    /// The axis the face is normal to.
    pub fn axis(self) -> Axis {
        match self {
            Face::XMin | Face::XMax => Axis::X,
            Face::YMin | Face::YMax => Axis::Y,
            Face::ZMin | Face::ZMax => Axis::Z,
        }
    }

    /// The axes along a 3D face, in cyclic order after its own: y and z
    /// on x faces, z and x on y faces, x and y on z faces.
    pub fn tangents(self) -> [Axis; 2] {
        match self.axis() {
            Axis::X => [Axis::Y, Axis::Z],
            Axis::Y => [Axis::Z, Axis::X],
            Axis::Z => [Axis::X, Axis::Y],
        }
    }

    /// The face at the other end of its axis.
    pub fn opposite(self) -> Face {
        match self {
            Face::XMin => Face::XMax,
            Face::XMax => Face::XMin,
            Face::YMin => Face::YMax,
            Face::YMax => Face::YMin,
            Face::ZMin => Face::ZMax,
            Face::ZMax => Face::ZMin,
        }
    }

    /// Whether the face is at the low end of its axis.
    pub fn is_min(self) -> bool {
        matches!(self, Face::XMin | Face::YMin | Face::ZMin)
    }

    /// The faces of `dimension`, in x, z order, min before max.
    pub fn of(dimension: Dimension) -> &'static [Face] {
        match dimension {
            Dimension::One => &[Face::ZMin, Face::ZMax],
            Dimension::Two => &[Face::XMin, Face::XMax, Face::ZMin, Face::ZMax],
            Dimension::Three => &[
                Face::XMin,
                Face::XMax,
                Face::YMin,
                Face::YMax,
                Face::ZMin,
                Face::ZMax,
            ],
        }
    }
}

impl Boundary {
    /// The boundary's name as the API spells it: `open`.
    pub fn name(self) -> &'static str {
        match self {
            Boundary::Electric => "electric",
            Boundary::Magnetic => "magnetic",
            Boundary::Open => "open",
            Boundary::Periodic => "periodic",
        }
    }
}

/// One value per domain face: z-min and z-max in 1D, x-min and x-max too in
/// 2D, and y-min and y-max as well in 3D. Faces the dimension does not have
/// are absent.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Faces<T> {
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub x_min: Option<T>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub x_max: Option<T>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub y_min: Option<T>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub y_max: Option<T>,
    pub z_min: T,
    pub z_max: T,
}

/// `None`, without the `Default` bound `#[serde(default)]` puts on `T`.
fn none<T>() -> Option<T> {
    None
}

impl<T> Faces<T> {
    /// `value` on both z faces, as 1D domains have.
    pub fn both(value: T) -> Self
    where
        T: Clone,
    {
        Self {
            x_min: None,
            x_max: None,
            y_min: None,
            y_max: None,
            z_min: value.clone(),
            z_max: value,
        }
    }

    /// `value` on every face of `dimension`.
    pub fn all(dimension: Dimension, value: T) -> Self
    where
        T: Clone,
    {
        let x = dimension.has(Axis::X).then(|| value.clone());
        let y = dimension.has(Axis::Y).then(|| value.clone());
        Self {
            x_min: x.clone(),
            x_max: x,
            y_min: y.clone(),
            y_max: y,
            z_min: value.clone(),
            z_max: value,
        }
    }

    /// The face's value, if the faces have it.
    pub fn get(&self, face: Face) -> Option<&T> {
        match face {
            Face::XMin => self.x_min.as_ref(),
            Face::XMax => self.x_max.as_ref(),
            Face::YMin => self.y_min.as_ref(),
            Face::YMax => self.y_max.as_ref(),
            Face::ZMin => Some(&self.z_min),
            Face::ZMax => Some(&self.z_max),
        }
    }

    pub fn get_mut(&mut self, face: Face) -> Option<&mut T> {
        match face {
            Face::XMin => self.x_min.as_mut(),
            Face::XMax => self.x_max.as_mut(),
            Face::YMin => self.y_min.as_mut(),
            Face::YMax => self.y_max.as_mut(),
            Face::ZMin => Some(&mut self.z_min),
            Face::ZMax => Some(&mut self.z_max),
        }
    }

    /// The faces given, with their values.
    pub fn iter(&self) -> impl Iterator<Item = (Face, &T)> {
        [
            (Face::XMin, self.x_min.as_ref()),
            (Face::XMax, self.x_max.as_ref()),
            (Face::YMin, self.y_min.as_ref()),
            (Face::YMax, self.y_max.as_ref()),
            (Face::ZMin, Some(&self.z_min)),
            (Face::ZMax, Some(&self.z_max)),
        ]
        .into_iter()
        .filter_map(|(face, value)| Some((face, value?)))
    }

    /// Checks that exactly the faces of `dimension` are given; the error
    /// says what is wrong, for `what` ("padding").
    pub fn check_faces(&self, dimension: Dimension, what: &str) -> Result<(), String> {
        for (axis, low, high) in [
            (Axis::X, &self.x_min, &self.x_max),
            (Axis::Y, &self.y_min, &self.y_max),
        ] {
            let name = axis.name();
            match (dimension.has(axis), low.is_some() && high.is_some()) {
                (true, false) => return Err(format!("{what} needs {name}_min and {name}_max")),
                (false, _) if low.is_some() || high.is_some() => {
                    return Err(format!(
                        "{what} gives {name} faces, which {} projects do not have",
                        dimension.label()
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    }
}

pub static PADDING_X_MIN: FieldSpec = FieldSpec::constant("x_min", Quantity::Length).non_negative();
pub static PADDING_X_MAX: FieldSpec = FieldSpec::constant("x_max", Quantity::Length).non_negative();
pub static PADDING_Y_MIN: FieldSpec = FieldSpec::constant("y_min", Quantity::Length).non_negative();
pub static PADDING_Y_MAX: FieldSpec = FieldSpec::constant("y_max", Quantity::Length).non_negative();
pub static PADDING_Z_MIN: FieldSpec = FieldSpec::constant("z_min", Quantity::Length).non_negative();
pub static PADDING_Z_MAX: FieldSpec = FieldSpec::constant("z_max", Quantity::Length).non_negative();

/// Padding: lengths added around the objects, one per face.
impl<F> FieldSet<F> for Faces<F> {
    type With<G> = Faces<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        [
            (&PADDING_X_MIN, self.x_min.as_ref()),
            (&PADDING_X_MAX, self.x_max.as_ref()),
            (&PADDING_Y_MIN, self.y_min.as_ref()),
            (&PADDING_Y_MAX, self.y_max.as_ref()),
            (&PADDING_Z_MIN, Some(&self.z_min)),
            (&PADDING_Z_MAX, Some(&self.z_max)),
        ]
        .into_iter()
        .filter_map(|(spec, value)| Some((spec.name.to_owned(), spec, value?)))
        .collect()
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> Faces<G> {
        Faces {
            x_min: self.x_min.map(|value| f(&PADDING_X_MIN, value)),
            x_max: self.x_max.map(|value| f(&PADDING_X_MAX, value)),
            y_min: self.y_min.map(|value| f(&PADDING_Y_MIN, value)),
            y_max: self.y_max.map(|value| f(&PADDING_Y_MAX, value)),
            z_min: f(&PADDING_Z_MIN, self.z_min),
            z_max: f(&PADDING_Z_MAX, self.z_max),
        }
    }
}

/// Changes to the domain; absent fields are kept. The dimension cannot
/// change.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DomainPatch {
    pub background: Option<MaterialId>,
    /// Lengths in the project's unit; constant and not negative. `auto`
    /// pads a face by [`auto_padding`]: an eighth of the wavelength in
    /// vacuum at the middle of the frequencies of interest.
    pub padding: Option<Faces<String>>,
    pub boundaries: Option<Faces<Boundary>>,
}

/// What a face's padding reads as when it is automatic.
pub const AUTO: &str = "auto";

/// An automatic padding, m: an eighth of the wavelength in vacuum at the
/// middle of `band` (Hz), as CST's open (add space) boundary adds.
pub fn auto_padding(band: crate::data::units::Interval<f64>) -> f64 {
    const C_0: f64 = 299_792_458.0;
    C_0 / (8.0 * (band.start + band.end) / 2.0)
}

/// The domain as clients see it, with padding in project units; an
/// automatic face's expression reads `auto`, its value the length it
/// comes to.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DomainInfo {
    pub dimension: Dimension,
    pub background: MaterialId,
    pub padding: Faces<ExprInfo>,
    pub boundaries: Faces<Boundary>,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Domain {
    dimension: Dimension,
    background: MaterialId,
    padding: Faces<ExprField>,
    /// The faces padded automatically; their padding fields hold 0.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    auto_padding: Vec<Face>,
    boundaries: Faces<Boundary>,
}

impl Domain {
    /// A domain with the Vacuum background and open boundaries, each face
    /// padded automatically.
    pub fn new(
        dimension: Dimension,
        materials: &Materials,
        engine: &mut Engine,
    ) -> (Self, ChangeSet) {
        let background = materials
            .find_builtin(BuiltinMaterial::Vacuum)
            .expect("projects have Vacuum");
        let (padding, changes) =
            create_fields(Faces::all(dimension, "0".to_owned()), engine).expect("constant padding");
        (
            Self {
                dimension,
                background,
                auto_padding: padding.iter().map(|(face, _)| face).collect(),
                padding,
                boundaries: Faces::all(dimension, Boundary::Open),
            },
            changes,
        )
    }

    pub fn dimension(&self) -> Dimension {
        self.dimension
    }

    pub fn background(&self) -> MaterialId {
        self.background
    }

    pub fn padding(&self) -> &Faces<ExprField> {
        &self.padding
    }

    /// The faces padded automatically.
    pub fn auto_padding(&self) -> &[Face] {
        &self.auto_padding
    }

    pub fn boundaries(&self) -> Faces<Boundary> {
        self.boundaries
    }

    /// `auto`: what an automatic face's padding comes to, in project units.
    pub fn info(&self, engine: &Engine, auto: ExpressionValue) -> DomainInfo {
        let mut padding = field_infos(&self.padding, engine);
        for &face in &self.auto_padding {
            if let Some(info) = padding.get_mut(face) {
                *info = ExprInfo {
                    expression: AUTO.to_owned(),
                    value: auto.clone(),
                };
            }
        }
        DomainInfo {
            dimension: self.dimension,
            background: self.background,
            padding,
            boundaries: self.boundaries,
        }
    }

    /// Applies a patch, all of it or nothing.
    pub fn update(
        &mut self,
        patch: DomainPatch,
        materials: &Materials,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        if let Some(background) = patch.background
            && !materials.contains(background)
        {
            return Err(ProjectError::UnknownMaterial(background));
        }
        if let Some(padding) = &patch.padding {
            padding
                .check_faces(self.dimension, "padding")
                .map_err(ProjectError::DimensionMismatch)?;
        }
        if let Some(boundaries) = &patch.boundaries {
            boundaries
                .check_faces(self.dimension, "boundaries")
                .map_err(ProjectError::DimensionMismatch)?;
        }
        // An automatic face keeps 0 in its field.
        let mut auto = self.auto_padding.clone();
        let padding = patch.padding.map(|padding| {
            auto.clear();
            let mut faces = Vec::new();
            let padding = padding.map(&mut |spec, source: String| {
                if source.trim() == AUTO {
                    faces.push(spec.name);
                    "0".to_owned()
                } else {
                    source
                }
            });
            for (face, _) in padding.iter() {
                if faces.contains(&face.name()) {
                    auto.push(face);
                }
            }
            padding
        });
        if let Some(padding) = &padding {
            check_fields(padding).map_err(|error| {
                let path = format!("padding.{}", error.field);
                error.at(path)
            })?;
        }

        if let Some(background) = patch.background {
            self.background = background;
        }
        if let Some(boundaries) = patch.boundaries {
            self.boundaries = boundaries;
        }
        let changes = match padding {
            Some(padding) => replace_fields(&mut self.padding, padding, engine)?,
            None => ChangeSet::default(),
        };
        self.auto_padding = auto;
        Ok(changes)
    }

    pub(crate) fn expression_ids(&self) -> Vec<ExpressionId> {
        field_ids(&self.padding)
    }

    /// Checks a loaded domain: its faces are those of its dimension.
    pub(crate) fn validate(&self) -> Result<(), String> {
        self.padding.check_faces(self.dimension, "padding")?;
        if let Some(face) = self
            .auto_padding
            .iter()
            .find(|&&face| self.padding.get(face).is_none())
        {
            return Err(format!(
                "auto_padding names {}, which the domain does not have",
                face.name()
            ));
        }
        self.boundaries.check_faces(self.dimension, "boundaries")
    }

    /// Every field with its spec.
    pub(crate) fn field_specs(&self) -> Vec<(ExprField, &'static FieldSpec)> {
        field_specs(&self.padding)
    }
}
