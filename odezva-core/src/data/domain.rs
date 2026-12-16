//! The computational domain: dimension, background material, padding and
//! boundaries.
//!
//! The domain's extent is the objects' bounding box plus padding. In 1D the
//! domain is a segment of the z axis with two faces, z-min and z-max.

use crate::{
    data::{
        field::{
            ExprField, ExprInfo, FieldSet, FieldSpec, Quantity, check_fields, create_fields,
            field_ids, field_infos, field_specs, replace_fields,
        },
        material::{BuiltinMaterial, MaterialId, Materials},
        project::ProjectError,
    },
    expressions::{
        ExpressionId,
        engine::{ChangeSet, Engine},
    },
};
use serde::{Deserialize, Serialize};

/// The project's dimension, fixed at creation. 2D and 3D come with their
/// shapes.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dimension {
    /// Along z; objects are intervals and fields are transverse.
    #[default]
    One,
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
    ZMin,
    ZMax,
}

impl Face {
    pub fn name(self) -> &'static str {
        match self {
            Face::ZMin => "z_min",
            Face::ZMax => "z_max",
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

/// One value per domain face. 1D domains have the faces z-min and z-max.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Faces<T> {
    pub z_min: T,
    pub z_max: T,
}

impl<T> Faces<T> {
    pub fn both(value: T) -> Self
    where
        T: Clone,
    {
        Self {
            z_min: value.clone(),
            z_max: value,
        }
    }

    pub fn get(&self, face: Face) -> &T {
        match face {
            Face::ZMin => &self.z_min,
            Face::ZMax => &self.z_max,
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&'static str, &T)> {
        [("z_min", &self.z_min), ("z_max", &self.z_max)].into_iter()
    }
}

pub static PADDING_Z_MIN: FieldSpec = FieldSpec::constant("z_min", Quantity::Length).non_negative();
pub static PADDING_Z_MAX: FieldSpec = FieldSpec::constant("z_max", Quantity::Length).non_negative();

/// Padding: lengths added around the objects, one per face.
impl<F> FieldSet<F> for Faces<F> {
    type With<G> = Faces<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        vec![
            ("z_min".to_owned(), &PADDING_Z_MIN, &self.z_min),
            ("z_max".to_owned(), &PADDING_Z_MAX, &self.z_max),
        ]
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> Faces<G> {
        Faces {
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
    /// Lengths in the project's unit; constant and not negative.
    pub padding: Option<Faces<String>>,
    pub boundaries: Option<Faces<Boundary>>,
}

/// The domain as clients see it, with padding in project units.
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
    boundaries: Faces<Boundary>,
}

impl Domain {
    /// A domain with the Vacuum background, no padding and open boundaries.
    pub fn new(
        dimension: Dimension,
        materials: &Materials,
        engine: &mut Engine,
    ) -> (Self, ChangeSet) {
        let background = materials
            .find_builtin(BuiltinMaterial::Vacuum)
            .expect("projects have Vacuum");
        let (padding, changes) =
            create_fields(Faces::both("0".to_owned()), engine).expect("constant padding");
        (
            Self {
                dimension,
                background,
                padding,
                boundaries: Faces::both(Boundary::Open),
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

    pub fn boundaries(&self) -> Faces<Boundary> {
        self.boundaries
    }

    pub fn info(&self, engine: &Engine) -> DomainInfo {
        DomainInfo {
            dimension: self.dimension,
            background: self.background,
            padding: field_infos(&self.padding, engine),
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
        Ok(match patch.padding {
            Some(padding) => replace_fields(&mut self.padding, padding, engine)?,
            None => ChangeSet::default(),
        })
    }

    pub(crate) fn expression_ids(&self) -> Vec<ExpressionId> {
        field_ids(&self.padding)
    }

    /// Every field with its spec.
    pub(crate) fn field_specs(&self) -> Vec<(ExprField, &'static FieldSpec)> {
        field_specs(&self.padding)
    }
}
