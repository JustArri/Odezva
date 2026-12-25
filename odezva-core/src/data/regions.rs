//! Plane regions as polygons with holes, and the region a rule picks out
//! of them: a zone's fill, which keeps its clearance from other copper.
//!
//! [`boundary`] splits every edge of the given areas where it meets
//! another, keeps a piece where the rule holds on one side of it and not
//! on the other, and joins the kept pieces into loops. The rule is any
//! test of a point, so unions, differences and their mixes are one call,
//! and edges that lie on one another, as a zone's on the board's, are one
//! edge.

use crate::Real;
use std::collections::HashMap;

/// A closed loop of points, the last joined to the first.
pub type Ring = Vec<[Real; 2]>;

/// A polygon: its outline counterclockwise and its holes clockwise.
#[derive(Debug, Clone, PartialEq)]
pub struct Area {
    pub outer: Ring,
    pub holes: Vec<Ring>,
}

/// Points per full turn of a circle.
const TURN: usize = 48;

/// The signed area of a ring: positive counterclockwise.
pub fn signed_area(ring: &[[Real; 2]]) -> Real {
    let n = ring.len();
    (0..n)
        .map(|k| {
            let (a, b) = (ring[k], ring[(k + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<Real>()
        / 2.0
}

/// Whether `p` is inside `ring`, by crossings.
pub fn ring_contains(ring: &[[Real; 2]], p: [Real; 2]) -> bool {
    let n = ring.len();
    let mut inside = false;
    for k in 0..n {
        let (a, b) = (ring[k], ring[(k + 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            if p[0] < x {
                inside = !inside;
            }
        }
    }
    inside
}

impl Area {
    /// A polygon of `outer`, turned counterclockwise.
    pub fn of(mut outer: Ring) -> Self {
        if signed_area(&outer) < 0.0 {
            outer.reverse();
        }
        Area {
            outer,
            holes: Vec::new(),
        }
    }

    pub fn contains(&self, p: [Real; 2]) -> bool {
        ring_contains(&self.outer, p) && !self.holes.iter().any(|hole| ring_contains(hole, p))
    }

    /// Every edge of its outline and holes.
    pub fn edges(&self) -> impl Iterator<Item = [[Real; 2]; 2]> + '_ {
        std::iter::once(&self.outer)
            .chain(&self.holes)
            .flat_map(|ring| (0..ring.len()).map(move |k| [ring[k], ring[(k + 1) % ring.len()]]))
    }

    fn bounds(&self) -> [Real; 4] {
        bounds_of(self.outer.iter())
    }

    pub fn area(&self) -> Real {
        signed_area(&self.outer).abs()
            - self
                .holes
                .iter()
                .map(|h| signed_area(h).abs())
                .sum::<Real>()
    }
}

fn bounds_of<'a>(points: impl Iterator<Item = &'a [Real; 2]>) -> [Real; 4] {
    points.fold(
        [
            Real::INFINITY,
            Real::INFINITY,
            Real::NEG_INFINITY,
            Real::NEG_INFINITY,
        ],
        |b, p| {
            [
                b[0].min(p[0]),
                b[1].min(p[1]),
                b[2].max(p[0]),
                b[3].max(p[1]),
            ]
        },
    )
}

/// A union of areas, with each one's box to skip it quickly.
#[derive(Debug, Clone, Default)]
pub struct Set {
    areas: Vec<(Area, [Real; 4])>,
}

impl Set {
    pub fn new(areas: impl IntoIterator<Item = Area>) -> Self {
        let mut set = Set::default();
        set.extend(areas);
        set
    }

    pub fn extend(&mut self, areas: impl IntoIterator<Item = Area>) {
        self.areas.extend(areas.into_iter().map(|area| {
            let bounds = area.bounds();
            (area, bounds)
        }));
    }

    pub fn contains(&self, p: [Real; 2]) -> bool {
        self.areas.iter().any(|(area, b)| {
            p[0] >= b[0] && p[0] <= b[2] && p[1] >= b[1] && p[1] <= b[3] && area.contains(p)
        })
    }

    pub fn areas(&self) -> impl Iterator<Item = &Area> {
        self.areas.iter().map(|(area, _)| area)
    }

    pub fn is_empty(&self) -> bool {
        self.areas.is_empty()
    }
}

/// A circle as a polygon with its corners on it: never past the lines
/// that touch it, so a clearance's rounded corner leaves no notch beside
/// a straight edge it meets.
pub fn circle(center: [Real; 2], radius: Real) -> Ring {
    let r = radius;
    (0..TURN)
        .map(|k| {
            let t = std::f64::consts::TAU * k as Real / TURN as Real;
            [center[0] + r * t.cos(), center[1] + r * t.sin()]
        })
        .collect()
}

/// The points within `radius` of the segment from `a` to `b`, as a
/// polygon, counterclockwise, its caps' corners on their circles.
pub fn stadium(a: [Real; 2], b: [Real; 2], radius: Real) -> Ring {
    let length = (b[0] - a[0]).hypot(b[1] - a[1]);
    if length < 1e-15 {
        return circle(a, radius);
    }
    let r = radius;
    let along = (b[1] - a[1]).atan2(b[0] - a[0]);
    let half = TURN / 2;
    let cap = |center: [Real; 2], from: Real| {
        (0..=half).map(move |k| {
            let t = from + std::f64::consts::PI * k as Real / half as Real;
            [center[0] + r * t.cos(), center[1] + r * t.sin()]
        })
    };
    let quarter = std::f64::consts::FRAC_PI_2;
    cap(b, along - quarter)
        .chain(cap(a, along + quarter))
        .collect()
}

/// `area` grown by `radius`: it and a stadium along each of its edges.
pub fn grown(area: &Area, radius: Real) -> Vec<Area> {
    let mut out = vec![area.clone()];
    if radius > 0.0 {
        out.extend(area.edges().map(|[a, b]| Area::of(stadium(a, b, radius))));
    }
    out
}

/// The loops around where `inside` holds, from the edges of `areas`: the
/// rule's boundary lies on them. Outlines come counterclockwise, holes
/// clockwise, each hole with the outline around it.
pub fn boundary(areas: &[&Area], inside: &dyn Fn([Real; 2]) -> bool) -> Vec<Area> {
    let mut segments: Vec<[[Real; 2]; 2]> = areas
        .iter()
        .flat_map(|area| area.edges())
        .filter(|[a, b]| a != b)
        .collect();
    if segments.is_empty() {
        return Vec::new();
    }
    let all = bounds_of(segments.iter().flatten());
    let scale = (all[2] - all[0]).hypot(all[3] - all[1]).max(1e-30);
    let tol = scale * 1e-10;
    let near = scale * 1e-9;
    let key = |p: [Real; 2]| ((p[0] / tol).round() as i64, (p[1] / tol).round() as i64);

    // Where each segment is cut: by every crossing, and every end of
    // another lying on it.
    let boxes: Vec<[Real; 4]> = segments
        .iter()
        .map(|s| {
            [
                s[0][0].min(s[1][0]) - near,
                s[0][1].min(s[1][1]) - near,
                s[0][0].max(s[1][0]) + near,
                s[0][1].max(s[1][1]) + near,
            ]
        })
        .collect();
    let mut order: Vec<usize> = (0..segments.len()).collect();
    order.sort_by(|&i, &j| boxes[i][0].total_cmp(&boxes[j][0]));
    let mut cuts: Vec<Vec<Real>> = vec![Vec::new(); segments.len()];
    for (n, &i) in order.iter().enumerate() {
        for &j in &order[n + 1..] {
            if boxes[j][0] > boxes[i][2] {
                break;
            }
            if boxes[j][1] > boxes[i][3] || boxes[j][3] < boxes[i][1] {
                continue;
            }
            let ([p, p2], [q, q2]) = (segments[i], segments[j]);
            let r = [p2[0] - p[0], p2[1] - p[1]];
            let s = [q2[0] - q[0], q2[1] - q[1]];
            let cross = r[0] * s[1] - r[1] * s[0];
            let (lr, ls) = (r[0].hypot(r[1]), s[0].hypot(s[1]));
            // Where a point lies along a segment, and how far off it.
            let along = |o: [Real; 2], d: [Real; 2], l: Real, x: [Real; 2]| {
                let v = [x[0] - o[0], x[1] - o[1]];
                (
                    (v[0] * d[0] + v[1] * d[1]) / (l * l),
                    (v[0] * d[1] - v[1] * d[0]).abs() / l,
                )
            };
            for (x, own, d, l, other) in [
                (q, p, r, lr, i),
                (q2, p, r, lr, i),
                (p, q, s, ls, j),
                (p2, q, s, ls, j),
            ] {
                let (t, off) = along(own, d, l, x);
                if off <= near && t > 0.0 && t < 1.0 {
                    cuts[other].push(t);
                }
            }
            if cross.abs() > 1e-12 * lr * ls {
                let w = [q[0] - p[0], q[1] - p[1]];
                let t = (w[0] * s[1] - w[1] * s[0]) / cross;
                let u = (w[0] * r[1] - w[1] * r[0]) / cross;
                if t > 0.0 && t < 1.0 && u > 0.0 && u < 1.0 {
                    cuts[i].push(t);
                    cuts[j].push(u);
                }
            }
        }
    }

    // The pieces between cuts, each once whichever way it ran.
    let mut pieces: std::collections::HashSet<((i64, i64), (i64, i64))> =
        std::collections::HashSet::new();
    // Each point as first found, not as its key rounds it.
    let mut found: HashMap<(i64, i64), [Real; 2]> = HashMap::new();
    for (k, [a, b]) in segments.drain(..).enumerate() {
        let mut ts = std::mem::take(&mut cuts[k]);
        ts.push(0.0);
        ts.push(1.0);
        ts.sort_by(Real::total_cmp);
        let point = |t: Real| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        let keys: Vec<(i64, i64)> = ts
            .iter()
            .map(|&t| {
                let p = if t == 0.0 {
                    a
                } else if t == 1.0 {
                    b
                } else {
                    point(t)
                };
                let k = key(p);
                found.entry(k).or_insert(p);
                k
            })
            .collect();
        for pair in keys.windows(2) {
            if pair[0] != pair[1] {
                let (u, v) = if pair[0] < pair[1] {
                    (pair[0], pair[1])
                } else {
                    (pair[1], pair[0])
                };
                pieces.insert((u, v));
            }
        }
    }

    let at = |k: (i64, i64)| found[&k];
    // A piece is kept, turned so the region is on its left, where the rule
    // holds on one side of it only.
    let step = scale * 1e-7;
    let mut kept: Vec<((i64, i64), (i64, i64))> = Vec::new();
    for &(u, v) in &pieces {
        let (a, b) = (at(u), at(v));
        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
        let n = [-(b[1] - a[1]) / length, (b[0] - a[0]) / length];
        let m = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let left = inside([m[0] + step * n[0], m[1] + step * n[1]]);
        let right = inside([m[0] - step * n[0], m[1] - step * n[1]]);
        match (left, right) {
            (true, false) => kept.push((u, v)),
            (false, true) => kept.push((v, u)),
            _ => {}
        }
    }
    kept.sort();

    // Loops: at a point where several pieces leave, the one turning most
    // to the left, so that loops touching at a point stay apart.
    let mut leaving: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (k, &(u, _)) in kept.iter().enumerate() {
        leaving.entry(u).or_default().push(k);
    }
    let mut used = vec![false; kept.len()];
    let mut rings: Vec<Ring> = Vec::new();
    for first in 0..kept.len() {
        if used[first] {
            continue;
        }
        let mut ring = Vec::new();
        let mut current = first;
        loop {
            used[current] = true;
            let (u, v) = kept[current];
            ring.push(at(u));
            let (a, b) = (at(u), at(v));
            let d_in = [b[0] - a[0], b[1] - a[1]];
            let next = leaving.get(&v).and_then(|options| {
                options
                    .iter()
                    .copied()
                    .filter(|&k| !used[k])
                    .max_by(|&i, &j| {
                        let turn = |k: usize| {
                            let c = at(kept[k].1);
                            let d = [c[0] - b[0], c[1] - b[1]];
                            (d_in[0] * d[1] - d_in[1] * d[0]).atan2(d_in[0] * d[0] + d_in[1] * d[1])
                        };
                        turn(i).total_cmp(&turn(j))
                    })
            });
            match next {
                Some(k) => current = k,
                None => break,
            }
        }
        let ring = simplified(ring, near);
        if ring.len() >= 3 && signed_area(&ring).abs() > near * near {
            rings.push(ring);
        }
    }

    // Holes go in the smallest outline around them.
    let (mut outers, holes): (Vec<Ring>, Vec<Ring>) =
        rings.into_iter().partition(|ring| signed_area(ring) > 0.0);
    outers.sort_by(|a, b| signed_area(a).total_cmp(&signed_area(b)));
    let mut areas: Vec<Area> = outers
        .into_iter()
        .map(|outer| Area {
            outer,
            holes: Vec::new(),
        })
        .collect();
    for hole in holes {
        // A point just beside the hole, in the region around it.
        let (a, b) = (hole[0], hole[1]);
        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
        let probe = [
            (a[0] + b[0]) / 2.0 - (b[1] - a[1]) / length * step,
            (a[1] + b[1]) / 2.0 + (b[0] - a[0]) / length * step,
        ];
        if let Some(area) = areas
            .iter_mut()
            .find(|area| ring_contains(&area.outer, probe))
        {
            area.holes.push(hole);
        }
    }
    areas
}

/// `ring` without points on a straight line between their neighbors.
fn simplified(mut ring: Ring, near: Real) -> Ring {
    let mut changed = true;
    while changed && ring.len() > 3 {
        changed = false;
        let n = ring.len();
        for k in 0..n {
            let (a, b, c) = (ring[(k + n - 1) % n], ring[k], ring[(k + 1) % n]);
            let ac = [c[0] - a[0], c[1] - a[1]];
            let length = ac[0].hypot(ac[1]);
            let off = if length > 0.0 {
                ((b[0] - a[0]) * ac[1] - (b[1] - a[1]) * ac[0]).abs() / length
            } else {
                0.0
            };
            let between = (b[0] - a[0]) * ac[0] + (b[1] - a[1]) * ac[1] >= 0.0
                && (c[0] - b[0]) * ac[0] + (c[1] - b[1]) * ac[1] >= 0.0;
            if off <= near && between {
                ring.remove(k);
                changed = true;
                break;
            }
        }
    }
    ring
}

/// `areas` with the parts narrower than `width` taken away, as a fill
/// drops its slivers: shrunk by half of it, then grown back inside them.
pub fn opened(areas: &[Area], width: Real) -> Vec<Area> {
    if width <= 0.0 || areas.is_empty() {
        return areas.to_vec();
    }
    let half = width / 2.0;
    let fill = Set::new(areas.iter().cloned());
    let rim = Set::new(areas.iter().flat_map(|area| {
        area.edges()
            .map(|[a, b]| Area::of(stadium(a, b, half)))
            .collect::<Vec<_>>()
    }));
    let mut given: Vec<&Area> = areas.iter().collect();
    given.extend(rim.areas());
    let shrunk = boundary(&given, &|p| fill.contains(p) && !rim.contains(p));
    let back = Set::new(shrunk.iter().flat_map(|area| grown(area, half)));
    let mut given: Vec<&Area> = areas.iter().collect();
    given.extend(back.areas());
    boundary(&given, &|p| fill.contains(p) && back.contains(p))
}

/// One loop of `area` for drawing: each hole joined to the outline by a
/// cut there and back, as KiCad stores fills.
pub fn fractured(area: &Area) -> Ring {
    let mut ring = area.outer.clone();
    let mut holes = area.holes.clone();
    // The rightmost holes first, so each cut reaches the outline.
    holes.sort_by(|a, b| {
        let right = |h: &Ring| h.iter().map(|p| p[0]).fold(Real::NEG_INFINITY, Real::max);
        right(b).total_cmp(&right(a))
    });
    for (index, hole) in holes.iter().enumerate() {
        let (start, &h) = hole
            .iter()
            .enumerate()
            .max_by(|a, b| a.1[0].total_cmp(&b.1[0]))
            .expect("a hole has points");
        let crosses = |a: [Real; 2], b: [Real; 2], ring: &[[Real; 2]]| {
            (0..ring.len()).any(|k| {
                let (p, q) = (ring[k], ring[(k + 1) % ring.len()]);
                if p == a || q == a || p == b || q == b {
                    return false;
                }
                let side = |o: [Real; 2], d: [Real; 2], x: [Real; 2]| {
                    (d[0] - o[0]) * (x[1] - o[1]) - (d[1] - o[1]) * (x[0] - o[0])
                };
                side(a, b, p) * side(a, b, q) < 0.0 && side(p, q, a) * side(p, q, b) < 0.0
            })
        };
        let mut candidates: Vec<usize> = (0..ring.len()).collect();
        candidates.sort_by(|&i, &j| {
            let d = |k: usize| (ring[k][0] - h[0]).hypot(ring[k][1] - h[1]);
            d(i).total_cmp(&d(j))
        });
        let Some(&to) = candidates.iter().find(|&&k| {
            let v = ring[k];
            !crosses(h, v, &ring) && !holes[index..].iter().any(|other| crosses(h, v, other))
        }) else {
            continue;
        };
        let mut spliced = ring[..=to].to_vec();
        spliced.extend(hole[start..].iter().chain(&hole[..start]));
        spliced.push(h);
        spliced.extend_from_slice(&ring[to..]);
        ring = spliced;
    }
    ring
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x0: Real, y0: Real, x1: Real, y1: Real) -> Area {
        Area::of(vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]])
    }

    fn total(areas: &[Area]) -> Real {
        areas.iter().map(Area::area).sum()
    }

    #[test]
    fn a_square_less_another_inside_is_one_with_a_hole() {
        let (a, b) = (square(0.0, 0.0, 4.0, 4.0), square(1.0, 1.0, 2.0, 2.0));
        let out = boundary(&[&a, &b], &|p| a.contains(p) && !b.contains(p));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].holes.len(), 1);
        assert!((total(&out) - 15.0).abs() < 1e-9);
        assert_eq!(out[0].outer.len(), 4);
    }

    #[test]
    fn overlapping_and_touching_squares_join() {
        let (a, b) = (square(0.0, 0.0, 2.0, 2.0), square(1.0, 1.0, 3.0, 3.0));
        let out = boundary(&[&a, &b], &|p| a.contains(p) || b.contains(p));
        assert_eq!(out.len(), 1);
        assert!((total(&out) - 7.0).abs() < 1e-9);
        // Sharing a side: one rectangle.
        let c = square(2.0, 0.0, 5.0, 2.0);
        let out = boundary(&[&a, &c], &|p| a.contains(p) || c.contains(p));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].outer.len(), 4);
        assert!((total(&out) - 10.0).abs() < 1e-9);
        // Touching at a corner: two loops.
        let d = square(2.0, 2.0, 3.0, 3.0);
        let out = boundary(&[&a, &d], &|p| a.contains(p) || d.contains(p));
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn a_strip_across_cuts_a_square_in_two() {
        let (a, b) = (square(0.0, 0.0, 4.0, 4.0), square(-1.0, 1.0, 5.0, 2.0));
        let out = boundary(&[&a, &b], &|p| a.contains(p) && !b.contains(p));
        assert_eq!(out.len(), 2);
        assert!((total(&out) - 12.0).abs() < 1e-9);
    }

    #[test]
    fn a_grown_square_has_round_corners_outside_it() {
        let a = square(0.0, 0.0, 2.0, 2.0);
        let set = Set::new(grown(&a, 0.5));
        assert!(set.contains([-0.45, 1.0]));
        assert!(set.contains([-0.34, -0.34]));
        assert!(!set.contains([-0.4, -0.4]));
        let parts = grown(&a, 0.5);
        let refs: Vec<&Area> = parts.iter().collect();
        let out = boundary(&refs, &|p| set.contains(p));
        assert_eq!(out.len(), 1);
        let exact = 4.0 + 4.0 * 2.0 * 0.5 + std::f64::consts::PI * 0.25;
        assert!((total(&out) - exact).abs() < 0.01, "{}", total(&out));
    }

    #[test]
    fn opening_drops_a_neck_narrower_than_the_width() {
        // Two squares joined by a neck 0.2 wide.
        let (a, b, neck) = (
            square(0.0, 0.0, 2.0, 2.0),
            square(3.0, 0.0, 5.0, 2.0),
            square(2.0, 0.9, 3.0, 1.1),
        );
        let joined = boundary(&[&a, &b, &neck], &|p| {
            a.contains(p) || b.contains(p) || neck.contains(p)
        });
        assert_eq!(joined.len(), 1);
        let open = opened(&joined, 0.5);
        assert_eq!(open.len(), 2);
        // Opening rounds the squares' corners to half the width.
        let rounded = 8.0 - 8.0 * (4.0 - std::f64::consts::PI) / 4.0 * 0.25 * 0.25;
        assert!((total(&open) - rounded).abs() < 0.02, "{}", total(&open));
        // A neck wider than the width stays.
        assert_eq!(opened(&joined, 0.1).len(), 1);
    }

    #[test]
    fn a_fractured_area_keeps_its_hole_by_a_cut() {
        let (a, b) = (square(0.0, 0.0, 4.0, 4.0), square(1.0, 1.0, 2.0, 2.0));
        let out = boundary(&[&a, &b], &|p| a.contains(p) && !b.contains(p));
        let ring = fractured(&out[0]);
        assert_eq!(ring.len(), 4 + 4 + 2);
        assert!((signed_area(&ring) - 15.0).abs() < 1e-9);
    }
}
