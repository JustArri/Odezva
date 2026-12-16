//! Shapes as geometry: their outlines in meters and radians, with bounds,
//! containment and the checks that make a shape valid. The model uses them
//! for the domain's extent and its issues; solvers, to fill their cells.

use crate::{
    Real,
    data::{
        domain::Dimension,
        field::FieldSet,
        geometry::{Axis, Bounds, Point},
        model::ModelObject,
        object::Shape,
        transform::Affine,
    },
    expressions::engine::ExpressionValue,
};
use std::f64::consts::TAU;

/// A shape's outline, its fields evaluated in SI units.
#[derive(Debug, Clone, PartialEq)]
pub enum Outline {
    /// A 1D box: the interval along z.
    Interval { start: Real, end: Real },
    /// Vertices in order, the last joined to the first, as (x, z).
    Polygon(Vec<[Real; 2]>),
    /// The points `center + axes·(cos t, sin t)`: `axes` holds rows, its
    /// columns are the two semi-axes, which a transform may skew.
    Ellipse {
        center: [Real; 2],
        axes: [[Real; 2]; 2],
    },
    /// The points `center + axes·(r cos t, r sin t)` for r between the
    /// radii, and t in the sector from `start` over `sweep` (below a full
    /// turn) when there is one. Untransformed, `axes` is the identity and t
    /// turns counterclockwise.
    Ring {
        center: [Real; 2],
        axes: [[Real; 2]; 2],
        inner: Real,
        outer: Real,
        sector: Option<(Real, Real)>,
    },
}

/// Why a shape is not valid, for the model's issues.
#[derive(Debug, Clone, PartialEq)]
pub enum ShapeError {
    /// A box no wider than zero along `axis`.
    Empty {
        axis: Axis,
        start: Real,
        end: Real,
    },
    Invalid(String),
}

/// The shape's values when every field is constant.
pub fn constant_shape(shape: &Shape<ExpressionValue>) -> Option<Shape<Real>> {
    let values = shape.clone().map(&mut |_, value| value.constant());
    values
        .fields()
        .iter()
        .all(|(_, _, value)| value.is_some())
        .then(|| values.map(&mut |_, value| value.expect("checked")))
}

const IDENTITY: [[Real; 2]; 2] = [[1.0, 0.0], [0.0, 1.0]];

fn times(m: &[[Real; 2]; 2], [x, z]: [Real; 2]) -> [Real; 2] {
    [m[0][0] * x + m[0][1] * z, m[1][0] * x + m[1][1] * z]
}

fn product(a: &[[Real; 2]; 2], b: &[[Real; 2]; 2]) -> [[Real; 2]; 2] {
    std::array::from_fn(|row| {
        std::array::from_fn(|col| a[row][0] * b[0][col] + a[row][1] * b[1][col])
    })
}

/// (x, z) in the frame of `axes` about `center`, or `None` when `axes` is
/// singular.
fn local(axes: &[[Real; 2]; 2], center: [Real; 2], [x, z]: [Real; 2]) -> Option<[Real; 2]> {
    let det = axes[0][0] * axes[1][1] - axes[0][1] * axes[1][0];
    if det == 0.0 {
        return None;
    }
    let (dx, dz) = (x - center[0], z - center[1]);
    Some([
        (axes[1][1] * dx - axes[0][1] * dz) / det,
        (axes[0][0] * dz - axes[1][0] * dx) / det,
    ])
}

/// Half the extent along x and z of `axes·(cos t, sin t)` over every t.
fn half_extent(axes: &[[Real; 2]; 2]) -> [Real; 2] {
    [axes[0][0].hypot(axes[0][1]), axes[1][0].hypot(axes[1][1])]
}

fn xz(point: &Point<Real>) -> [Real; 2] {
    [point.x.unwrap_or(0.0), point.z.unwrap_or(0.0)]
}

/// Twice the signed area of a polygon.
fn twice_area(points: &[[Real; 2]]) -> Real {
    points
        .iter()
        .enumerate()
        .map(|(index, a)| {
            let b = points[(index + 1) % points.len()];
            a[0] * b[1] - b[0] * a[1]
        })
        .sum()
}

fn orientation(a: [Real; 2], b: [Real; 2], c: [Real; 2]) -> Real {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Whether segments a–b and c–d share a point.
fn segments_meet(a: [Real; 2], b: [Real; 2], c: [Real; 2], d: [Real; 2]) -> bool {
    let within = |p: [Real; 2], q: [Real; 2], r: [Real; 2]| {
        r[0] >= p[0].min(q[0])
            && r[0] <= p[0].max(q[0])
            && r[1] >= p[1].min(q[1])
            && r[1] <= p[1].max(q[1])
    };
    let (o1, o2, o3, o4) = (
        orientation(a, b, c),
        orientation(a, b, d),
        orientation(c, d, a),
        orientation(c, d, b),
    );
    if o1 * o2 < 0.0 && o3 * o4 < 0.0 {
        return true;
    }
    (o1 == 0.0 && within(a, b, c))
        || (o2 == 0.0 && within(a, b, d))
        || (o3 == 0.0 && within(c, d, a))
        || (o4 == 0.0 && within(c, d, b))
}

/// The first two edges that cross or touch, other than neighbors at their
/// shared vertex.
fn crossing_edges(points: &[[Real; 2]]) -> Option<(usize, usize)> {
    let n = points.len();
    for i in 0..n {
        for j in i + 1..n {
            let neighbors = j == i + 1 || (i == 0 && j == n - 1);
            if neighbors {
                continue;
            }
            if segments_meet(
                points[i],
                points[(i + 1) % n],
                points[j],
                points[(j + 1) % n],
            ) {
                return Some((i, j));
            }
        }
    }
    None
}

/// The angle of (dx, dz) from +x towards +z, in [0, τ).
fn angle_of(dx: Real, dz: Real) -> Real {
    dz.atan2(dx).rem_euclid(TAU)
}

impl ModelObject {
    /// The object's outline where it is, transformed; `None` while a field
    /// is not constant or the shape is not valid.
    pub fn outline(&self, dimension: Dimension) -> Option<Outline> {
        let shape = constant_shape(&self.shape)?;
        Some(
            Outline::new(&shape, dimension)
                .ok()?
                .transformed(&self.transform),
        )
    }
}

impl Outline {
    /// The outline of a shape whose fields are constant, in `dimension`;
    /// an error when it is empty or not a simple figure.
    pub fn new(shape: &Shape<Real>, dimension: Dimension) -> Result<Self, ShapeError> {
        let invalid = |message: String| Err(ShapeError::Invalid(message));
        if dimension == Dimension::One {
            let Shape::Box { min, max, .. } = shape else {
                return invalid("1D has boxes only".into());
            };
            let (start, end) = (min.z.unwrap_or(0.0), max.z.unwrap_or(0.0));
            if start >= end {
                return Err(ShapeError::Empty {
                    axis: Axis::Z,
                    start,
                    end,
                });
            }
            return Ok(Outline::Interval { start, end });
        }
        match shape {
            Shape::Box { min, max } => {
                let ([x0, z0], [x1, z1]) = (xz(min), xz(max));
                for (axis, start, end) in [(Axis::X, x0, x1), (Axis::Z, z0, z1)] {
                    if start >= end {
                        return Err(ShapeError::Empty { axis, start, end });
                    }
                }
                Ok(Outline::Polygon(vec![
                    [x0, z0],
                    [x1, z0],
                    [x1, z1],
                    [x0, z1],
                ]))
            }
            Shape::Polygon { points } => {
                let points: Vec<_> = points.iter().map(xz).collect();
                let twice_area = twice_area(&points);
                let scale = points
                    .iter()
                    .flat_map(|p| p.map(Real::abs))
                    .fold(0.0, Real::max)
                    .max(Real::MIN_POSITIVE);
                if let Some((a, b)) = crossing_edges(&points) {
                    return invalid(format!(
                        "the polygon's edges {a}–{} and {b}–{} cross",
                        (a + 1) % points.len(),
                        (b + 1) % points.len()
                    ));
                }
                if twice_area.abs() <= 1e-12 * scale * scale {
                    return invalid("the polygon has no area".into());
                }
                Ok(Outline::Polygon(points))
            }
            Shape::Circle { center, radius } => Ok(Outline::Ellipse {
                center: xz(center),
                axes: [[*radius, 0.0], [0.0, *radius]],
            }),
            Shape::Ellipse { center, radii } => Ok(Outline::Ellipse {
                center: xz(center),
                axes: [[radii.x, 0.0], [0.0, radii.z]],
            }),
            Shape::Ring {
                center,
                inner_radius,
                outer_radius,
                start_angle,
                end_angle,
            } => {
                if inner_radius >= outer_radius {
                    return invalid(format!(
                        "the inner radius {inner_radius} m is not below the outer {outer_radius} m"
                    ));
                }
                let sector = match (start_angle, end_angle) {
                    (Some(start), Some(end)) => {
                        let sweep = (end - start).rem_euclid(TAU);
                        let full = (end - start).abs() >= TAU - 1e-12 || sweep <= 1e-12;
                        (!full).then(|| (start.rem_euclid(TAU), sweep))
                    }
                    _ => None,
                };
                Ok(Outline::Ring {
                    center: xz(center),
                    axes: IDENTITY,
                    inner: *inner_radius,
                    outer: *outer_radius,
                    sector,
                })
            }
        }
    }

    /// The outline moved by `map`, which must not be singular.
    pub fn transformed(self, map: &Affine) -> Self {
        if map.is_identity() {
            return self;
        }
        let (matrix, offset) = map.plane();
        let point = |p: [Real; 2]| {
            let q = times(&matrix, p);
            [q[0] + offset[0], q[1] + offset[1]]
        };
        match self {
            Outline::Interval { start, end } => {
                let along = |z: Real| map.matrix[2][2] * z + map.offset[2];
                let (a, b) = (along(start), along(end));
                Outline::Interval {
                    start: a.min(b),
                    end: a.max(b),
                }
            }
            Outline::Polygon(points) => Outline::Polygon(points.into_iter().map(point).collect()),
            Outline::Ellipse { center, axes } => Outline::Ellipse {
                center: point(center),
                axes: product(&matrix, &axes),
            },
            Outline::Ring {
                center,
                axes,
                inner,
                outer,
                sector,
            } => Outline::Ring {
                center: point(center),
                axes: product(&matrix, &axes),
                inner,
                outer,
                sector,
            },
        }
    }

    /// The smallest axis-aligned box around the outline.
    pub fn bounds(&self) -> Bounds {
        let ([x0, z0], [x1, z1]) = match self {
            Outline::Interval { start, end } => {
                return Bounds {
                    min: Point::z(*start),
                    max: Point::z(*end),
                };
            }
            Outline::Polygon(points) => points.iter().fold(
                ([Real::INFINITY; 2], [Real::NEG_INFINITY; 2]),
                |(low, high), p| {
                    (
                        [low[0].min(p[0]), low[1].min(p[1])],
                        [high[0].max(p[0]), high[1].max(p[1])],
                    )
                },
            ),
            Outline::Ellipse { center, axes } => {
                let [hx, hz] = half_extent(axes);
                (
                    [center[0] - hx, center[1] - hz],
                    [center[0] + hx, center[1] + hz],
                )
            }
            Outline::Ring {
                center,
                axes,
                inner,
                outer,
                sector,
            } => match sector {
                None => {
                    let [hx, hz] = half_extent(axes);
                    (
                        [center[0] - outer * hx, center[1] - outer * hz],
                        [center[0] + outer * hx, center[1] + outer * hz],
                    )
                }
                Some((start, sweep)) => {
                    let at = |radius: Real, angle: Real| {
                        let q = times(axes, [radius * angle.cos(), radius * angle.sin()]);
                        [center[0] + q[0], center[1] + q[1]]
                    };
                    let mut points = vec![
                        at(*inner, *start),
                        at(*inner, start + sweep),
                        at(*outer, *start),
                        at(*outer, start + sweep),
                    ];
                    // The outer arc's extremes along x and z, where the
                    // sector holds them.
                    for row in axes {
                        let peak = row[1].atan2(row[0]);
                        for angle in [peak, peak + TAU / 2.0] {
                            if (angle - start).rem_euclid(TAU) <= *sweep {
                                points.push(at(*outer, angle));
                            }
                        }
                    }
                    return Outline::Polygon(points).bounds();
                }
            },
        };
        Bounds {
            min: Point::xz(x0, z0),
            max: Point::xz(x1, z1),
        }
    }

    /// Whether `point` lies in the outline, its edge included.
    pub fn contains(&self, point: &Point<Real>) -> bool {
        let [x, z] = xz(point);
        match self {
            Outline::Interval { start, end } => (start..=end).contains(&&z),
            Outline::Polygon(points) => {
                // Even–odd crossings of a ray towards +x, and the edges
                // themselves.
                let mut inside = false;
                for (index, &a) in points.iter().enumerate() {
                    let b = points[(index + 1) % points.len()];
                    if orientation(a, b, [x, z]) == 0.0
                        && x >= a[0].min(b[0])
                        && x <= a[0].max(b[0])
                        && z >= a[1].min(b[1])
                        && z <= a[1].max(b[1])
                    {
                        return true;
                    }
                    if (a[1] > z) != (b[1] > z) {
                        let cross = a[0] + (z - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
                        if x < cross {
                            inside = !inside;
                        }
                    }
                }
                inside
            }
            Outline::Ellipse { center, axes } => {
                local(axes, *center, [x, z]).is_some_and(|[u, v]| u * u + v * v <= 1.0 + 1e-12)
            }
            Outline::Ring {
                center,
                axes,
                inner,
                outer,
                sector,
            } => {
                let Some([dx, dz]) = local(axes, *center, [x, z]) else {
                    return false;
                };
                let radius = dx.hypot(dz);
                let tolerance = 1e-12 * outer;
                if radius < inner - tolerance || radius > outer + tolerance {
                    return false;
                }
                match sector {
                    None => true,
                    Some((start, sweep)) => {
                        radius <= tolerance
                            || (angle_of(dx, dz) - start).rem_euclid(TAU) <= sweep + 1e-12
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{
        object::Radii,
        transform::{Scale, Transform},
    };

    fn outline(shape: Shape<Real>) -> Outline {
        Outline::new(&shape, Dimension::Two).unwrap()
    }

    /// Turned by `angle` about `pivot`.
    fn turned(shape: Shape<Real>, angle: Real, pivot: Point<Real>) -> Outline {
        outline(shape).transformed(&Affine::of(&Transform {
            rotate: Some(angle),
            origin: Some(pivot),
            ..Default::default()
        }))
    }

    fn p(x: Real, z: Real) -> Point<Real> {
        Point::xz(x, z)
    }

    fn close(a: Real, b: Real) -> bool {
        (a - b).abs() < 1e-12
    }

    #[test]
    fn a_rotated_box_turns_counterclockwise_about_its_pivot() {
        let square = turned(
            Shape::Box {
                min: p(-1.0, -1.0),
                max: p(1.0, 1.0),
            },
            TAU / 8.0,
            p(0.0, 0.0),
        );
        let bounds = square.bounds();
        let half = 2.0_f64.sqrt();
        assert!(close(bounds.max.x.unwrap(), half) && close(bounds.min.z.unwrap(), -half));
        assert!(square.contains(&p(0.0, 1.3)));
        assert!(!square.contains(&p(0.95, 0.95)));

        // +x turns towards +z: a bar along x leans up to the right.
        let bar = turned(
            Shape::Box {
                min: p(-2.0, -0.1),
                max: p(2.0, 0.1),
            },
            TAU / 8.0,
            p(0.0, 0.0),
        );
        assert!(bar.contains(&p(1.0, 1.0)) && !bar.contains(&p(1.0, -1.0)));
    }

    #[test]
    fn polygons_contain_their_inside_and_edges_and_refuse_crossings() {
        let l_shape = outline(Shape::Polygon {
            points: vec![
                p(0.0, 0.0),
                p(2.0, 0.0),
                p(2.0, 1.0),
                p(1.0, 1.0),
                p(1.0, 2.0),
                p(0.0, 2.0),
            ],
        });
        assert!(l_shape.contains(&p(0.5, 1.5)));
        assert!(!l_shape.contains(&p(1.5, 1.5)));
        assert!(l_shape.contains(&p(2.0, 0.5)));

        let bow_tie = Shape::Polygon {
            points: vec![p(0.0, 0.0), p(1.0, 1.0), p(1.0, 0.0), p(0.0, 1.0)],
        };
        assert!(matches!(
            Outline::new(&bow_tie, Dimension::Two),
            Err(ShapeError::Invalid(message)) if message.contains("cross")
        ));
        let flat = Shape::Polygon {
            points: vec![p(0.0, 0.0), p(1.0, 0.0), p(2.0, 0.0)],
        };
        assert!(Outline::new(&flat, Dimension::Two).is_err());
    }

    #[test]
    fn a_polygon_turns_about_its_pivot() {
        let triangle = turned(
            Shape::Polygon {
                points: vec![p(0.0, 0.0), p(3.0, 0.0), p(0.0, 3.0)],
            },
            TAU / 2.0,
            p(1.0, 1.0),
        );
        // Turned half a turn about (1, 1): the corner (0, 0) goes to (2, 2).
        let Outline::Polygon(points) = &triangle else {
            panic!()
        };
        assert!(close(points[0][0], 2.0) && close(points[0][1], 2.0));
    }

    #[test]
    fn ellipses_bound_their_rotation() {
        let ellipse = turned(
            Shape::Ellipse {
                center: p(1.0, 0.0),
                radii: Radii { x: 2.0, z: 1.0 },
            },
            TAU / 4.0,
            p(1.0, 0.0),
        );
        let bounds = ellipse.bounds();
        assert!(close(bounds.max.x.unwrap(), 2.0) && close(bounds.max.z.unwrap(), 2.0));
        assert!(ellipse.contains(&p(1.0, 1.9)) && !ellipse.contains(&p(2.5, 0.0)));
        let circle = outline(Shape::Circle {
            center: p(0.0, 0.0),
            radius: 1.0,
        });
        assert!(circle.contains(&p(0.6, 0.8)) && !circle.contains(&p(0.8, 0.8)));
    }

    #[test]
    fn ring_sectors_run_counterclockwise_from_their_start() {
        let quarter = outline(Shape::Ring {
            center: p(0.0, 0.0),
            inner_radius: 1.0,
            outer_radius: 2.0,
            start_angle: Some(0.0),
            end_angle: Some(TAU / 4.0),
        });
        assert!(quarter.contains(&p(1.0, 1.0)));
        assert!(!quarter.contains(&p(-1.0, 1.0)) && !quarter.contains(&p(0.5, 0.5)));
        let bounds = quarter.bounds();
        assert!(close(bounds.min.x.unwrap(), 0.0) && close(bounds.max.x.unwrap(), 2.0));
        assert!(close(bounds.min.z.unwrap(), 0.0) && close(bounds.max.z.unwrap(), 2.0));

        // From 270° to 90° wraps through 0°.
        let right = outline(Shape::Ring {
            center: p(0.0, 0.0),
            inner_radius: 0.0,
            outer_radius: 1.0,
            start_angle: Some(3.0 * TAU / 4.0),
            end_angle: Some(TAU / 4.0),
        });
        assert!(right.contains(&p(0.5, 0.0)) && !right.contains(&p(-0.5, 0.0)));
        assert!(right.contains(&p(0.0, 0.0)));

        let whole = outline(Shape::Ring {
            center: p(0.0, 0.0),
            inner_radius: 1.0,
            outer_radius: 2.0,
            start_angle: Some(0.0),
            end_angle: Some(TAU),
        });
        assert!(whole.contains(&p(-1.5, 0.0)));

        let inverted = Shape::Ring {
            center: p(0.0, 0.0),
            inner_radius: 2.0,
            outer_radius: 1.0,
            start_angle: None,
            end_angle: None,
        };
        assert!(Outline::new(&inverted, Dimension::Two).is_err());
    }

    #[test]
    fn scaled_and_turned_ring_sectors_keep_exact_bounds() {
        // A quarter ring, stretched twice along x, then turned a quarter
        // turn: x ∈ [0, 2] becomes z ∈ [0, 4], z ∈ [0, 2] becomes x ∈ [-2, 0].
        let ring = outline(Shape::Ring {
            center: p(0.0, 0.0),
            inner_radius: 1.0,
            outer_radius: 2.0,
            start_angle: Some(0.0),
            end_angle: Some(TAU / 4.0),
        })
        .transformed(&Affine::of(&Transform {
            rotate: Some(TAU / 4.0),
            scale: Some(Scale {
                x: Some(2.0),
                y: None,
                z: None,
            }),
            ..Default::default()
        }));
        let bounds = ring.bounds();
        assert!(close(bounds.min.x.unwrap(), -2.0) && close(bounds.max.x.unwrap(), 0.0));
        assert!(close(bounds.min.z.unwrap(), 0.0) && close(bounds.max.z.unwrap(), 4.0));
        assert!(ring.contains(&p(-1.0, 3.0)) && !ring.contains(&p(1.0, 3.0)));

        // Mirrored, the sector stays where its points went.
        let mirrored = outline(Shape::Ring {
            center: p(0.0, 0.0),
            inner_radius: 0.0,
            outer_radius: 1.0,
            start_angle: Some(0.0),
            end_angle: Some(TAU / 4.0),
        })
        .transformed(&Affine::of(&Transform {
            scale: Some(Scale {
                x: Some(-1.0),
                y: None,
                z: None,
            }),
            ..Default::default()
        }));
        assert!(mirrored.contains(&p(-0.5, 0.5)) && !mirrored.contains(&p(0.5, 0.5)));
    }

    #[test]
    fn one_dimensional_boxes_are_intervals() {
        let interval = Outline::new(
            &Shape::Box {
                min: Point::z(1.0),
                max: Point::z(2.0),
            },
            Dimension::One,
        )
        .unwrap();
        assert!(interval.contains(&Point::z(1.5)) && !interval.contains(&Point::z(2.5)));
        let empty = Shape::Box {
            min: Point::z(2.0),
            max: Point::z(1.0),
        };
        assert!(matches!(
            Outline::new(&empty, Dimension::One),
            Err(ShapeError::Empty { axis: Axis::Z, .. })
        ));
    }
}
