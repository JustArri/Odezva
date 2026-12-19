//! Axes, points and boxes: the geometry every dimension shares.
//!
//! A project uses the axes of its dimension: z in 1D, x and z in 2D, all
//! three in 3D. Points and boxes give exactly those coordinates, so 1D is
//! the special case of 3D rather than a model of its own (see
//! `book/src/design/project-model.md`, "Dimensions").

use crate::{
    Real,
    data::{
        domain::Dimension,
        field::{FieldSet, FieldSpec, Quantity},
        node::NodeRef,
        units::Interval,
    },
};
use serde::{Deserialize, Serialize};

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    pub const ALL: [Axis; 3] = [Axis::X, Axis::Y, Axis::Z];

    pub fn name(self) -> &'static str {
        match self {
            Axis::X => "x",
            Axis::Y => "y",
            Axis::Z => "z",
        }
    }

    /// 0 for x, 1 for y, 2 for z.
    pub fn index(self) -> usize {
        self as usize
    }

    /// The application variable of the coordinate: `$x`.
    pub fn variable(self) -> &'static str {
        match self {
            Axis::X => "$x",
            Axis::Y => "$y",
            Axis::Z => "$z",
        }
    }
}

impl Dimension {
    /// The axes a project of this dimension uses, in x, y, z order.
    pub fn axes(self) -> &'static [Axis] {
        match self {
            Dimension::One => &[Axis::Z],
            Dimension::Two => &[Axis::X, Axis::Z],
            Dimension::Three => &Axis::ALL,
        }
    }

    pub fn has(self, axis: Axis) -> bool {
        self.axes().contains(&axis)
    }

    pub fn label(self) -> &'static str {
        match self {
            Dimension::One => "1D",
            Dimension::Two => "2D",
            Dimension::Three => "3D",
        }
    }
}

/// A point, with a coordinate for each axis of the project's dimension and
/// none for the others. `F` is the field type: length sources in requests,
/// fields in saved projects, values in the model.
///
/// With an `anchor`, the point sits on the geometry: its coordinates are
/// offsets from the anchor in the anchored node's frame, and absent ones
/// are 0. The model gives every point placed, without anchors.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point<F> {
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub x: Option<F>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub y: Option<F>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub z: Option<F>,
}

/// `None`, without the `Default` bound `#[serde(default)]` puts on `F`.
fn none<T>() -> Option<T> {
    None
}

/// Where on the geometry a point sits: a node's origin, or a feature of
/// an object's shape named by `at` (a face's center, an edge's middle, a
/// corner), all moved by the node's transform and those of the nodes
/// above it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anchor {
    /// The node, by id or path; stored by id.
    pub node: NodeRef,
    /// A feature of the object's shape: `x_max`, `x_max·z_max`,
    /// `side 2`, `center`, …; absent, the node's origin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
}

pub static X: FieldSpec = FieldSpec::constant("x", Quantity::Length).per_copy();
pub static Y: FieldSpec = FieldSpec::constant("y", Quantity::Length).per_copy();
pub static Z: FieldSpec = FieldSpec::constant("z", Quantity::Length).per_copy();

impl<F> Point<F> {
    /// A point with the given coordinates and no anchor.
    pub fn new(x: Option<F>, y: Option<F>, z: Option<F>) -> Self {
        Self {
            anchor: None,
            x,
            y,
            z,
        }
    }

    /// A point on the z axis, as 1D projects use.
    pub fn z(z: F) -> Self {
        Self {
            anchor: None,
            x: None,
            y: None,
            z: Some(z),
        }
    }

    /// A point in the x–z plane, as 2D projects use.
    pub fn xz(x: F, z: F) -> Self {
        Self {
            anchor: None,
            x: Some(x),
            y: None,
            z: Some(z),
        }
    }

    pub fn get(&self, axis: Axis) -> Option<&F> {
        match axis {
            Axis::X => self.x.as_ref(),
            Axis::Y => self.y.as_ref(),
            Axis::Z => self.z.as_ref(),
        }
    }

    /// Checks that the point gives exactly the axes of `dimension`, or
    /// some of them when anchored; the error says what is wrong, for `what`
    /// ("min").
    pub fn check_axes(&self, dimension: Dimension, what: &str) -> Result<(), String> {
        for axis in Axis::ALL {
            match (dimension.has(axis), self.get(axis).is_some()) {
                (true, false) if self.anchor.is_none() => {
                    return Err(format!("{what} needs {}", axis.name()));
                }
                (false, true) => {
                    return Err(format!(
                        "{what} gives {}, which {} projects do not have",
                        axis.name(),
                        dimension.label()
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// [`Self::check_axes`] for a point that takes no anchor, as a shape's
    /// or a transform's.
    pub fn check_plain_axes(&self, dimension: Dimension, what: &str) -> Result<(), String> {
        if self.anchor.is_some() {
            return Err(format!(
                "{what} takes no anchor: anchors place elements, excitations and outputs"
            ));
        }
        self.check_axes(dimension, what)
    }

    /// The point's fields, each path prefixed with `prefix` ("min.").
    pub(crate) fn prefixed_fields(&self, prefix: &str) -> Vec<(String, &'static FieldSpec, &F)> {
        [(&X, &self.x), (&Y, &self.y), (&Z, &self.z)]
            .into_iter()
            .filter_map(|(spec, value)| {
                value
                    .as_ref()
                    .map(|value| (format!("{prefix}{}", spec.name), spec, value))
            })
            .collect()
    }
}

impl<F: Clone> Point<&F> {
    /// The point with its fields cloned.
    pub fn cloned(&self) -> Point<F> {
        Point {
            anchor: self.anchor.clone(),
            x: self.x.cloned(),
            y: self.y.cloned(),
            z: self.z.cloned(),
        }
    }
}

impl<F> FieldSet<F> for Point<F> {
    type With<G> = Point<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        self.prefixed_fields("")
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> Point<G> {
        Point {
            anchor: self.anchor,
            x: self.x.map(|value| f(&X, value)),
            y: self.y.map(|value| f(&Y, value)),
            z: self.z.map(|value| f(&Z, value)),
        }
    }
}

/// An axis-aligned box from `min` to `max`, edges included, such as the part
/// of the domain a monitor records. Flat along an axis (`min` equal to
/// `max`), it is a plane, a line or a point.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Region<F> {
    pub min: Point<F>,
    pub max: Point<F>,
}

impl<F> Region<F> {
    /// Checks that both corners give exactly the axes of `dimension`.
    pub fn check_axes(&self, dimension: Dimension, what: &str) -> Result<(), String> {
        self.min
            .check_axes(dimension, &format!("{what}.min"))
            .and_then(|()| self.max.check_axes(dimension, &format!("{what}.max")))
    }

    /// The region's fields, each path prefixed with `prefix` ("region.").
    pub(crate) fn prefixed_fields(&self, prefix: &str) -> Vec<(String, &'static FieldSpec, &F)> {
        let mut fields = self.min.prefixed_fields(&format!("{prefix}min."));
        fields.extend(self.max.prefixed_fields(&format!("{prefix}max.")));
        fields
    }

    pub(crate) fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> Region<G> {
        Region {
            min: self.min.map(f),
            max: self.max.map(f),
        }
    }
}

impl Region<String> {
    /// A region along z, as 1D projects use.
    pub fn z(min: impl Into<String>, max: impl Into<String>) -> Self {
        Region {
            min: Point::z(min.into()),
            max: Point::z(max.into()),
        }
    }
}

/// How far, relative to a box's size, a point may lie past its faces and
/// still count as on them.
const EDGE_TOLERANCE: f64 = 1e-9;

/// An axis-aligned box in meters: the domain's extent.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bounds {
    pub min: Point<Real>,
    pub max: Point<Real>,
}

impl Bounds {
    /// The box's interval along `axis`, if it has that axis.
    pub fn along(&self, axis: Axis) -> Option<Interval<Real>> {
        Some(Interval::new(*self.min.get(axis)?, *self.max.get(axis)?))
    }

    /// Whether `point` lies in the box, edges included, on every axis the
    /// box has.
    ///
    /// A point off by rounding still counts: a region written to end at the
    /// domain's edge, as `0.1 + 0.2` against an edge at `0.3`, lies on it.
    pub fn contains(&self, point: &Point<Real>) -> bool {
        Axis::ALL.into_iter().all(|axis| match self.along(axis) {
            Some(range) => point.get(axis).is_some_and(|&value| {
                let slack = EDGE_TOLERANCE
                    * (range.end - range.start)
                        .abs()
                        .max(range.start.abs())
                        .max(range.end.abs());
                (range.start - slack..=range.end + slack).contains(&value)
            }),
            None => true,
        })
    }

    /// Whether `point` lies in the box and off its faces, on every axis the
    /// box has.
    pub fn contains_strictly(&self, point: &Point<Real>) -> bool {
        Axis::ALL.into_iter().all(|axis| match self.along(axis) {
            Some(range) => point
                .get(axis)
                .is_some_and(|&value| range.start < value && value < range.end),
            None => true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_holds_points_on_its_faces_but_for_rounding() {
        let bounds = Bounds {
            min: Point::z(0.0),
            max: Point::z(0.3),
        };
        assert!(bounds.contains(&Point::z(0.1 + 0.2)));
        assert!(bounds.contains(&Point::z(0.0)));
        assert!(!bounds.contains(&Point::z(0.3001)));
        assert!(!bounds.contains(&Point::z(-1e-6)));
    }

    #[test]
    fn points_give_exactly_the_axes_of_the_dimension() {
        assert!(Point::z("1").check_axes(Dimension::One, "min").is_ok());
        let none: Point<&str> = Point {
            anchor: None,
            x: None,
            y: None,
            z: None,
        };
        assert_eq!(
            none.check_axes(Dimension::One, "min").unwrap_err(),
            "min needs z"
        );
        let extra = Point {
            x: Some("1"),
            ..Point::z("1")
        };
        assert_eq!(
            extra.check_axes(Dimension::One, "position").unwrap_err(),
            "position gives x, which 1D projects do not have"
        );
        assert_eq!(
            serde_json::to_string(&Point::z("2")).unwrap(),
            r#"{"z":"2"}"#
        );
        assert!(serde_json::from_str::<Point<String>>(r#"{"w":"2"}"#).is_err());
    }
}
