//! Shapes as geometry: their outlines in meters and radians, with bounds,
//! containment and the checks that make a shape valid. The model uses them
//! for the domain's extent and its issues; solvers, to fill their cells.

use crate::{
    Real,
    data::{
        domain::Dimension,
        field::FieldSet,
        geometry::{Axis, Bounds, Point},
        object::Shape,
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
    /// Turned by `angle` from +x towards +z.
    Ellipse {
        center: [Real; 2],
        radii: [Real; 2],
        angle: Real,
    },
    /// The annulus between the radii, or its sector from `start`
    /// counterclockwise over `sweep`, below a full turn.
    Ring {
        center: [Real; 2],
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

/// Turns (x, z) about `pivot` by `angle`, from +x towards +z.
fn rotate([x, z]: [Real; 2], pivot: [Real; 2], angle: Real) -> [Real; 2] {
    let (sin, cos) = angle.sin_cos();
    let (dx, dz) = (x - pivot[0], z - pivot[1]);
    [
        pivot[0] + dx * cos - dz * sin,
        pivot[1] + dx * sin + dz * cos,
    ]
}

fn xz(point: &Point<Real>) -> [Real; 2] {
    [point.x.unwrap_or(0.0), point.z.unwrap_or(0.0)]
}

/// Twice the signed area and the area centroid of a polygon.
fn area_and_centroid(points: &[[Real; 2]]) -> (Real, [Real; 2]) {
    let (mut twice, mut cx, mut cz) = (0.0, 0.0, 0.0);
    for (index, a) in points.iter().enumerate() {
        let b = points[(index + 1) % points.len()];
        let cross = a[0] * b[1] - b[0] * a[1];
        twice += cross;
        cx += (a[0] + b[0]) * cross;
        cz += (a[1] + b[1]) * cross;
    }
    let centroid = if twice == 0.0 {
        points[0]
    } else {
        [cx / (3.0 * twice), cz / (3.0 * twice)]
    };
    (twice, centroid)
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
            Shape::Box { min, max, rotation } => {
                let ([x0, z0], [x1, z1]) = (xz(min), xz(max));
                for (axis, start, end) in [(Axis::X, x0, x1), (Axis::Z, z0, z1)] {
                    if start >= end {
                        return Err(ShapeError::Empty { axis, start, end });
                    }
                }
                let middle = [(x0 + x1) / 2.0, (z0 + z1) / 2.0];
                let angle = rotation.unwrap_or(0.0);
                Ok(Outline::Polygon(
                    [[x0, z0], [x1, z0], [x1, z1], [x0, z1]]
                        .into_iter()
                        .map(|corner| rotate(corner, middle, angle))
                        .collect(),
                ))
            }
            Shape::Polygon { points, rotation } => {
                let points: Vec<_> = points.iter().map(xz).collect();
                let (twice_area, centroid) = area_and_centroid(&points);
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
                let angle = rotation.unwrap_or(0.0);
                Ok(Outline::Polygon(
                    points
                        .into_iter()
                        .map(|point| rotate(point, centroid, angle))
                        .collect(),
                ))
            }
            Shape::Circle { center, radius } => Ok(Outline::Ellipse {
                center: xz(center),
                radii: [*radius, *radius],
                angle: 0.0,
            }),
            Shape::Ellipse {
                center,
                radii,
                rotation,
            } => Ok(Outline::Ellipse {
                center: xz(center),
                radii: [radii.x, radii.z],
                angle: rotation.unwrap_or(0.0),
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
                    inner: *inner_radius,
                    outer: *outer_radius,
                    sector,
                })
            }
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
            Outline::Ellipse {
                center,
                radii: [a, b],
                angle,
            } => {
                let (sin, cos) = angle.sin_cos();
                let hx = ((a * cos).powi(2) + (b * sin).powi(2)).sqrt();
                let hz = ((a * sin).powi(2) + (b * cos).powi(2)).sqrt();
                (
                    [center[0] - hx, center[1] - hz],
                    [center[0] + hx, center[1] + hz],
                )
            }
            Outline::Ring {
                center,
                inner,
                outer,
                sector,
            } => match sector {
                None => (
                    [center[0] - outer, center[1] - outer],
                    [center[0] + outer, center[1] + outer],
                ),
                Some((start, sweep)) => {
                    let at = |radius: Real, angle: Real| {
                        [
                            center[0] + radius * angle.cos(),
                            center[1] + radius * angle.sin(),
                        ]
                    };
                    let mut points = vec![
                        at(*inner, *start),
                        at(*inner, start + sweep),
                        at(*outer, *start),
                        at(*outer, start + sweep),
                    ];
                    // The outer arc's extremes along the axes it passes.
                    for quarter in 0..8 {
                        let angle = Real::from(quarter) * TAU / 4.0;
                        if (angle - start).rem_euclid(TAU) <= *sweep && angle < 2.0 * TAU {
                            points.push(at(*outer, angle));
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
            Outline::Ellipse {
                center,
                radii: [a, b],
                angle,
            } => {
                let [u, v] = rotate([x, z], *center, -angle);
                let (du, dv) = ((u - center[0]) / a, (v - center[1]) / b);
                du * du + dv * dv <= 1.0 + 1e-12
            }
            Outline::Ring {
                center,
                inner,
                outer,
                sector,
            } => {
                let (dx, dz) = (x - center[0], z - center[1]);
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
    use crate::data::object::Radii;

    fn outline(shape: Shape<Real>) -> Outline {
        Outline::new(&shape, Dimension::Two).unwrap()
    }

    fn p(x: Real, z: Real) -> Point<Real> {
        Point::xz(x, z)
    }

    fn close(a: Real, b: Real) -> bool {
        (a - b).abs() < 1e-12
    }

    #[test]
    fn a_rotated_box_turns_counterclockwise_about_its_middle() {
        let square = outline(Shape::Box {
            min: p(-1.0, -1.0),
            max: p(1.0, 1.0),
            rotation: Some(TAU / 8.0),
        });
        let bounds = square.bounds();
        let half = 2.0_f64.sqrt();
        assert!(close(bounds.max.x.unwrap(), half) && close(bounds.min.z.unwrap(), -half));
        assert!(square.contains(&p(0.0, 1.3)));
        assert!(!square.contains(&p(0.95, 0.95)));

        // +x turns towards +z: a bar along x leans up to the right.
        let bar = outline(Shape::Box {
            min: p(-2.0, -0.1),
            max: p(2.0, 0.1),
            rotation: Some(TAU / 8.0),
        });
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
            rotation: None,
        });
        assert!(l_shape.contains(&p(0.5, 1.5)));
        assert!(!l_shape.contains(&p(1.5, 1.5)));
        assert!(l_shape.contains(&p(2.0, 0.5)));

        let bow_tie = Shape::Polygon {
            points: vec![p(0.0, 0.0), p(1.0, 1.0), p(1.0, 0.0), p(0.0, 1.0)],
            rotation: None,
        };
        assert!(matches!(
            Outline::new(&bow_tie, Dimension::Two),
            Err(ShapeError::Invalid(message)) if message.contains("cross")
        ));
        let flat = Shape::Polygon {
            points: vec![p(0.0, 0.0), p(1.0, 0.0), p(2.0, 0.0)],
            rotation: None,
        };
        assert!(Outline::new(&flat, Dimension::Two).is_err());
    }

    #[test]
    fn a_polygon_turns_about_its_centroid() {
        let triangle = outline(Shape::Polygon {
            points: vec![p(0.0, 0.0), p(3.0, 0.0), p(0.0, 3.0)],
            rotation: Some(TAU / 2.0),
        });
        // Turned half a turn about (1, 1): the corner (0, 0) goes to (2, 2).
        let Outline::Polygon(points) = &triangle else {
            panic!()
        };
        assert!(close(points[0][0], 2.0) && close(points[0][1], 2.0));
    }

    #[test]
    fn ellipses_bound_their_rotation() {
        let ellipse = outline(Shape::Ellipse {
            center: p(1.0, 0.0),
            radii: Radii { x: 2.0, z: 1.0 },
            rotation: Some(TAU / 4.0),
        });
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
    fn one_dimensional_boxes_are_intervals() {
        let interval = Outline::new(
            &Shape::Box {
                min: Point::z(1.0),
                max: Point::z(2.0),
                rotation: None,
            },
            Dimension::One,
        )
        .unwrap();
        assert!(interval.contains(&Point::z(1.5)) && !interval.contains(&Point::z(2.5)));
        let empty = Shape::Box {
            min: Point::z(2.0),
            max: Point::z(1.0),
            rotation: None,
        };
        assert!(matches!(
            Outline::new(&empty, Dimension::One),
            Err(ShapeError::Empty { axis: Axis::Z, .. })
        ));
    }
}
