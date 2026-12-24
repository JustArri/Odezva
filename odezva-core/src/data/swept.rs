//! Extrude and revolve nodes as the solids they make of their sheet: an
//! extrusion, or a revolve whose profile lies in its axis's half-plane,
//! with the map that puts it where the sheet is.

use crate::{
    data::{
        geometry::{Axis, Point},
        object::{Bevel, Radii, Shape, Vertex, profile_axes, revolve_axes},
        transform::Affine,
    },
    expressions::engine::ExpressionValue,
};

/// A sheet as an extrude or a revolve takes it: across `axis` at `at`.
pub struct Profile<F> {
    pub axis: Axis,
    pub at: F,
    pub profile: Shape<F>,
}

/// The sheet pushed `height` along its axis.
pub fn extrusion(
    sheet: Profile<ExpressionValue>,
    height: ExpressionValue,
    taper: Option<ExpressionValue>,
) -> Shape<ExpressionValue> {
    let to = combine(&sheet.at, &height, |at, height| at + height);
    Shape::Extrusion {
        axis: sheet.axis,
        from: sheet.at,
        to,
        profile: Box::new(sheet.profile),
        taper,
    }
}

/// The sheet turned about the line along `axis` through `origin` where
/// that crosses the sheet's plane, from `start` to `end` (radians) counted
/// from the sheet, turning towards the sheet's own axis. A revolve's
/// profile lies in the half-plane of its axis and one other; a sheet in
/// the plane of the third is mirrored there, and the map mirrors it back.
pub fn revolution(
    sheet: Profile<ExpressionValue>,
    axis: Axis,
    origin: Option<Point<ExpressionValue>>,
    start: Option<ExpressionValue>,
    end: Option<ExpressionValue>,
) -> Result<(Shape<ExpressionValue>, Affine), String> {
    let normal = sheet.axis;
    if axis == normal {
        return Err(format!(
            "it turns about a line in its sheet's plane, and its sheet lies across {}",
            axis.name()
        ));
    }
    let [radial, _] = revolve_axes(axis);
    let across = third(axis, radial);
    let [first, _] = profile_axes(normal);
    // The sheet's own radial axis: the one of its plane that is not the axis.
    let own = third(axis, normal);
    let mirrored = own != radial;
    let mut profile = sheet.profile;
    if mirrored {
        profile = renamed(profile, own, radial);
    }
    // Plane shapes give radii and angles in their plane's order; a
    // revolve's is (radial, axis).
    let first = if first == own { radial } else { first };
    if first != radial {
        profile = transposed(profile);
    }
    let zero = || ExpressionValue::Value { value: 0.0 };
    let given = |axis: Axis| {
        origin
            .as_ref()
            .and_then(|origin| origin.get(axis).cloned())
            .unwrap_or_else(zero)
    };
    let mut place = Point::new(None, None, None);
    set(&mut place, axis, given(axis));
    if mirrored {
        // The line where it crosses the sheet's plane, mirrored.
        set(&mut place, radial, given(across));
    } else {
        set(&mut place, radial, given(radial));
    }
    set(&mut place, across, sheet.at);
    let map = if mirrored {
        swap(radial, across)
    } else {
        Affine::IDENTITY
    };
    Ok((
        Shape::Revolve {
            axis,
            origin: Some(place),
            profile: Box::new(profile),
            start_angle: start,
            end_angle: end,
        },
        map,
    ))
}

/// The axis that is neither `a` nor `b`.
fn third(a: Axis, b: Axis) -> Axis {
    Axis::ALL
        .into_iter()
        .find(|&axis| axis != a && axis != b)
        .expect("three axes")
}

fn set<F>(point: &mut Point<F>, axis: Axis, value: F) {
    *slot(point, axis) = Some(value);
}

fn slot<F>(point: &mut Point<F>, axis: Axis) -> &mut Option<F> {
    match axis {
        Axis::X => &mut point.x,
        Axis::Y => &mut point.y,
        Axis::Z => &mut point.z,
    }
}

/// The map that swaps two axes: a mirror.
fn swap(a: Axis, b: Axis) -> Affine {
    let mut matrix = [[0.0; 3]; 3];
    for axis in Axis::ALL {
        let to = if axis == a {
            b
        } else if axis == b {
            a
        } else {
            axis
        };
        matrix[to.index()][axis.index()] = 1.0;
    }
    Affine {
        matrix,
        offset: [0.0; 3],
    }
}

/// `point` with its `from` coordinate given as `to`'s.
fn moved<F>(mut point: Point<F>, from: Axis, to: Axis) -> Point<F> {
    let value = slot(&mut point, from).take();
    *slot(&mut point, to) = value;
    point
}

/// A plane shape whose `from` coordinates are given as `to`'s, the axis
/// it does not have.
fn renamed<F>(shape: Shape<F>, from: Axis, to: Axis) -> Shape<F> {
    let point = |point: Point<F>| moved(point, from, to);
    let vertex = |vertex: Vertex<F>| {
        let Vertex {
            x,
            y,
            z,
            through,
            fillet,
            chamfer,
            u,
        } = vertex;
        let at = moved(Point::new(x, y, z), from, to);
        Vertex {
            x: at.x,
            y: at.y,
            z: at.z,
            through: through.map(|through| moved(through, from, to)),
            fillet,
            chamfer,
            u,
        }
    };
    let vertices = |points: Vec<Vertex<F>>| points.into_iter().map(vertex).collect::<Vec<_>>();
    let edge = |name: String| {
        name.split('·')
            .map(|side| match side.strip_prefix(from.name()) {
                Some(rest) if rest.starts_with('_') => format!("{}{rest}", to.name()),
                _ => side.to_owned(),
            })
            .collect::<Vec<_>>()
            .join("·")
    };
    match shape {
        Shape::Box { min, max, bevels } => Shape::Box {
            min: point(min),
            max: point(max),
            bevels: bevels
                .into_iter()
                .map(|bevel| Bevel {
                    edges: bevel.edges.into_iter().map(edge).collect(),
                    ..bevel
                })
                .collect(),
        },
        Shape::Polygon { points, holes } => Shape::Polygon {
            points: vertices(points),
            holes: holes.into_iter().map(vertices).collect(),
        },
        Shape::Path {
            points,
            width,
            ends,
        } => Shape::Path {
            points: vertices(points),
            width,
            ends,
        },
        Shape::Circle { center, radius } => Shape::Circle {
            center: point(center),
            radius,
        },
        Shape::Ellipse { center, radii } => Shape::Ellipse {
            center: point(center),
            radii,
        },
        Shape::Ring {
            center,
            inner_radius,
            outer_radius,
            start_angle,
            end_angle,
        } => Shape::Ring {
            center: point(center),
            inner_radius,
            outer_radius,
            start_angle,
            end_angle,
        },
        solid => solid,
    }
}

/// A plane shape read in its plane's other order: its radii swap, and its
/// angles, which turn the first axis towards the second, are mirrored.
fn transposed(shape: Shape<ExpressionValue>) -> Shape<ExpressionValue> {
    let quarter = std::f64::consts::FRAC_PI_2;
    let mirror = |angle: Option<ExpressionValue>| {
        angle.map(|angle| combine(&angle, &angle, |a, _| quarter - a))
    };
    match shape {
        Shape::Ellipse { center, radii } => Shape::Ellipse {
            center,
            radii: Radii {
                x: radii.z,
                z: radii.x,
            },
        },
        Shape::Ring {
            center,
            inner_radius,
            outer_radius,
            start_angle,
            end_angle,
        } => Shape::Ring {
            center,
            inner_radius,
            outer_radius,
            // Mirrored, the sector runs the other way round.
            start_angle: mirror(end_angle),
            end_angle: mirror(start_angle),
        },
        other => other,
    }
}

/// Two values combined; an error or a value still missing carries over.
pub(crate) fn combine(
    a: &ExpressionValue,
    b: &ExpressionValue,
    f: impl Fn(f64, f64) -> f64,
) -> ExpressionValue {
    match (a, b) {
        (ExpressionValue::Value { value: a }, ExpressionValue::Value { value: b }) => {
            ExpressionValue::Value { value: f(*a, *b) }
        }
        (error @ ExpressionValue::Error { .. }, _) | (_, error @ ExpressionValue::Error { .. }) => {
            error.clone()
        }
        _ => ExpressionValue::Unevaluated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{
        domain::Dimension,
        shapes::{Outline, constant_shape},
    };

    fn value(value: f64) -> ExpressionValue {
        ExpressionValue::Value { value }
    }

    fn square(a: Axis, b: Axis, from: [f64; 2], to: [f64; 2]) -> Shape<ExpressionValue> {
        let mut min = Point::new(None, None, None);
        let mut max = Point::new(None, None, None);
        set(&mut min, a, value(from[0]));
        set(&mut min, b, value(from[1]));
        set(&mut max, a, value(to[0]));
        set(&mut max, b, value(to[1]));
        Shape::Box {
            min,
            max,
            bevels: Vec::new(),
        }
    }

    fn inside(shape: &Shape<ExpressionValue>, map: &Affine, point: [f64; 3]) -> bool {
        let shape = constant_shape(shape).expect("constant");
        let outline = Outline::new(&shape, Dimension::Three)
            .expect("valid")
            .transformed(map);
        outline.contains(&Point::new(Some(point[0]), Some(point[1]), Some(point[2])))
    }

    #[test]
    fn an_extrusion_rises_from_its_sheet() {
        let sheet = Profile {
            axis: Axis::Z,
            at: value(1.0),
            profile: square(Axis::X, Axis::Y, [0.0, 0.0], [2.0, 2.0]),
        };
        let shape = extrusion(sheet, value(3.0), None);
        let Shape::Extrusion { from, to, .. } = &shape else {
            panic!("an extrusion");
        };
        assert_eq!((from, to), (&value(1.0), &value(4.0)));
        assert!(inside(&shape, &Affine::IDENTITY, [1.0, 1.0, 3.9]));
        assert!(!inside(&shape, &Affine::IDENTITY, [1.0, 1.0, 4.1]));
    }

    #[test]
    fn a_revolve_turns_its_sheet_whichever_plane_it_lies_in() {
        // A square from 2 to 3 out from the axis, 0 to 1 along y: a ring
        // about y. In the x–y plane (across z), then in the y–z plane
        // (across x), each with the axis line through the origin.
        for (normal, own) in [(Axis::Z, Axis::X), (Axis::X, Axis::Z)] {
            let [a, b] = profile_axes(normal);
            let (from, to) = if a == own {
                ([2.0, 0.0], [3.0, 1.0])
            } else {
                ([0.0, 2.0], [1.0, 3.0])
            };
            let sheet = Profile {
                axis: normal,
                at: value(0.0),
                profile: square(a, b, from, to),
            };
            let (shape, map) = revolution(sheet, Axis::Y, None, None, None).expect("valid");
            for point in [
                [2.5, 0.5, 0.0],
                [0.0, 0.5, 2.5],
                [-2.5, 0.5, 0.0],
                [0.0, 0.5, -2.5],
            ] {
                assert!(inside(&shape, &map, point), "{normal:?}: {point:?}");
            }
            assert!(!inside(&shape, &map, [0.0, 0.5, 0.0]));
            assert!(!inside(&shape, &map, [2.5, 1.5, 0.0]));
        }
    }

    #[test]
    fn a_half_turn_starts_at_the_sheet_and_turns_towards_its_axis() {
        // A sheet across z at 0, out along +x: half a turn about y goes
        // through +z, the sheet's own axis, to −x.
        let sheet = Profile {
            axis: Axis::Z,
            at: value(0.0),
            profile: square(Axis::X, Axis::Y, [2.0, 0.0], [3.0, 1.0]),
        };
        let half = Some(value(std::f64::consts::PI));
        let (shape, map) = revolution(sheet, Axis::Y, None, Some(value(0.0)), half).expect("valid");
        assert!(inside(&shape, &map, [0.0, 0.5, 2.5]));
        assert!(!inside(&shape, &map, [0.0, 0.5, -2.5]));
        // Across x, out along +z: through +x.
        let sheet = Profile {
            axis: Axis::X,
            at: value(0.0),
            profile: square(Axis::Y, Axis::Z, [0.0, 2.0], [1.0, 3.0]),
        };
        let half = Some(value(std::f64::consts::PI));
        let (shape, map) = revolution(sheet, Axis::Y, None, Some(value(0.0)), half).expect("valid");
        assert!(inside(&shape, &map, [2.5, 0.5, 0.0]));
        assert!(!inside(&shape, &map, [-2.5, 0.5, 0.0]));
    }

    #[test]
    fn a_revolve_about_its_sheets_own_axis_is_refused() {
        let sheet = Profile {
            axis: Axis::Z,
            at: value(0.0),
            profile: square(Axis::X, Axis::Y, [2.0, 0.0], [3.0, 1.0]),
        };
        assert!(revolution(sheet, Axis::Z, None, None, None).is_err());
    }
}
