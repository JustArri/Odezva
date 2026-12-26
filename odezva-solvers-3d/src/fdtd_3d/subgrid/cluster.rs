//! Which features the solver's grid hands to boxes: compact conductors,
//! sheets and wires where the full mesh is finer than the grid around
//! them would be over the ratio, clustered while one box costs no more
//! cells than two.

use super::super::medium::Materials;
use odezva_fdtd::grid::Line;

/// A planned box: its span per axis, m, and the features it takes, by
/// index into the materials' objects, sheets and wires, its boxes'
/// included.
#[derive(Debug, Clone, Default)]
pub(in super::super) struct Planned {
    pub span: [(f64, f64); 3],
    pub objects: Vec<usize>,
    pub sheets: Vec<usize>,
    pub wires: Vec<usize>,
}

/// A planned box with its lines and its own boxes.
#[derive(Debug, Clone)]
pub(in super::super) struct Tree {
    pub planned: Planned,
    pub lines: [Line; 3],
    pub children: Vec<Tree>,
}

impl Tree {
    /// Every box of the tree, this one first.
    pub fn all(&self) -> Vec<&Tree> {
        std::iter::once(self)
            .chain(self.children.iter().flat_map(Tree::all))
            .collect()
    }
}

/// A feature no larger than this many of the grid's cells along each axis
/// may go to a box.
const COMPACT: f64 = 4.0;

impl Planned {
    fn volume(&self) -> f64 {
        self.span.iter().map(|(low, high)| high - low).product()
    }

    /// The box over both, with both's features.
    fn merged(&self, other: &Self) -> Self {
        Self {
            span: std::array::from_fn(|a| {
                (
                    self.span[a].0.min(other.span[a].0),
                    self.span[a].1.max(other.span[a].1),
                )
            }),
            objects: [self.objects.clone(), other.objects.clone()].concat(),
            sheets: [self.sheets.clone(), other.sheets.clone()].concat(),
            wires: [self.wires.clone(), other.wires.clone()].concat(),
        }
    }

    /// How far apart the two boxes are: the largest gap along an axis, 0
    /// where they overlap.
    fn gap(&self, other: &Self) -> f64 {
        (0..3)
            .map(|a| {
                (other.span[a].0 - self.span[a].1)
                    .max(self.span[a].0 - other.span[a].1)
                    .max(0.0)
            })
            .fold(0.0, f64::max)
    }

    fn holds(&self, point: [f64; 3]) -> bool {
        (0..3).all(|a| (self.span[a].0..=self.span[a].1).contains(&point[a]))
    }
}

/// The boxes for `materials` on the fully fine `lines`, around cells of
/// `near` (m, in the background) with `ratio` fine cells to a grid cell at
/// most, each box reaching `margin` of the grid's cells past its features,
/// keeping `avoid` (the parts' and outputs' points) on the grid,
/// and inside `inside` (the grid's span per axis less two cells); with
/// `within`, of its features only; none of the features `refused` names.
#[allow(clippy::too_many_arguments)]
pub(in super::super) fn plan(
    materials: &Materials,
    lines: &[Line; 3],
    near: f64,
    ratio: usize,
    margin: f64,
    avoid: &[[f64; 3]],
    inside: [(f64, f64); 3],
    within: Option<&Planned>,
    refused: &Planned,
) -> Vec<Planned> {
    if ratio < 2 {
        return Vec::new();
    }
    let background = &materials.media[materials.background];
    // The grid's cell near a box: the background's, finer inside a
    // denser dielectric that reaches it.
    let cell_near = |b: &[f64; 6]| {
        let index = materials
            .objects
            .iter()
            .filter(|(_, bounds, material)| {
                !materials.media[*material].pec
                    && (0..3).all(|a| bounds[a] <= b[a + 3] && b[a] <= bounds[a + 3])
            })
            .map(|(_, _, material)| {
                let medium = &materials.media[*material];
                (medium.eps * medium.mu / (background.eps * background.mu)).sqrt()
            })
            .fold(1.0, f64::max);
        near / index
    };
    // The full mesh's smallest cell over [low, high] along `a`.
    let finest = |a: usize, low: f64, high: f64| {
        let line = &lines[a];
        let tolerance = 1e-9 * (line.nodes[line.last] - line.nodes[line.first]);
        (0..line.h.len())
            .filter(|&c| line.nodes[c + 1] > low - tolerance && line.nodes[c] < high + tolerance)
            .map(|c| line.h[c])
            .fold(f64::INFINITY, f64::min)
    };
    let mut boxes: Vec<Planned> = Vec::new();
    let mut consider = |b: [f64; 6], planned: Planned| {
        let cell = cell_near(&b);
        let compact = (0..3).all(|a| b[a + 3] - b[a] <= COMPACT * cell);
        let fine = (0..3).any(|a| finest(a, b[a], b[a + 3]) < cell / ratio as f64);
        if !(compact && fine) {
            return;
        }
        // The field near it varies faster than the grid's cells follow.
        let grow = margin * cell;
        let span = std::array::from_fn(|a| (b[a] - grow, b[a + 3] + grow));
        boxes.push(Planned { span, ..planned });
    };
    let empty = Planned {
        span: [(0.0, 0.0); 3],
        objects: Vec::new(),
        sheets: Vec::new(),
        wires: Vec::new(),
    };
    let objects =
        |k: &usize| within.is_none_or(|p| p.objects.contains(k)) && !refused.objects.contains(k);
    let sheets =
        |k: &usize| within.is_none_or(|p| p.sheets.contains(k)) && !refused.sheets.contains(k);
    let wires =
        |k: &usize| within.is_none_or(|p| p.wires.contains(k)) && !refused.wires.contains(k);
    for (k, (_, bounds, material)) in materials.objects.iter().enumerate() {
        if materials.media[*material].pec && objects(&k) {
            consider(
                *bounds,
                Planned {
                    objects: vec![k],
                    ..empty.clone()
                },
            );
        }
    }
    for (k, sheet) in materials
        .resistive
        .iter()
        .enumerate()
        .filter(|(k, _)| sheets(k))
    {
        consider(
            sheet.bounds,
            Planned {
                sheets: vec![k],
                ..empty.clone()
            },
        );
    }
    for (k, wire) in materials.wires.iter().enumerate().filter(|(k, _)| wires(k)) {
        let mut b = [
            f64::INFINITY,
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for point in &wire.points {
            for a in 0..3 {
                b[a] = b[a].min(point[a] - wire.radius);
                b[a + 3] = b[a + 3].max(point[a] + wire.radius);
            }
        }
        consider(
            b,
            Planned {
                wires: vec![k],
                ..empty.clone()
            },
        );
    }
    // Merge while two boxes overlap, lie closer than a grid cell (their
    // surfaces would share the grid's points), or one box is no larger than
    // the two.
    loop {
        let mut merged = None;
        'pairs: for i in 0..boxes.len() {
            for j in i + 1..boxes.len() {
                let (a, b) = (&boxes[i], &boxes[j]);
                let union = a.merged(b);
                let cell = near.min(cell_near(&[
                    union.span[0].0,
                    union.span[1].0,
                    union.span[2].0,
                    union.span[0].1,
                    union.span[1].1,
                    union.span[2].1,
                ]));
                if a.gap(b) < 2.0 * cell || union.volume() <= a.volume() + b.volume() {
                    merged = Some((i, j, union));
                    break 'pairs;
                }
            }
        }
        let Some((i, j, union)) = merged else {
            break;
        };
        boxes.swap_remove(j);
        boxes[i] = union;
    }
    // A box whose surface would cut a conductor, sheet or wire it does not
    // hold, holds a part's or an output's point, or reaches the grid's
    // faces, leaves its features on the grid.
    let reaches = |planned: &Planned, b: &[f64; 6]| {
        (0..3).all(|a| b[a] < planned.span[a].1 && planned.span[a].0 < b[a + 3])
    };
    let wire_bounds = |wire: &super::super::medium::Wire| {
        let mut b = [
            f64::INFINITY,
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for point in &wire.points {
            for a in 0..3 {
                b[a] = b[a].min(point[a] - wire.radius);
                b[a + 3] = b[a + 3].max(point[a] + wire.radius);
            }
        }
        b
    };
    let cuts =
        |planned: &Planned| {
            materials
                .objects
                .iter()
                .enumerate()
                .any(|(k, (_, bounds, material))| {
                    materials.media[*material].pec
                        && !planned.objects.contains(&k)
                        && reaches(planned, bounds)
                })
                || materials.resistive.iter().enumerate().any(|(k, sheet)| {
                    !planned.sheets.contains(&k) && reaches(planned, &sheet.bounds)
                })
                || materials.wires.iter().enumerate().any(|(k, wire)| {
                    !planned.wires.contains(&k) && reaches(planned, &wire_bounds(wire))
                })
        };
    boxes.retain(|planned| {
        !cuts(planned)
            && !avoid.iter().any(|&point| planned.holds(point))
            && (0..3).all(|a| planned.span[a].0 >= inside[a].0 && planned.span[a].1 <= inside[a].1)
    });
    boxes
}
