//! Mirror planes: where the grid and everything on it mirror through an
//! axis' middle node, a run whose field mirrors too steps only the lower
//! half and reads the upper half as its image.
//!
//! The field of a mirrored grid splits into an even part, its tangential
//! E mirrored and its tangential H reversed, and an odd part, the other
//! way round. A part steps the lower half with H's first cell above the
//! plane filled from its image below before each E update, the image a
//! magnetic wall (even) or an electric wall (odd) would give, and every
//! read above the plane (recordings, ports, elements, walls) returns its
//! image. Whatever steps above the plane on its own (walls, elements,
//! wires) sees the image too, so it keeps the books its mirror partner
//! keeps below; what it writes there is never read.

use super::{
    edges::Edges,
    space::{Component, Lattice, Layout, Space},
};
use odezva_fdtd::elements::Owner;
use std::collections::HashMap;

/// A plane the grid mirrors through: normal to `axis`, at node array
/// index `p` (ghosts counted), `at` m.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Plane {
    pub axis: usize,
    pub p: usize,
    pub at: f64,
}

/// A run's planes, each with its part's parity: 1 for the even part
/// (tangential E mirrored, a magnetic wall), −1 for the odd.
#[derive(Debug, Clone)]
pub(super) struct Mirror {
    pub planes: Vec<(Plane, f64)>,
    layout: Layout,
}

impl Mirror {
    pub fn new(planes: Vec<(Plane, f64)>, layout: Layout) -> Self {
        Self { planes, layout }
    }

    /// The sign `component` takes from its image across a plane normal to
    /// `axis` in the part of `parity`: E is a vector, H a pseudovector.
    pub fn sign(component: Component, axis: usize, parity: f64) -> f64 {
        let normal = component.axis() == axis;
        if component.electric() == normal {
            -parity
        } else {
            parity
        }
    }

    /// Where point `index` of `component`'s array is read from: itself
    /// below every plane, else its image below, with its sign.
    #[inline]
    pub fn fold(&self, component: Component, index: usize) -> (usize, f64) {
        let strides = self.layout.strides();
        let lattice = component.lattice();
        let (mut index, mut sign) = (index, 1.0);
        for &(plane, parity) in &self.planes {
            let (axis, m) = (plane.axis, plane.p);
            let p = index / strides[axis] % self.layout.s[axis];
            let image = match lattice[axis] {
                Lattice::Node => (p > m).then(|| 2 * m - p),
                Lattice::Cell => (p >= m).then(|| 2 * m - 1 - p),
            };
            if let Some(q) = image {
                index = index + q * strides[axis] - p * strides[axis];
                sign *= Self::sign(component, axis, parity);
            }
        }
        (index, sign)
    }

    /// [`Mirror::fold`] along `axis` alone: where point `p` of
    /// `component` on that axis is read from, and the sign it takes.
    pub fn fold_along(&self, component: Component, axis: usize, p: usize) -> (usize, f64) {
        for &(plane, parity) in &self.planes {
            if plane.axis != axis {
                continue;
            }
            let m = plane.p;
            let image = match component.lattice()[axis] {
                Lattice::Node => (p > m).then(|| 2 * m - p),
                Lattice::Cell => (p >= m).then(|| 2 * m - 1 - p),
            };
            if let Some(q) = image {
                return (q, Self::sign(component, axis, parity));
            }
        }
        (p, 1.0)
    }

    /// Where a half run's points of `lattice` along `axis` end: past the
    /// plane's node, before its first cell above; `None` without a plane.
    pub fn end(&self, axis: usize, lattice: Lattice) -> Option<usize> {
        self.planes
            .iter()
            .find(|(plane, _)| plane.axis == axis)
            .map(|(plane, _)| match lattice {
                Lattice::Node => plane.p + 1,
                Lattice::Cell => plane.p,
            })
    }

    /// How many points of the whole grid point `p` of `component` stands
    /// for: two per plane it lies below, one on it, none above.
    pub fn weight(&self, component: Component, p: [usize; 3]) -> f64 {
        let lattice = component.lattice();
        (0..3)
            .map(|axis| self.axis_weight(axis, lattice[axis], p[axis]))
            .product()
    }

    /// [`Mirror::weight`]'s share along `axis`, for point `p` of `lattice`.
    pub fn axis_weight(&self, axis: usize, lattice: Lattice, p: usize) -> f64 {
        match self.planes.iter().find(|(plane, _)| plane.axis == axis) {
            None => 1.0,
            Some((plane, _)) => match lattice {
                Lattice::Node if p == plane.p => 1.0,
                Lattice::Node | Lattice::Cell if p < plane.p => 2.0,
                _ => 0.0,
            },
        }
    }

    /// A GPU's copy of point `index` of a component at `base` from its
    /// image, the source's top bit set where the image is negated.
    pub fn copy(&self, component: Component, base: usize, index: usize) -> [u32; 2] {
        let (source, sign) = self.fold(component, index);
        let negate = if sign < 0.0 { 1 << 31 } else { 0 };
        [(base + index) as u32, (base + source) as u32 | negate]
    }

    /// The planes' notes for a run's warnings.
    pub fn describe(&self, unit: f64, symbol: &str) -> String {
        self.planes
            .iter()
            .map(|(plane, parity)| {
                format!(
                    "{} = {} {symbol} ({} wall)",
                    ["x", "y", "z"][plane.axis],
                    (plane.at / unit * 1e9).round() / 1e9,
                    if *parity > 0.0 {
                        "magnetic"
                    } else {
                        "electric"
                    }
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// The element of sheet `sheet`'s image through `plane`: its partner's
/// sheet, and 1 where the partner runs the mirrored way, −1 where it runs
/// back; `None` where the element's edge lies on the plane or it has no
/// partner of its kind.
pub(super) fn image(
    space: &Space,
    edges: &Edges,
    plane: Plane,
    sheet: usize,
) -> Option<(usize, f64)> {
    let edge = &edges.list[sheet];
    let image = reflect(space.layout, plane, edge.component, edge.index);
    let reflect_point = |mut point: [f64; 3]| {
        point[plane.axis] = 2.0 * plane.at - point[plane.axis];
        point
    };
    let near = |a: [f64; 3], b: [f64; 3]| {
        (0..3).all(|k| (a[k] - b[k]).abs() <= 1e-9 * (1.0 + a[k].abs().max(b[k].abs())))
    };
    let element = &edges.elements.list[sheet];
    let end = element.end?;
    if image == edge.index {
        return None;
    }
    edges
        .list
        .iter()
        .enumerate()
        .filter(|(_, other)| other.component == edge.component && other.index == image)
        .find_map(|(k, _)| {
            let partner = &edges.elements.list[k];
            let partner_end = partner.end?;
            if !element.mirrors(partner) {
                return None;
            }
            if near(reflect_point(element.position), partner.position)
                && near(reflect_point(end), partner_end)
            {
                Some((k, 1.0))
            } else if near(reflect_point(element.position), partner_end)
                && near(reflect_point(end), partner.position)
            {
                Some((k, -1.0))
            } else {
                None
            }
        })
}

/// Point `index` of `component`'s array reflected through `plane`, from
/// either side.
fn reflect(layout: Layout, plane: Plane, component: Component, index: usize) -> usize {
    let stride = layout.strides()[plane.axis];
    let p = index / stride % layout.s[plane.axis];
    let m = plane.p;
    let q = match component.lattice()[plane.axis] {
        Lattice::Node => (2 * m).checked_sub(p),
        Lattice::Cell => (2 * m).checked_sub(p + 1),
    };
    match q {
        Some(q) if q < layout.s[plane.axis] => index + q * stride - p * stride,
        _ => index,
    }
}

/// How close two values must be to count as the same.
fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1e-300)
}

/// The planes the grid mirrors through, and for each axis that has none
/// while its lines might, why not.
pub(super) fn planes(space: &Space, edges: &Edges) -> (Vec<Plane>, Vec<String>) {
    let mut planes = Vec::new();
    let mut notes = Vec::new();
    for axis in 0..3 {
        let line = &space.lines[axis];
        let n = line.nodes.len();
        if n % 2 == 0 || line.ends[0] != line.ends[1] || line.periodic() {
            continue;
        }
        let mid = n / 2;
        let length = line.nodes[n - 1] - line.nodes[0];
        let middle = line.nodes[mid];
        let lines_mirror = (0..n)
            .all(|k| (line.nodes[k] + line.nodes[n - 1 - k] - 2.0 * middle).abs() <= 1e-9 * length);
        if !lines_mirror {
            continue;
        }
        let plane = Plane {
            axis,
            p: mid + 1,
            at: middle,
        };
        let mirror = Mirror::new(vec![(plane, 1.0)], space.layout);
        match differs(space, edges, &mirror) {
            None => planes.push(plane),
            Some(why) => notes.push(format!(
                "no mirror plane at {} = {} mm: {why}",
                ["x", "y", "z"][axis],
                (middle * 1e12).round() / 1e9
            )),
        }
    }
    (planes, notes)
}

/// What on the grid does not mirror through `mirror`'s plane, if anything.
fn differs(space: &Space, edges: &Edges, mirror: &Mirror) -> Option<String> {
    let size = space.layout.size();
    let fold = |component: Component, index: usize| mirror.fold(component, index).0;
    for component in Component::ALL {
        let base = component.index() * size;
        for index in 0..size {
            let image = fold(component, index);
            if image == index {
                continue;
            }
            let (a, b) = (
                &space.table[space.places[base + index] as usize],
                &space.table[space.places[base + image] as usize],
            );
            // Which material a point on a face belongs to (`sides`) breaks
            // ties by direction, so a face and its image may differ there;
            // it only attributes samples, not the update.
            let same = close(a.a, b.a)
                && close(a.b, b.b)
                && close(a.value, b.value)
                && close(a.sigma, b.sigma);
            if !same {
                return Some(format!(
                    "its materials do not, as at {:?} of {component:?}",
                    space.layout.point(index)
                ));
            }
        }
    }
    let walls: HashMap<(usize, usize), &super::walls::Wall> = space
        .walls
        .list
        .iter()
        .map(|wall| ((wall.component.index(), wall.index), wall))
        .collect();
    for wall in &space.walls.list {
        let image = walls.get(&(wall.component.index(), fold(wall.component, wall.index)));
        let same = image.is_some_and(|image| {
            close(wall.b, image.b)
                && close(wall.open, image.open)
                && wall.terms.len() == image.terms.len()
                && wall.borrowed.len() == image.borrowed.len()
                && wall.surface.as_ref().map(|s| s.material)
                    == image.surface.as_ref().map(|s| s.material)
        });
        if !same {
            return Some("its conductors' walls do not".into());
        }
    }
    let lents: HashMap<(usize, usize), usize> = space
        .walls
        .electric
        .iter()
        .map(|lent| ((lent.component.index(), lent.index), lent.terms.len()))
        .collect();
    for lent in &space.walls.electric {
        let image = lents.get(&(lent.component.index(), fold(lent.component, lent.index)));
        if image != Some(&lent.terms.len()) {
            return Some("its conductors' walls do not".into());
        }
    }
    for component in Component::ALL {
        let c = component.index();
        let sites: std::collections::HashSet<usize> =
            space.sites[c].iter().map(|site| site.index).collect();
        if space.sites[c]
            .iter()
            .any(|site| !sites.contains(&fold(component, site.index)))
        {
            return Some("its varying, dispersive or nonlinear materials do not".into());
        }
        let lossy: std::collections::HashSet<usize> =
            space.lossy[c].iter().map(|site| site.index).collect();
        if space.lossy[c]
            .iter()
            .any(|site| !lossy.contains(&fold(component, site.index)))
        {
            return Some("its lossy materials do not".into());
        }
    }
    let taps = |folded: bool| {
        let mut taps: Vec<(usize, usize, f64, f64)> = space
            .oblique
            .segments
            .iter()
            .flat_map(|segment| &segment.taps)
            .map(|&(component, index, a, b)| {
                let index = if folded {
                    fold(component, index)
                } else {
                    index
                };
                (component.index(), index, a.abs(), b.abs())
            })
            .collect();
        taps.sort_by(|p, q| (p.0, p.1).cmp(&(q.0, q.1)).then(p.2.total_cmp(&q.2)));
        taps
    };
    let (plain, folded) = (taps(false), taps(true));
    if plain.len() != folded.len()
        || plain
            .iter()
            .zip(&folded)
            .any(|(p, q)| p.0 != q.0 || p.1 != q.1 || !close(p.2, q.2) || !close(p.3, q.3))
    {
        return Some("its thin wires do not".into());
    }
    // Each element's device edge: on the plane, or its image another
    // element's, of the same kind, between the mirrored ends.
    let (plane, _) = mirror.planes[0];
    let reflect = |mut point: [f64; 3]| {
        point[plane.axis] = 2.0 * plane.at - point[plane.axis];
        point
    };
    let near = |a: [f64; 3], b: [f64; 3]| {
        (0..3).all(|k| (a[k] - b[k]).abs() <= 1e-9 * (1.0 + a[k].abs().max(b[k].abs())))
    };
    let devices: HashMap<(usize, usize), usize> = edges
        .list
        .iter()
        .enumerate()
        .map(|(k, edge)| ((edge.component.index(), edge.index), k))
        .collect();
    for (k, edge) in edges.list.iter().enumerate() {
        let image = fold(edge.component, edge.index);
        if image == edge.index {
            continue;
        }
        let element = &edges.elements.list[k];
        let same = devices
            .get(&(edge.component.index(), image))
            .is_some_and(|&j| {
                let partner = &edges.elements.list[j];
                let (Some(end), Some(partner_end)) = (element.end, partner.end) else {
                    return false;
                };
                let ends = (near(reflect(element.position), partner.position)
                    && near(reflect(end), partner_end))
                    || (near(reflect(element.position), partner_end)
                        && near(reflect(end), partner.position));
                let surface = matches!(
                    (&element.owner, &partner.owner),
                    (Owner::Surface(a), Owner::Surface(b)) if a == b
                );
                ends && (surface || element.mirrors(partner))
            });
        if !same {
            return Some(format!(
                "'{}' has no mirror image of its kind",
                edges.elements.list[k].name
            ));
        }
    }
    None
}
