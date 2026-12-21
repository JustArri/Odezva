use super::*;
use crate::data::{domain::Dimension, node::Operation};

fn p(x: Real, y: Real, z: Real) -> Point<Real> {
    Point::new(Some(x), Some(y), Some(z))
}

fn cuboid(min: [Real; 3], max: [Real; 3]) -> Shape<Real> {
    Shape::Box {
        min: p(min[0], min[1], min[2]),
        max: p(max[0], max[1], max[2]),
        bevels: Vec::new(),
    }
}

/// A rod of radius 1 along z from 0 to 3 at (5, 5).
fn rod() -> Shape<Real> {
    Shape::Cylinder {
        start: p(5.0, 5.0, 0.0),
        end: p(5.0, 5.0, 3.0),
        radius: 1.0,
        inner_radius: None,
    }
}

fn plate() -> Shape<Real> {
    cuboid([0.0; 3], [10.0, 10.0, 1.0])
}

fn outline(operation: Operation, shapes: &[&Shape<Real>]) -> Outline {
    Outline::Boolean {
        operation,
        operands: shapes
            .iter()
            .map(|shape| Outline::new(shape, Dimension::Three).unwrap())
            .collect(),
    }
}

fn face(shape: &Shape<Real>, name: &str) -> Surface {
    face_surface(shape, name, &Affine::IDENTITY).unwrap()
}

fn beveled(inner: Outline, cut: EdgeCut) -> Outline {
    Outline::Beveled {
        inner: Box::new(inner),
        cuts: vec![cut],
    }
}

fn holds(outline: &Outline, at: [Real; 3]) -> bool {
    outline.contains(&p(at[0], at[1], at[2]))
}

#[test]
fn a_fillet_fills_the_hollow_corner_where_a_rod_stands_on_a_plate() {
    let (plate, rod) = (plate(), rod());
    let inner = outline(Operation::Union, &[&plate, &rod]);
    let cut = EdgeCut::new(&inner, face(&plate, "z_max"), face(&rod, "side"), true, 0.5).unwrap();
    let outline = beveled(inner, cut);
    // The fillet's ball rolls at radius 1.5 from the axis, 1.5 high.
    for angle in [0.0, 1.0, 2.5, 4.0] {
        let at = |rho: Real, z: Real| {
            [
                5.0 + rho * Real::cos(angle),
                5.0 + rho * Real::sin(angle),
                z,
            ]
        };
        assert!(holds(&outline, at(1.2, 1.05)), "filled at {angle}");
        assert!(
            !holds(&outline, at(1.45, 1.45)),
            "past the fillet at {angle}"
        );
        assert!(holds(&outline, at(0.5, 2.0)), "the rod stays");
        assert!(holds(&outline, at(3.0, 0.5)), "the plate stays");
        assert!(
            !holds(&outline, at(3.0, 1.2)),
            "above the plate, away from the rod"
        );
    }
}

#[test]
fn a_faces_facets_end_on_the_fillet_without_gaps() {
    let (plate, rod) = (plate(), rod());
    let inner = outline(Operation::Union, &[&plate, &rod]);
    let cut = EdgeCut::new(&inner, face(&plate, "z_max"), face(&rod, "side"), true, 0.5).unwrap();
    let outline = beveled(inner, cut);
    let top: Vec<[[Real; 3]; 3]> = outline
        .facets(0.2)
        .iter()
        .filter(|facet| facet.corners.iter().all(|c| (c[2] - 1.0).abs() < 1e-9))
        .map(|facet| facet.corners)
        .collect();
    let covers = |t: &[[Real; 3]; 3], x: Real, y: Real| {
        let side =
            |a: [Real; 3], b: [Real; 3]| (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
        let s = [side(t[0], t[1]), side(t[1], t[2]), side(t[2], t[0])];
        s.iter().all(|&v| v >= -1e-12) || s.iter().all(|&v| v <= 1e-12)
    };
    // The plate's top reaches the fillet's foot, of radius 1.5, all round:
    // whole triangles kept or dropped along it would leave gaps there.
    for k in 0..90 {
        let angle = std::f64::consts::TAU * k as Real / 90.0;
        let (x, y) = (5.0 + 1.52 * angle.cos(), 5.0 + 1.52 * angle.sin());
        assert!(
            top.iter().any(|t| covers(t, x, y)),
            "a gap in the top at {angle:.3} rad"
        );
    }
}

#[test]
fn a_fillet_rounds_the_rim_of_a_hole_through_a_plate() {
    let (plate, rod) = (plate(), rod());
    let inner = outline(Operation::Subtract, &[&plate, &rod]);
    let cut = EdgeCut::new(&inner, face(&plate, "z_max"), face(&rod, "side"), true, 0.3).unwrap();
    assert!(cut.convex);
    let outline = beveled(inner, cut);
    let at = |rho: Real, z: Real| [5.0 + rho, 5.0, z];
    assert!(!holds(&outline, at(1.02, 0.98)), "the rim is rounded off");
    assert!(holds(&outline, at(1.2, 0.8)), "inside the fillet stays");
    assert!(!holds(&outline, at(0.5, 0.5)), "the hole stays empty");
    // The bottom rim is not beveled.
    assert!(holds(&outline, at(1.02, 0.02)));
}

#[test]
fn a_chamfer_cuts_a_hollow_corner_between_two_boxes() {
    let floor = cuboid([0.0; 3], [4.0, 4.0, 1.0]);
    let wall = cuboid([0.0; 3], [1.0, 4.0, 4.0]);
    let inner = outline(Operation::Union, &[&floor, &wall]);
    let cut = EdgeCut::new(
        &inner,
        face(&floor, "z_max"),
        face(&wall, "x_max"),
        false,
        0.5,
    )
    .unwrap();
    assert!(!cut.convex);
    let outline = beveled(inner, cut);
    assert!(holds(&outline, [1.1, 2.0, 1.1]));
    assert!(holds(&outline, [1.24, 2.0, 1.24]));
    assert!(!holds(&outline, [1.3, 2.0, 1.3]));
    assert!(!holds(&outline, [2.0, 2.0, 1.1]));
}

#[test]
fn a_fillet_of_one_box_edge_matches_a_rounded_box() {
    let block = cuboid([0.0; 3], [2.0, 2.0, 2.0]);
    let inner = outline(Operation::Union, &[&block]);
    let cut = EdgeCut::new(
        &inner,
        face(&block, "x_max"),
        face(&block, "z_max"),
        true,
        0.5,
    )
    .unwrap();
    let outline = beveled(inner, cut);
    assert!(!holds(&outline, [1.95, 1.0, 1.95]));
    assert!(holds(&outline, [1.8, 1.0, 1.8]));
    assert!(holds(&outline, [1.95, 1.0, 1.0]));
    // Its surface: two faces short by r each, a quarter rod, the two
    // end faces short of their corners.
    let r: Real = 0.5;
    let quarter = std::f64::consts::FRAC_PI_4;
    let expected = 24.0 - 2.0 * 2.0 * r + 2.0 * quarter * r * 2.0 - 2.0 * (r * r - quarter * r * r);
    let area: Real = outline.facets(0.02).iter().map(Facet::area).sum();
    assert!(
        (area - expected).abs() < 0.02 * expected,
        "{area} against {expected}"
    );
}

#[test]
fn faces_that_make_no_edge_are_refused_with_a_reason() {
    let (plate, rod) = (plate(), rod());
    let inner = outline(Operation::Union, &[&plate, &rod]);
    let reason = |a: Surface, b: Surface| EdgeCut::new(&inner, a, b, true, 0.2).unwrap_err();
    assert!(reason(face(&plate, "z_min"), face(&plate, "z_max")).contains("parallel"));
    // The rod's foot is inside the plate: no edge there.
    assert!(reason(face(&plate, "z_min"), face(&rod, "side")).contains("no edge"));
    assert!(reason(face(&plate, "x_max"), face(&rod, "side")).contains("across its axis"));
    let cone = Shape::Cone {
        start: p(0.0, 0.0, 0.0),
        end: p(0.0, 0.0, 1.0),
        radius: 1.0,
        end_radius: 0.5,
        inner_radius: None,
        inner_end_radius: None,
    };
    assert!(
        face_surface(&cone, "side", &Affine::IDENTITY)
            .unwrap_err()
            .contains("curved")
    );
    assert!(
        face_surface(&plate, "side", &Affine::IDENTITY)
            .unwrap_err()
            .contains("x_min")
    );
}

#[test]
fn a_moved_bevel_moves_with_its_boolean() {
    let (plate, rod) = (plate(), rod());
    let inner = outline(Operation::Subtract, &[&plate, &rod]);
    let cut = EdgeCut::new(&inner, face(&plate, "z_max"), face(&rod, "side"), true, 0.3).unwrap();
    let map = Affine {
        matrix: [[0.0, -2.0, 0.0], [2.0, 0.0, 0.0], [0.0, 0.0, 2.0]],
        offset: [1.0, 2.0, 3.0],
    };
    let moved = beveled(inner, cut).transformed(&map);
    let at = |rho: Real, z: Real| map.apply([5.0 + rho, 5.0, z]);
    assert!(!holds(&moved, at(1.02, 0.98)));
    assert!(holds(&moved, at(1.2, 0.8)));
}
