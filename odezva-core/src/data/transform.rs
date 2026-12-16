//! Transforms of objects and groups: translate, rotate and scale, about a
//! pivot. The model composes them down the geometry tree into one
//! [`Affine`] per object, which is all solvers see.

use crate::{
    Real,
    data::{
        domain::Dimension,
        field::{FieldSet, FieldSpec, Quantity},
        geometry::{Axis, Point},
    },
    expressions::engine::ExpressionValue,
};
use serde::{Deserialize, Serialize};

/// Scales by axis, dimensionless; negative mirrors. Absent axes keep 1.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scale<F> {
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub x: Option<F>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub y: Option<F>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub z: Option<F>,
}

/// Scales about `origin`, then rotates about it, then translates: a point p
/// goes to `translate + origin + R·S·(p − origin)`. Every part is optional;
/// none is the identity. Rotation turns +x towards +z and exists from 2D on.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transform<F> {
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub translate: Option<Point<F>>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub rotate: Option<F>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub scale: Option<Scale<F>>,
    /// The pivot of rotation and scale; the origin when absent.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub origin: Option<Point<F>>,
}

/// `None`, without the `Default` bound `#[serde(default)]` puts on `F`.
fn none<T>() -> Option<T> {
    None
}

impl<F> Default for Transform<F> {
    fn default() -> Self {
        Self {
            translate: None,
            rotate: None,
            scale: None,
            origin: None,
        }
    }
}

pub static ROTATE: FieldSpec = FieldSpec::constant("rotate", Quantity::Angle);
pub static SCALE_X: FieldSpec = FieldSpec::constant("x", Quantity::Dimensionless).non_zero();
pub static SCALE_Y: FieldSpec = FieldSpec::constant("y", Quantity::Dimensionless).non_zero();
pub static SCALE_Z: FieldSpec = FieldSpec::constant("z", Quantity::Dimensionless).non_zero();

impl<F> Transform<F> {
    pub fn is_identity(&self) -> bool {
        self.translate.is_none()
            && self.rotate.is_none()
            && self.scale.is_none()
            && self.origin.is_none()
    }

    /// Checks that points give exactly the axes of `dimension`, a scale no
    /// others, and that 1D does not rotate; the error names `what`
    /// ("transform").
    pub fn check_axes(&self, dimension: Dimension, what: &str) -> Result<(), String> {
        if let Some(translate) = &self.translate {
            translate.check_axes(dimension, &format!("{what}.translate"))?;
        }
        if let Some(origin) = &self.origin {
            origin.check_axes(dimension, &format!("{what}.origin"))?;
        }
        if let Some(scale) = &self.scale {
            for (axis, value) in [
                (Axis::X, &scale.x),
                (Axis::Y, &scale.y),
                (Axis::Z, &scale.z),
            ] {
                if value.is_some() && !dimension.has(axis) {
                    return Err(format!(
                        "{what}.scale gives {}, which {} projects do not have",
                        axis.name(),
                        dimension.label()
                    ));
                }
            }
        }
        if self.rotate.is_some() && dimension.axes().len() < 2 {
            return Err(format!(
                "{what} rotates, which {} projects cannot",
                dimension.label()
            ));
        }
        Ok(())
    }
}

impl<F> FieldSet<F> for Transform<F> {
    type With<G> = Transform<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        let mut fields = Vec::new();
        if let Some(translate) = &self.translate {
            fields.extend(translate.prefixed_fields("translate."));
        }
        if let Some(rotate) = &self.rotate {
            fields.push(("rotate".to_owned(), &ROTATE, rotate));
        }
        if let Some(scale) = &self.scale {
            for (spec, value) in [
                (&SCALE_X, &scale.x),
                (&SCALE_Y, &scale.y),
                (&SCALE_Z, &scale.z),
            ] {
                if let Some(value) = value {
                    fields.push((format!("scale.{}", spec.name), spec, value));
                }
            }
        }
        if let Some(origin) = &self.origin {
            fields.extend(origin.prefixed_fields("origin."));
        }
        fields
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> Transform<G> {
        Transform {
            translate: self.translate.map(|point| point.map(f)),
            rotate: self.rotate.map(|value| f(&ROTATE, value)),
            scale: self.scale.map(|scale| Scale {
                x: scale.x.map(|value| f(&SCALE_X, value)),
                y: scale.y.map(|value| f(&SCALE_Y, value)),
                z: scale.z.map(|value| f(&SCALE_Z, value)),
            }),
            origin: self.origin.map(|point| point.map(f)),
        }
    }
}

/// The transform's values when every field is constant.
pub fn constant_transform(transform: &Transform<ExpressionValue>) -> Option<Transform<Real>> {
    let values = transform.clone().map(&mut |_, value| value.constant());
    values
        .fields()
        .iter()
        .all(|(_, _, value)| value.is_some())
        .then(|| values.map(&mut |_, value| value.expect("checked")))
}

/// An affine map in SI units on (x, y, z): `p ↦ matrix·p + offset`.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Affine {
    /// Rows.
    pub matrix: [[Real; 3]; 3],
    /// m.
    pub offset: [Real; 3],
}

impl Default for Affine {
    fn default() -> Self {
        Self::IDENTITY
    }
}

fn xyz(point: &Point<Real>) -> [Real; 3] {
    [
        point.x.unwrap_or(0.0),
        point.y.unwrap_or(0.0),
        point.z.unwrap_or(0.0),
    ]
}

impl Affine {
    pub const IDENTITY: Affine = Affine {
        matrix: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        offset: [0.0; 3],
    };

    /// The map of a transform whose values are in SI units (m, rad).
    pub fn of(transform: &Transform<Real>) -> Self {
        let scale = transform.scale.as_ref();
        let factor = |value: Option<&Option<Real>>| value.copied().flatten().unwrap_or(1.0);
        let s = [
            factor(scale.map(|scale| &scale.x)),
            factor(scale.map(|scale| &scale.y)),
            factor(scale.map(|scale| &scale.z)),
        ];
        let (sin, cos) = transform.rotate.unwrap_or(0.0).sin_cos();
        // In the x–z plane, from +x towards +z; y stays.
        let rotation = [[cos, 0.0, -sin], [0.0, 1.0, 0.0], [sin, 0.0, cos]];
        let matrix: [[Real; 3]; 3] =
            std::array::from_fn(|row| std::array::from_fn(|col| rotation[row][col] * s[col]));
        let origin = transform.origin.as_ref().map_or([0.0; 3], xyz);
        let translate = transform.translate.as_ref().map_or([0.0; 3], xyz);
        let turned = Self::apply_matrix(&matrix, origin);
        let offset = std::array::from_fn(|i| translate[i] + origin[i] - turned[i]);
        Self { matrix, offset }
    }

    fn apply_matrix(matrix: &[[Real; 3]; 3], p: [Real; 3]) -> [Real; 3] {
        std::array::from_fn(|row| (0..3).map(|col| matrix[row][col] * p[col]).sum())
    }

    pub fn apply(&self, p: [Real; 3]) -> [Real; 3] {
        let q = Self::apply_matrix(&self.matrix, p);
        std::array::from_fn(|i| q[i] + self.offset[i])
    }

    /// `self` after `inner`: first `inner`, then `self`.
    pub fn then_after(&self, inner: &Affine) -> Affine {
        let matrix = std::array::from_fn(|row| {
            std::array::from_fn(|col| {
                (0..3)
                    .map(|k| self.matrix[row][k] * inner.matrix[k][col])
                    .sum()
            })
        });
        let moved = Self::apply_matrix(&self.matrix, inner.offset);
        Affine {
            matrix,
            offset: std::array::from_fn(|i| moved[i] + self.offset[i]),
        }
    }

    pub fn is_identity(&self) -> bool {
        *self == Self::IDENTITY
    }

    /// The x–z part: `[[xx, xz], [zx, zz]]` and the offset `[x, z]`.
    pub fn plane(&self) -> ([[Real; 2]; 2], [Real; 2]) {
        let m = &self.matrix;
        (
            [[m[0][0], m[0][2]], [m[2][0], m[2][2]]],
            [self.offset[0], self.offset[2]],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [Real; 3], b: [Real; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-12)
    }

    #[test]
    fn transforms_scale_and_rotate_about_their_origin_then_translate() {
        let transform = Transform {
            translate: Some(Point::xz(10.0, 0.0)),
            rotate: Some(std::f64::consts::FRAC_PI_2),
            scale: Some(Scale {
                x: Some(2.0),
                y: None,
                z: None,
            }),
            origin: Some(Point::xz(1.0, 1.0)),
        };
        let map = Affine::of(&transform);
        // (2, 1) is 1 right of the pivot; scaled to 2 right, turned to 2 up.
        assert!(close(map.apply([2.0, 0.0, 1.0]), [11.0, 0.0, 3.0]));
        assert!(close(map.apply([1.0, 0.0, 1.0]), [11.0, 0.0, 1.0]));
    }

    #[test]
    fn composed_maps_apply_the_inner_first() {
        let shift = Affine::of(&Transform {
            translate: Some(Point::xz(1.0, 0.0)),
            ..Default::default()
        });
        let turn = Affine::of(&Transform {
            rotate: Some(std::f64::consts::FRAC_PI_2),
            ..Default::default()
        });
        // Shifted to (1, 0), then turned to (0, 1).
        assert!(close(
            turn.then_after(&shift).apply([0.0; 3]),
            [0.0, 0.0, 1.0]
        ));
        assert!(close(
            shift.then_after(&turn).apply([0.0; 3]),
            [1.0, 0.0, 0.0]
        ));
    }
}
