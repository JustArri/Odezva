//! A drawn board's zones and via fences: copper as regions, grown by a
//! clearance, and the points a fence's vias go at
//! ([design](../../../book/src/design/hf-pcb-editor.md)).

use crate::{
    Real,
    data::{
        node::FenceRows,
        object::{PathEnds, Shape, Vertex},
        regions::{self, Area, Set},
    },
};

/// A plane shape as areas whose union it is: a path as its segments and
/// joints, any other shape as one outline and its holes.
pub fn areas_of(shape: &Shape<Real>) -> Vec<Area> {
    let rings = super::drawn_board::loops(shape);
    if matches!(shape, Shape::Path { .. }) {
        return rings.into_iter().map(Area::of).collect();
    }
    let mut rings = rings.into_iter();
    let Some(outer) = rings.next() else {
        return Vec::new();
    };
    let mut area = Area::of(outer);
    area.holes = rings
        .map(|mut hole| {
            if regions::signed_area(&hole) > 0.0 {
                hole.reverse();
            }
            hole
        })
        .collect();
    vec![area]
}

/// The points within `by` of `shape`, as areas whose union they are: a
/// round-ended path widened, a circle's radius grown, any other shape
/// with a stadium along each edge.
pub fn grown_areas(shape: &Shape<Real>, by: Real) -> Vec<Area> {
    if by <= 0.0 {
        return areas_of(shape);
    }
    match shape {
        Shape::Path {
            points,
            width,
            ends: PathEnds::Round,
        } => areas_of(&Shape::Path {
            points: points.clone(),
            width: width + 2.0 * by,
            ends: PathEnds::Round,
        }),
        Shape::Circle { center, radius } => areas_of(&Shape::Circle {
            center: center.clone(),
            radius: radius + by,
        }),
        _ => areas_of(shape)
            .iter()
            .flat_map(|area| regions::grown(area, by))
            .collect(),
    }
}

/// The line of a path, as points with its arcs in short pieces.
pub fn centerline(shape: &Shape<Real>) -> Option<Vec<[Real; 2]>> {
    use crate::data::{
        geometry::Axis,
        shapes::{Outline, plane_profile},
    };
    let Ok(Outline::Trace {
        center,
        axes,
        pieces,
        ..
    }) = plane_profile(shape, [Axis::X, Axis::Y], "copper's")
    else {
        return None;
    };
    let mut points: Vec<[Real; 2]> = Vec::new();
    for piece in &pieces {
        let mut more = piece.polyline(8);
        if !points.is_empty() {
            more.remove(0);
        }
        points.extend(more);
    }
    Some(
        points
            .into_iter()
            .map(|q| {
                [
                    center[0] + axes[0][0] * q[0] + axes[0][1] * q[1],
                    center[1] + axes[1][0] * q[0] + axes[1][1] * q[1],
                ]
            })
            .collect(),
    )
}

/// How far `p` is from segment `a`–`b`.
fn segment_distance(p: [Real; 2], a: [Real; 2], b: [Real; 2]) -> Real {
    let d = [b[0] - a[0], b[1] - a[1]];
    let length = d[0] * d[0] + d[1] * d[1];
    let t = if length > 0.0 {
        (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p[0] - a[0] - t * d[0]).hypot(p[1] - a[1] - t * d[1])
}

/// How far `p` is from `area`: 0 inside it.
pub fn distance(area: &Area, p: [Real; 2]) -> Real {
    if area.contains(p) {
        return 0.0;
    }
    area.edges()
        .map(|[a, b]| segment_distance(p, a, b))
        .fold(Real::INFINITY, Real::min)
}

/// Whether `p` is inside `area` and at least `margin` from its edges.
pub fn inside_by(area: &Area, p: [Real; 2], margin: Real) -> bool {
    area.contains(p)
        && area
            .edges()
            .all(|[a, b]| segment_distance(p, a, b) >= margin * (1.0 - 1e-9))
}

/// Where a fence's vias go beside `line`: every `pitch` or a little less
/// from its first point to its last, `offset` to its left, its right or
/// both; a point nearer the line than `offset`, inside a bend, or nearer
/// the last one kept than half the spacing is left out.
pub fn fence_points(
    line: &[[Real; 2]],
    pitch: Real,
    offset: Real,
    rows: FenceRows,
) -> Vec<[Real; 2]> {
    let lengths: Vec<Real> = line
        .windows(2)
        .map(|pair| (pair[1][0] - pair[0][0]).hypot(pair[1][1] - pair[0][1]))
        .collect();
    let total: Real = lengths.iter().sum();
    if total <= 0.0 || pitch <= 0.0 {
        return Vec::new();
    }
    let count = ((total / pitch) - 1e-9).ceil().max(1.0) as usize;
    let step = total / count as Real;
    let sides: &[Real] = match rows {
        FenceRows::Both => &[1.0, -1.0],
        FenceRows::Left => &[1.0],
        FenceRows::Right => &[-1.0],
    };
    let near_line = |q: [Real; 2]| {
        line.windows(2)
            .map(|pair| segment_distance(q, pair[0], pair[1]))
            .fold(Real::INFINITY, Real::min)
    };
    let mut out = Vec::new();
    for &side in sides {
        let mut last: Option<[Real; 2]> = None;
        for k in 0..=count {
            let mut s = (k as Real * step).min(total);
            let mut segment = 0;
            while segment + 1 < lengths.len() && s > lengths[segment] {
                s -= lengths[segment];
                segment += 1;
            }
            let (a, b) = (line[segment], line[segment + 1]);
            let length = lengths[segment].max(1e-300);
            let t = [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
            let p = [a[0] + t[0] * s, a[1] + t[1] * s];
            let q = [p[0] - t[1] * offset * side, p[1] + t[0] * offset * side];
            if near_line(q) < offset * (1.0 - 1e-6) {
                continue;
            }
            if last.is_some_and(|l| (q[0] - l[0]).hypot(q[1] - l[1]) < step / 2.0) {
                continue;
            }
            last = Some(q);
            out.push(q);
        }
    }
    out
}

/// A thermal joint's spokes on a pad centered at `center`, `half` across
/// along its axes, turned `angle` radians: two bars through it along its
/// axes, `width` wide, reaching `reach` past its edges.
pub fn spokes(
    center: [Real; 2],
    half: [Real; 2],
    angle: Real,
    width: Real,
    reach: Real,
) -> Vec<Area> {
    let (sin, cos) = angle.sin_cos();
    let at = |u: Real, v: Real| [center[0] + cos * u - sin * v, center[1] + sin * u + cos * v];
    let w = width / 2.0;
    let (x, y) = (half[0] + reach, half[1] + reach);
    vec![
        Area::of(vec![at(-x, -w), at(x, -w), at(x, w), at(-x, w)]),
        Area::of(vec![at(-w, -y), at(w, -y), at(w, y), at(-w, y)]),
    ]
}

/// A zone's fill: where it is inside `region` and `board` and outside
/// `keep_out`, its parts narrower than `min_width` dropped, and then
/// `spokes` added where they stay clear of `blocked`.
pub fn fill(
    region: &[Area],
    board: &[Area],
    keep_out: &[Area],
    spokes: &[Area],
    blocked: &[Area],
    min_width: Option<Real>,
) -> Vec<Area> {
    let (region_set, board_set) = (Set::new(region.to_vec()), Set::new(board.to_vec()));
    let keep_set = Set::new(keep_out.to_vec());
    let mut given: Vec<&Area> = region.iter().chain(board).chain(keep_out).collect();
    let base = regions::boundary(&given, &|p| {
        region_set.contains(p) && board_set.contains(p) && !keep_set.contains(p)
    });
    let opened = match min_width {
        Some(width) => regions::opened(&base, width),
        None => base,
    };
    if spokes.is_empty() {
        return opened;
    }
    let (fill_set, spoke_set, blocked_set) = (
        Set::new(opened.clone()),
        Set::new(spokes.to_vec()),
        Set::new(blocked.to_vec()),
    );
    given = opened
        .iter()
        .chain(spokes)
        .chain(region)
        .chain(board)
        .chain(blocked)
        .collect();
    regions::boundary(&given, &|p| {
        fill_set.contains(p)
            || spoke_set.contains(p)
                && region_set.contains(p)
                && board_set.contains(p)
                && !blocked_set.contains(p)
    })
}

/// An area as a polygon with its holes.
pub fn polygon(area: &Area) -> Shape<Real> {
    let vertex = |p: &[Real; 2]| {
        Vertex::from(crate::data::geometry::Point {
            anchor: None,
            x: Some(p[0]),
            y: Some(p[1]),
            z: None,
        })
    };
    Shape::Polygon {
        points: area.outer.iter().map(vertex).collect(),
        holes: area
            .holes
            .iter()
            .map(|hole| hole.iter().map(vertex).collect())
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fence_puts_rows_beside_a_straight_line_end_to_end() {
        let line = [[0.0, 0.0], [10.0, 0.0]];
        let points = fence_points(&line, 3.0, 1.0, FenceRows::Both);
        // Four steps of 2.5 give five vias a side.
        assert_eq!(points.len(), 10);
        assert!(points.iter().all(|p| (p[1].abs() - 1.0).abs() < 1e-12));
        assert!((points[1][0] - 2.5).abs() < 1e-12);
        let left = fence_points(&line, 3.0, 1.0, FenceRows::Left);
        assert!(left.iter().all(|p| p[1] > 0.0));
    }

    #[test]
    fn a_fence_leaves_out_points_inside_a_bend() {
        let line = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]];
        let points = fence_points(&line, 1.0, 2.0, FenceRows::Left);
        assert!(points.iter().all(|&p| {
            line.windows(2)
                .all(|pair| segment_distance(p, pair[0], pair[1]) >= 2.0 - 1e-9)
        }));
        assert!(points.len() >= 14);
    }

    #[test]
    fn a_thermal_joint_keeps_its_gap_but_for_the_spokes() {
        let square = |x0: Real, y0: Real, x1: Real, y1: Real| {
            Area::of(vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]])
        };
        let region = [square(-5.0, -5.0, 5.0, 5.0)];
        let pad = square(-1.0, -1.0, 1.0, 1.0);
        let gap = regions::grown(&pad, 0.5);
        let bars = spokes([0.0, 0.0], [1.0, 1.0], 0.0, 0.4, 1.0);
        let out = fill(&region, &region, &gap, &bars, &[], None);
        let set = Set::new(out.clone());
        assert!(set.contains([1.3, 0.0]), "a spoke crosses the gap");
        assert!(!set.contains([1.3, 1.3]), "the gap stays beside it");
        assert!(set.contains([4.0, 4.0]));
        assert_eq!(out.len(), 1);
    }
}
