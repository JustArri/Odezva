//! A loft: the solid ruled between plane profiles across one axis, their
//! pieces matched one to one in the order written. Between two sections
//! each piece's start, middle and end run straight from one to the other,
//! so at any height a piece is the arc through the three, or a line where
//! they lie on one.

use crate::{
    Real,
    data::{
        contours::{Piece, arc_through, loops_contain, polygon_loops},
        geometry::{Axis, Point},
        object::{Shape, Vertex},
    },
};
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

/// A piece as a loft matches it: its start, its middle and its end.
type Triple = [[Real; 2]; 3];

/// A loft in its own coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct LoftSolid {
    pub axis: Axis,
    /// The profiles' two axes, in x, y, z order.
    pub plane: [Axis; 2],
    /// The sections' heights along `axis`, rising.
    pub heights: Vec<Real>,
    /// Each section's loops, the outline first, as triples.
    loops: Vec<Vec<Vec<Triple>>>,
    /// The turn at the last section, in radians; none at the first.
    pub twist: Real,
    /// Where the line of the twist crosses the profiles' plane.
    pub origin: [Real; 2],
}

/// A profile's loops, the outline then its holes, each counterclockwise
/// and starting at its first point: a box's four corners from `min`, a
/// circle's four quarters from 225°, where a box starts, a polygon's points with its arcs and
/// bevels. `plane` gives the profile's two axes.
pub fn profile_loops(profile: &Shape<Real>, plane: [Axis; 2]) -> Result<Vec<Vec<Piece>>, String> {
    let [a, b] = plane;
    let at = |p: &Point<Real>| {
        [
            p.get(a).copied().unwrap_or(0.0),
            p.get(b).copied().unwrap_or(0.0),
        ]
    };
    let loops = match profile {
        Shape::Box { min, max, bevels } => {
            if !bevels.is_empty() {
                return Err(
                    "a box with bevels has no corners to match: draw it as a polygon with \
                     fillets or chamfers"
                        .into(),
                );
            }
            let ([x0, z0], [x1, z1]) = (at(min), at(max));
            if x0 >= x1 || z0 >= z1 {
                return Err("a box whose min is not below its max".into());
            }
            let corners = [[x0, z0], [x1, z0], [x1, z1], [x0, z1]];
            vec![
                (0..4)
                    .map(|k| Piece::Line {
                        a: corners[k],
                        b: corners[(k + 1) % 4],
                    })
                    .collect(),
            ]
        }
        Shape::Circle { center, radius } => vec![
            (0..4)
                .map(|k| Piece::Arc {
                    center: at(center),
                    radius: *radius,
                    start: -3.0 * FRAC_PI_4 + k as Real * FRAC_PI_2,
                    sweep: FRAC_PI_2,
                })
                .collect(),
        ],
        Shape::Polygon { points, holes } => {
            let flat = |vertex: &Vertex<Real>| {
                let [x, z] = at(&Point::new(vertex.x, vertex.y, vertex.z));
                Vertex {
                    x: Some(x),
                    y: None,
                    z: Some(z),
                    through: vertex.through.as_ref().map(|through| {
                        let [x, z] = at(through);
                        Point::new(Some(x), None, Some(z))
                    }),
                    fillet: vertex.fillet,
                    chamfer: vertex.chamfer,
                    u: None,
                }
            };
            let points: Vec<_> = points.iter().map(flat).collect();
            let holes: Vec<Vec<_>> = holes
                .iter()
                .map(|hole| hole.iter().map(flat).collect())
                .collect();
            polygon_loops(&points, &holes)?
        }
        Shape::Ellipse { .. } => {
            return Err(
                "an ellipse is not made of arcs, so its points can't be matched: draw it as a \
                 polygon with a stretch"
                    .into(),
            );
        }
        Shape::Ring { .. } => {
            return Err(
                "a ring has no single outline to match: draw it as a circle, or as a polygon \
                 with a hole"
                    .into(),
            );
        }
        Shape::Path { .. } => {
            return Err("a path is a line, with no outline to match".into());
        }
        other => return Err(format!("a {} is not a plane shape", other.kind().name())),
    };
    Ok(loops.into_iter().map(counterclockwise).collect())
}

/// The loop turned counterclockwise, still starting at its first point.
fn counterclockwise(pieces: Vec<Piece>) -> Vec<Piece> {
    let ring: Vec<[Real; 2]> = pieces
        .iter()
        .flat_map(|piece| [piece.start(), piece.middle()])
        .collect();
    let twice_area: Real = (0..ring.len())
        .map(|i| {
            let (p, q) = (ring[i], ring[(i + 1) % ring.len()]);
            p[0] * q[1] - q[0] * p[1]
        })
        .sum();
    if twice_area >= 0.0 {
        return pieces;
    }
    pieces
        .into_iter()
        .rev()
        .map(|piece| match piece {
            Piece::Line { a, b } => Piece::Line { a: b, b: a },
            Piece::Arc {
                center,
                radius,
                start,
                sweep,
            } => Piece::Arc {
                center,
                radius,
                start: start + sweep,
                sweep: -sweep,
            },
        })
        .collect()
}

fn triple(piece: &Piece) -> Triple {
    [piece.start(), piece.middle(), piece.end()]
}

/// The piece from the start of a triple through its middle to its end.
fn rebuilt([start, middle, end]: Triple) -> Piece {
    arc_through(start, middle, end).unwrap_or(Piece::Line { a: start, b: end })
}

fn lerp(a: [Real; 2], b: [Real; 2], t: Real) -> [Real; 2] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

/// The point a fraction `s` along a piece.
pub fn piece_at(piece: &Piece, s: Real) -> [Real; 2] {
    match *piece {
        Piece::Line { a, b } => lerp(a, b, s),
        Piece::Arc {
            center,
            radius,
            start,
            sweep,
        } => {
            let t = start + sweep * s;
            [center[0] + radius * t.cos(), center[1] + radius * t.sin()]
        }
    }
}

/// A piece's length.
pub fn piece_length(piece: &Piece) -> Real {
    match *piece {
        Piece::Line { a, b } => (b[0] - a[0]).hypot(b[1] - a[1]),
        Piece::Arc { radius, sweep, .. } => radius * sweep.abs(),
    }
}

impl LoftSolid {
    /// The loft through `sections`, each a height and its loops; they
    /// must rise and match, loop for loop and piece for piece.
    pub fn new(
        axis: Axis,
        plane: [Axis; 2],
        sections: Vec<(Real, Vec<Vec<Piece>>)>,
        twist: Real,
        origin: [Real; 2],
    ) -> Result<LoftSolid, String> {
        if sections.len() < 2 {
            return Err(format!(
                "a loft needs two sheets at least; it has {}",
                sections.len()
            ));
        }
        for k in 1..sections.len() {
            if sections[k].0 <= sections[k - 1].0 {
                return Err(format!(
                    "its sheets must rise along {}: sheet {k} does not lie above sheet {}",
                    axis.name(),
                    k - 1
                ));
            }
        }
        let first = &sections[0].1;
        for (k, (_, loops)) in sections.iter().enumerate().skip(1) {
            if loops.len() != first.len() {
                return Err(format!(
                    "its sheets' points must match: sheet {k} has {} holes, sheet 0 {}",
                    loops.len() - 1,
                    first.len() - 1
                ));
            }
            for (l, (lop, start)) in loops.iter().zip(first).enumerate() {
                if lop.len() != start.len() {
                    let what = if l == 0 {
                        "outline".to_owned()
                    } else {
                        format!("hole {}", l - 1)
                    };
                    return Err(format!(
                        "its sheets' points must match: sheet {k}'s {what} has {} edges, sheet \
                         0's {}",
                        lop.len(),
                        start.len()
                    ));
                }
            }
        }
        let (heights, loops) = sections
            .into_iter()
            .map(|(height, loops)| {
                (
                    height,
                    loops
                        .iter()
                        .map(|pieces| pieces.iter().map(triple).collect())
                        .collect(),
                )
            })
            .unzip();
        Ok(LoftSolid {
            axis,
            plane,
            heights,
            loops,
            twist,
            origin,
        })
    }

    /// The section's loops at `height`, before the twist; `None` past its
    /// ends.
    pub fn loops_at(&self, height: Real) -> Option<Vec<Vec<Piece>>> {
        let last = self.heights.len() - 1;
        if height < self.heights[0] || height > self.heights[last] {
            return None;
        }
        let k = self
            .heights
            .windows(2)
            .position(|pair| height <= pair[1])
            .unwrap_or(last - 1);
        let t = (height - self.heights[k]) / (self.heights[k + 1] - self.heights[k]);
        Some(
            self.loops[k]
                .iter()
                .zip(&self.loops[k + 1])
                .map(|(low, high)| {
                    low.iter()
                        .zip(high)
                        .map(|(a, b)| rebuilt(std::array::from_fn(|i| lerp(a[i], b[i], t))))
                        .collect()
                })
                .collect(),
        )
    }

    /// Section `k`'s loops, before the twist.
    pub fn section(&self, k: usize) -> Vec<Vec<Piece>> {
        self.loops[k]
            .iter()
            .map(|pieces| pieces.iter().map(|&triple| rebuilt(triple)).collect())
            .collect()
    }

    /// The radii of the sections' arcs.
    pub fn arc_radii(&self) -> Vec<Real> {
        (0..self.heights.len())
            .flat_map(|k| self.section(k).into_iter().flatten())
            .filter_map(|piece| match piece {
                Piece::Arc { radius, .. } => Some(radius),
                Piece::Line { .. } => None,
            })
            .collect()
    }

    /// The twist's turn at `height`, in radians.
    pub fn turn(&self, height: Real) -> Real {
        let (low, high) = (self.heights[0], self.heights[self.heights.len() - 1]);
        self.twist * (height - low) / (high - low)
    }

    /// `q` of the profiles' plane turned by `angle` about the origin.
    pub fn turned(&self, q: [Real; 2], angle: Real) -> [Real; 2] {
        let (sin, cos) = angle.sin_cos();
        let d = [q[0] - self.origin[0], q[1] - self.origin[1]];
        [
            self.origin[0] + cos * d[0] - sin * d[1],
            self.origin[1] + sin * d[0] + cos * d[1],
        ]
    }

    /// The point at `q` of the plane, at `height`.
    pub fn lift(&self, q: [Real; 2], height: Real) -> [Real; 3] {
        let mut p = [0.0; 3];
        p[self.axis.index()] = height;
        p[self.plane[0].index()] = q[0];
        p[self.plane[1].index()] = q[1];
        p
    }

    pub fn contains(&self, p: [Real; 3]) -> bool {
        let height = p[self.axis.index()];
        let Some(loops) = self.loops_at(height) else {
            return false;
        };
        let q = self.turned(
            [p[self.plane[0].index()], p[self.plane[1].index()]],
            -self.turn(height),
        );
        let scale = q[0].abs().max(q[1].abs()).max(Real::MIN_POSITIVE);
        loops_contain(&loops, q, 1e-12 * scale)
    }

    /// The box around it: its sections, and enough heights between them
    /// that a piece that bulges or a twist that turns is taken in.
    pub fn bounds(&self) -> ([Real; 3], [Real; 3]) {
        let mut low = [Real::INFINITY; 3];
        let mut high = [Real::NEG_INFINITY; 3];
        const STEPS: usize = 32;
        for pair in self.heights.windows(2) {
            for i in 0..=STEPS {
                let height = pair[0] + (pair[1] - pair[0]) * i as Real / STEPS as Real;
                let loops = self.loops_at(height).expect("between its ends");
                let angle = self.turn(height);
                // The rows that read the turned plane's two axes.
                let (sin, cos) = angle.sin_cos();
                let rows = [[cos, -sin], [sin, cos]];
                for piece in loops.iter().flatten() {
                    for row in rows {
                        for q in piece.extremes(row) {
                            let p = self.lift(self.turned(q, angle), height);
                            for axis in 0..3 {
                                low[axis] = low[axis].min(p[axis]);
                                high[axis] = high[axis].max(p[axis]);
                            }
                        }
                    }
                }
            }
        }
        // Between the steps a twist turns a point on along its circle, by
        // up to its chord's sagitta further.
        if self.twist != 0.0 {
            let step = (self.twist / (STEPS * (self.heights.len() - 1)) as Real).abs();
            let reach = self
                .plane
                .map(|axis| {
                    let i = axis.index();
                    let o = self.origin[if axis == self.plane[0] { 0 } else { 1 }];
                    (high[i] - o).abs().max((low[i] - o).abs())
                })
                .iter()
                .fold(0.0, |a: Real, b| a.hypot(*b))
                * (1.0 - (step / 2.0).cos());
            for axis in self.plane {
                low[axis.index()] -= reach;
                high[axis.index()] += reach;
            }
        }
        (low, high)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    fn rectangle(w: Real, h: Real) -> Vec<Vec<Piece>> {
        profile_loops(
            &Shape::Box {
                min: Point::new(Some(-w / 2.0), Some(-h / 2.0), None),
                max: Point::new(Some(w / 2.0), Some(h / 2.0), None),
                bevels: Vec::new(),
            },
            [Axis::X, Axis::Y],
        )
        .unwrap()
    }

    #[test]
    fn a_rectangle_lofts_into_a_circle_through_rounder_sides() {
        let circle = profile_loops(
            &Shape::Circle {
                center: Point::new(Some(0.0), Some(0.0), None),
                radius: 1.0,
            },
            [Axis::X, Axis::Y],
        )
        .unwrap();
        let loft = LoftSolid::new(
            Axis::Z,
            [Axis::X, Axis::Y],
            vec![(0.0, rectangle(2.0, 2.0)), (1.0, circle)],
            0.0,
            [0.0, 0.0],
        )
        .unwrap();
        // The corners shrink in: (1, 1) at the start, on the circle at the
        // end, halfway between in the middle.
        let corner = 1.0 + (Real::sqrt(0.5) - 1.0) / 2.0;
        assert!(loft.contains([corner - 1e-6, corner - 1e-6, 0.5]));
        assert!(!loft.contains([corner + 1e-6, corner + 1e-6, 0.5]));
        // A side's middle bulges from 1 to the circle's 1, through more.
        assert!(loft.contains([0.0, 0.999, 0.5]));
        assert!(!loft.contains([0.0, 1.2, 0.5]));
        assert!(loft.contains([0.99, 0.99, 0.0]));
        assert!(!loft.contains([0.8, 0.8, 1.0]));
        assert!(!loft.contains([0.0, 0.0, 1.01]));
        let (low, high) = loft.bounds();
        assert!((low[2] - 0.0).abs() < 1e-12 && (high[2] - 1.0).abs() < 1e-12);
        assert!(high[0] >= 1.0 && high[0] < 1.0 + 1e-9);
    }

    #[test]
    fn a_twist_turns_the_section_evenly_with_height() {
        let loft = LoftSolid::new(
            Axis::Z,
            [Axis::X, Axis::Y],
            vec![(0.0, rectangle(4.0, 1.0)), (2.0, rectangle(4.0, 1.0))],
            PI / 2.0,
            [0.0, 0.0],
        )
        .unwrap();
        assert!(loft.contains([1.9, 0.0, 0.0]));
        assert!(!loft.contains([0.0, 1.9, 0.0]));
        assert!(loft.contains([0.0, 1.9, 2.0]));
        assert!(!loft.contains([1.9, 0.0, 2.0]));
        // A quarter of the way, a turn of 45°.
        let d = 1.9 * Real::sqrt(0.5);
        assert!(loft.contains([d, d, 1.0]));
        assert!(!loft.contains([d, -d, 1.0]));
        let (low, high) = loft.bounds();
        assert!(high[1] >= 2.0 - 1e-9 && low[0] <= -2.0 + 1e-9);
    }

    #[test]
    fn sheets_must_rise_and_match_and_clockwise_ones_turn_around() {
        let square = rectangle(1.0, 1.0);
        let rise = LoftSolid::new(
            Axis::Z,
            [Axis::X, Axis::Y],
            vec![(1.0, square.clone()), (0.0, square.clone())],
            0.0,
            [0.0, 0.0],
        );
        assert!(rise.unwrap_err().contains("must rise"));
        let triangle = profile_loops(
            &Shape::polygon([
                Point::new(Some(0.0), Some(0.0), None),
                Point::new(Some(0.0), Some(1.0), None),
                Point::new(Some(1.0), Some(0.0), None),
            ]),
            [Axis::X, Axis::Y],
        )
        .unwrap();
        // Clockwise as written: reversed, from its first point.
        assert_eq!(triangle[0][0].start(), [0.0, 0.0]);
        assert_eq!(triangle[0][0].end(), [1.0, 0.0]);
        let count = LoftSolid::new(
            Axis::Z,
            [Axis::X, Axis::Y],
            vec![(0.0, square), (1.0, triangle)],
            0.0,
            [0.0, 0.0],
        );
        assert!(count.unwrap_err().contains("3 edges, sheet 0's 4"));
        let ellipse = profile_loops(
            &Shape::Ellipse {
                center: Point::new(Some(0.0), Some(0.0), None),
                radii: crate::data::object::Radii { x: 1.0, z: 2.0 },
            },
            [Axis::X, Axis::Y],
        );
        assert!(ellipse.unwrap_err().contains("stretch"));
    }
}
