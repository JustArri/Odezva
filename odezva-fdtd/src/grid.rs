//! The axes of a rectilinear Yee grid: mesh lines along each axis, each a
//! 1D mesh, crossing in the 2D and 3D solvers' cells.
//!
//! Arrays index each axis with one ghost layer of cells below it: node i
//! sits at p = i + 1, the cell between nodes c and c + 1 at p = c + 1, so
//! cell −1 is p = 0 and cell n (past the last) is p = n + 1 = the last
//! node's p. Ghost cells hold H = 0, or the wrapped value on periodic
//! axes.

use crate::data::domain::Boundary;

/// How an axis ends on one side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// Tangential E = 0 on the face; also the backing of a PML.
    Electric,
    /// Tangential H = 0 on the face.
    Magnetic,
    /// Cells of PML outside the extent, backed by an electric wall.
    Open,
    /// The axis wraps around.
    Periodic,
}

impl From<Boundary> for End {
    fn from(boundary: Boundary) -> Self {
        match boundary {
            Boundary::Electric => End::Electric,
            Boundary::Magnetic => End::Magnetic,
            Boundary::Open => End::Open,
            Boundary::Periodic => End::Periodic,
        }
    }
}

/// What sizes the cells along one axis.
pub struct LineSettings {
    pub min_cell_size: f64,
    pub max_grading: f64,
}

/// A stretch of the axis and the largest cell it allows there.
#[derive(Debug, Clone, Copy)]
pub struct Target {
    pub start: f64,
    pub end: f64,
    pub size: f64,
}

/// The breakpoints inside `[start, end]`, sorted, with the ends: of two
/// closer than `floor` the first is kept, unless the second is `required`
/// and the first is not. Required points are where something must end on a
/// line, such as an element's or a port's ends; geometry gives way to them.
fn merged_breakpoints(
    (start, end): (f64, f64),
    breakpoints: &[f64],
    required: &[f64],
    floor: f64,
) -> Vec<f64> {
    let inside = |&p: &f64| p > start && p < end;
    let mut points: Vec<(f64, bool)> = breakpoints
        .iter()
        .copied()
        .filter(inside)
        .map(|p| (p, false))
        .chain(required.iter().copied().filter(inside).map(|p| (p, true)))
        .collect();
    points.sort_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
    let mut merged = vec![(start, true)];
    for (p, required) in points {
        let (last, last_required) = *merged.last().expect("starts with the start");
        if p - last >= floor {
            merged.push((p, required));
        } else if required && !last_required {
            // The one before the dropped one is at least `floor` below it.
            merged.pop();
            merged.push((p, true));
        }
    }
    // The end stays exact; a breakpoint too close before it goes.
    while merged.len() > 1 && end - merged.last().expect("not empty").0 < floor {
        merged.pop();
    }
    merged.push((end, true));
    merged.into_iter().map(|(p, _)| p).collect()
}

/// Mesh lines over `[start, end]`: through every breakpoint (merged when
/// closer than the minimum cell size, the `required` ones kept), with cells
/// no larger than the targets allow, growing by at most the grading from
/// one cell to the next.
pub fn mesh_lines(
    range: (f64, f64),
    breakpoints: &[f64],
    required: &[f64],
    targets: &[Target],
    settings: &LineSettings,
) -> Result<Vec<f64>, String> {
    lines_over(range, breakpoints, required, targets, settings, None)
}

/// [`mesh_lines`], the span holding `even_at` in an even count of cells.
fn lines_over(
    (start, end): (f64, f64),
    breakpoints: &[f64],
    required: &[f64],
    targets: &[Target],
    settings: &LineSettings,
    even_at: Option<f64>,
) -> Result<Vec<f64>, String> {
    if end.partial_cmp(&start) != Some(std::cmp::Ordering::Greater) {
        return Err("the domain has no length along an axis".into());
    }
    let merged = merged_breakpoints((start, end), breakpoints, required, settings.min_cell_size);

    let allowed = |targets: &[Target], x: f64| allowed(targets, settings, x);
    // Two breakpoints closer than the targets allow make a cell that small,
    // so its neighbors must grade from it as from a target's.
    let mut targets = targets.to_vec();
    let forced: Vec<Target> = merged
        .windows(2)
        .filter(|pair| pair[1] - pair[0] < allowed(&targets, (pair[0] + pair[1]) / 2.0))
        .map(|pair| Target {
            start: pair[0],
            end: pair[1],
            size: pair[1] - pair[0],
        })
        .collect();
    targets.extend(forced);
    let size = |x: f64| allowed(&targets, x);

    let mut lines = vec![start];
    for pair in merged.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        // Cells follow the density 1 / size(x): the count is its integral
        // rounded up, and the lines sit at equal steps of it.
        let smallest = [a, (a + b) / 2.0, b]
            .into_iter()
            .map(size)
            .fold(f64::INFINITY, f64::min);
        let samples = ((8.0 * (b - a) / smallest).ceil() as usize).clamp(16, 200_000);
        let step = (b - a) / samples as f64;
        let mut cumulative = Vec::with_capacity(samples + 1);
        cumulative.push(0.0);
        let mut previous = 1.0 / size(a);
        for k in 1..=samples {
            let here = 1.0 / size(a + k as f64 * step);
            let last = *cumulative.last().expect("not empty");
            cumulative.push(last + (previous + here) / 2.0 * step);
            previous = here;
        }
        let total = *cumulative.last().expect("not empty");
        let mut count = ((total - 1e-9).ceil() as usize).max(1);
        // One cell more rather than cells over their size.
        if even_at.is_some_and(|x| a < x && x < b) {
            count += count % 2;
        }
        let mut k = 0;
        for n in 1..count {
            let wanted = total * n as f64 / count as f64;
            while cumulative[k + 1] < wanted {
                k += 1;
            }
            let fraction = (wanted - cumulative[k]) / (cumulative[k + 1] - cumulative[k]);
            lines.push(a + (k as f64 + fraction) * step);
        }
        lines.push(b);
    }
    Ok(lines)
}

/// Whether the breakpoints, the required points and the targets inside
/// `[start, end]` mirror about its middle, each to 10⁻⁹ of its length.
pub fn mirrored(
    (start, end): (f64, f64),
    breakpoints: &[f64],
    required: &[f64],
    targets: &[Target],
) -> bool {
    let middle = (start + end) / 2.0;
    let tolerance = 1e-9 * (end - start);
    let inside = |points: &[f64]| -> Vec<f64> {
        let mut inside: Vec<f64> = points
            .iter()
            .copied()
            .filter(|&x| x > start + tolerance && x < end - tolerance)
            .collect();
        inside.sort_by(f64::total_cmp);
        inside
    };
    let mirror = |points: &[f64]| {
        let points = inside(points);
        points
            .iter()
            .zip(points.iter().rev())
            .all(|(a, b)| (a + b - 2.0 * middle).abs() <= tolerance)
    };
    let clipped: Vec<[f64; 3]> = targets
        .iter()
        .filter(|t| t.end > start && t.start < end)
        .map(|t| [t.start.max(start), t.end.min(end), t.size])
        .collect();
    let mirrors_target = |t: &[f64; 3]| {
        clipped.iter().any(|u| {
            (u[0] + t[1] - 2.0 * middle).abs() <= tolerance
                && (u[1] + t[0] - 2.0 * middle).abs() <= tolerance
                && (u[2] - t[2]).abs() <= 1e-9 * t[2]
        })
    };
    mirror(breakpoints) && mirror(required) && clipped.iter().all(mirrors_target)
}

/// [`mesh_lines`] with a line in the middle, for a model that mirrors
/// about it ([`mirrored`]): the span across the middle takes an even count
/// of cells, which its symmetric sizes put evenly about the middle, and the
/// upper half's lines are mirrored onto the lower half, so that they
/// mirror exactly.
pub fn mirrored_mesh_lines(
    (start, end): (f64, f64),
    breakpoints: &[f64],
    required: &[f64],
    targets: &[Target],
    settings: &LineSettings,
) -> Result<Vec<f64>, String> {
    let middle = (start + end) / 2.0;
    let tolerance = 1e-9 * (end - start);
    let full = lines_over(
        (start, end),
        breakpoints,
        required,
        targets,
        settings,
        Some(middle),
    )?;
    let upper: Vec<f64> = full
        .into_iter()
        .filter(|&x| x > middle + tolerance)
        .collect();
    let mut lines: Vec<f64> = upper.iter().rev().map(|x| 2.0 * middle - x).collect();
    lines[0] = start;
    lines.push(middle);
    lines.extend_from_slice(&upper);
    Ok(lines)
}

/// The largest cell allowed at `x`: every target's size, growing with the
/// distance from it by the grading, and never below the minimum cell size.
pub fn allowed(targets: &[Target], settings: &LineSettings, x: f64) -> f64 {
    let growth = (settings.max_grading - 1.0).max(0.0);
    targets
        .iter()
        .map(|target| {
            let distance = if x < target.start {
                target.start - x
            } else if x > target.end {
                x - target.end
            } else {
                0.0
            };
            target.size + growth * distance
        })
        .fold(f64::INFINITY, f64::min)
        .max(settings.min_cell_size)
}

/// Mesh lines over `[start, end]` that keep `fixed`, another mesh's lines,
/// such as an optimization's start point's: every breakpoint goes in, a
/// kept line closer to one than half its own cell (or the minimum cell
/// size) giving way to it, so that no sliver of a cell shortens the time
/// step, and only a cell larger than the targets allow is filled, as
/// [`mesh_lines`] fills it. A mesh of the geometry `fixed` was made for is
/// `fixed` again; one of moved geometry differs only around what moved.
pub fn fixed_mesh_lines(
    (start, end): (f64, f64),
    fixed: &[f64],
    breakpoints: &[f64],
    required: &[f64],
    targets: &[Target],
    settings: &LineSettings,
) -> Result<Vec<f64>, String> {
    if end.partial_cmp(&start) != Some(std::cmp::Ordering::Greater) {
        return Err("the domain has no length along an axis".into());
    }
    let floor = settings.min_cell_size;
    let own = merged_breakpoints((start, end), breakpoints, required, floor);
    // Kept lines clear of every breakpoint, by half their smaller cell.
    let near_own = |p: f64, clear: f64| {
        let at = own.partition_point(|&q| q < p);
        [at.checked_sub(1), Some(at)]
            .into_iter()
            .flatten()
            .filter_map(|index| own.get(index))
            .any(|&q| (q - p).abs() < clear)
    };
    let mut sorted: Vec<f64> = fixed.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mut merged = own.clone();
    merged.extend(sorted.iter().enumerate().filter_map(|(k, &p)| {
        let cell = [k.checked_sub(1), Some(k + 1)]
            .into_iter()
            .flatten()
            .filter_map(|index| sorted.get(index))
            .map(|&q| (q - p).abs())
            .fold(f64::INFINITY, f64::min);
        let clear = (cell / 2.0).max(floor);
        (p > start && p < end && !near_own(p, clear)).then_some(p)
    }));
    merged.sort_by(f64::total_cmp);
    let mut kept = vec![start];
    for &p in &merged[1..] {
        let last = *kept.last().expect("starts with the start");
        if p - last >= floor {
            kept.push(p);
        } else if own.binary_search_by(|q| q.total_cmp(&p)).is_ok() {
            // A breakpoint wins over a kept line just before it.
            *kept.last_mut().expect("not empty") = p;
        }
    }
    *kept.last_mut().expect("ends with the end") = end;

    let size = |x: f64| allowed(targets, settings, x);
    let mut lines = vec![start];
    for pair in kept.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let largest = [a, (a + b) / 2.0, b]
            .into_iter()
            .map(size)
            .fold(0.0, f64::max);
        if b - a > largest * (1.0 + 1e-6) {
            let filled = mesh_lines((a, b), &[], &[], targets, settings)?;
            lines.extend_from_slice(&filled[1..]);
        } else {
            lines.push(b);
        }
    }
    Ok(lines)
}

/// One axis of the grid, PML cells included.
#[derive(Debug, Clone)]
pub struct Line {
    /// Node positions, m.
    pub nodes: Vec<f64>,
    /// Cell sizes, m: `nodes.len() − 1`.
    pub h: Vec<f64>,
    /// Each node's dual length, m: half its cells on either side, the
    /// wrapped cell on a periodic axis.
    pub dual: Vec<f64>,
    pub ends: [End; 2],
    /// The extent's first and last nodes.
    pub first: usize,
    pub last: usize,
}

impl Line {
    /// The axis over `lines`, with `pml` cells beyond each open end.
    pub fn new(lines: &[f64], ends: [End; 2], pml: usize) -> Self {
        assert!(lines.len() >= 2, "an axis needs a cell");
        let periodic = ends[0] == End::Periodic || ends[1] == End::Periodic;
        let ends = if periodic { [End::Periodic; 2] } else { ends };
        let low = if ends[0] == End::Open { pml } else { 0 };
        let high = if ends[1] == End::Open { pml } else { 0 };
        let first_h = lines[1] - lines[0];
        let last_h = lines[lines.len() - 1] - lines[lines.len() - 2];
        let mut nodes = Vec::with_capacity(lines.len() + low + high);
        for k in (1..=low).rev() {
            nodes.push(lines[0] - k as f64 * first_h);
        }
        nodes.extend_from_slice(lines);
        for k in 1..=high {
            nodes.push(lines[lines.len() - 1] + k as f64 * last_h);
        }
        let h: Vec<f64> = nodes.windows(2).map(|pair| pair[1] - pair[0]).collect();
        let n = nodes.len();
        let mut dual = vec![0.0; n];
        for (i, dual) in dual.iter_mut().enumerate() {
            let left = if i > 0 { h[i - 1] } else { 0.0 };
            let right = if i < n - 1 { h[i] } else { 0.0 };
            *dual = (left + right) / 2.0;
        }
        if periodic {
            let wrapped = (h[0] + h[n - 2]) / 2.0;
            dual[0] = wrapped;
            dual[n - 1] = wrapped;
        }
        Self {
            nodes,
            h,
            dual,
            ends,
            first: low,
            last: n - 1 - high,
        }
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn periodic(&self) -> bool {
        self.ends[0] == End::Periodic
    }

    /// A cell's center, m.
    pub fn center(&self, c: usize) -> f64 {
        (self.nodes[c] + self.nodes[c + 1]) / 2.0
    }

    /// The extent's node nearest `value`.
    pub fn nearest_node(&self, value: f64) -> usize {
        (self.first..=self.last)
            .min_by(|&a, &b| {
                (self.nodes[a] - value)
                    .abs()
                    .total_cmp(&(self.nodes[b] - value).abs())
            })
            .expect("an extent has nodes")
    }

    /// The extent's cell whose center is nearest `value`.
    pub fn nearest_cell(&self, value: f64) -> usize {
        (self.first..self.last)
            .min_by(|&a, &b| {
                (self.center(a) - value)
                    .abs()
                    .total_cmp(&(self.center(b) - value).abs())
            })
            .expect("an extent has cells")
    }

    /// Where a node's dual cell starts and ends, m, inside the grid.
    pub fn dual_span(&self, i: usize) -> (f64, f64) {
        let n = self.len();
        let low = if i > 0 {
            self.center(i - 1)
        } else {
            self.nodes[0]
        };
        let high = if i + 1 < n {
            self.center(i)
        } else {
            self.nodes[n - 1]
        };
        (low, high)
    }

    /// How deep a position lies in a PML, from 0 at its inner face to 1 at
    /// its wall; 0 inside the extent.
    pub fn pml_depth(&self, position: f64) -> f64 {
        let (start, end) = (self.nodes[self.first], self.nodes[self.last]);
        let (outer_low, outer_high) = (self.nodes[0], self.nodes[self.len() - 1]);
        if position < start && start > outer_low {
            ((start - position) / (start - outer_low)).min(1.0)
        } else if position > end && outer_high > end {
            ((position - end) / (outer_high - end)).min(1.0)
        } else {
            0.0
        }
    }

    /// The node or cell nearest `position` on a lattice, clamped to the
    /// extent's ends.
    pub fn clamp(&self, position: f64) -> f64 {
        position.clamp(self.nodes[self.first], self.nodes[self.last])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> LineSettings {
        LineSettings {
            min_cell_size: 1e-6,
            max_grading: 1.5,
        }
    }

    /// A background of 0.1 and a finer part where a block of 0.02 sits.
    fn block_targets(low: f64, high: f64) -> Vec<Target> {
        vec![
            Target {
                start: 0.0,
                end: 10.0,
                size: 0.1,
            },
            Target {
                start: low,
                end: high,
                size: 0.02,
            },
        ]
    }

    #[test]
    fn a_mirrored_model_meshes_to_lines_that_mirror_exactly() {
        // Two blocks, 1.3–2.37 and its image 7.63–8.7, about 5.
        let breakpoints = [1.3, 2.37, 7.63, 8.7];
        let mut targets = block_targets(1.3, 2.37);
        targets.push(Target {
            start: 7.63,
            end: 8.7,
            size: 0.02,
        });
        assert!(mirrored((0.0, 10.0), &breakpoints, &[], &targets));
        let lines =
            mirrored_mesh_lines((0.0, 10.0), &breakpoints, &[], &targets, &settings()).unwrap();
        assert_eq!((lines[0], lines[lines.len() - 1]), (0.0, 10.0));
        assert_eq!(lines.len() % 2, 1, "a line in the middle");
        assert_eq!(lines[lines.len() / 2], 5.0);
        for (a, b) in lines.iter().zip(lines.iter().rev()) {
            assert_eq!(a + b, 10.0, "{a} and {b}");
        }
        for x in breakpoints {
            assert!(lines.iter().any(|&line| (line - x).abs() < 1e-12), "{x}");
        }
        assert!(
            lines
                .windows(2)
                .all(|pair| pair[1] - pair[0] <= 0.1 + 1e-12)
        );
        // Without the image, it does not mirror.
        assert!(!mirrored(
            (0.0, 10.0),
            &breakpoints[..2],
            &[],
            &block_targets(1.3, 2.37)
        ));
        assert!(!mirrored((0.0, 10.0), &breakpoints, &[3.0], &targets));
    }

    #[test]
    fn a_fixed_mesh_of_the_same_geometry_is_the_mesh_itself() {
        let breakpoints = [2.0, 2.37, 6.1];
        let targets = block_targets(2.0, 2.37);
        let first = mesh_lines((0.0, 10.0), &breakpoints, &[], &targets, &settings()).unwrap();
        let again = fixed_mesh_lines(
            (0.0, 10.0),
            &first,
            &breakpoints,
            &[],
            &targets,
            &settings(),
        )
        .unwrap();
        assert_eq!(again, first);
    }

    /// Moving the block's end adds a line there and drops the kept one
    /// beside it; lines away from it stay where they were.
    #[test]
    fn a_fixed_mesh_changes_only_around_what_moved() {
        let targets = block_targets(2.0, 2.37);
        let first = mesh_lines((0.0, 10.0), &[2.0, 2.37, 6.1], &[], &targets, &settings()).unwrap();
        let moved = [2.0, 2.4123, 6.1];
        let lines = fixed_mesh_lines(
            (0.0, 10.0),
            &first,
            &moved,
            &[],
            &block_targets(2.0, 2.4123),
            &settings(),
        )
        .unwrap();
        assert!(lines.contains(&2.4123));
        assert!(lines.windows(2).all(|pair| pair[1] > pair[0]));
        let away = |p: f64| !(2.3..2.6).contains(&p);
        let kept: Vec<f64> = first.iter().copied().filter(|&p| away(p)).collect();
        let now: Vec<f64> = lines.iter().copied().filter(|&p| away(p)).collect();
        assert_eq!(now, kept);
        // A fresh mesh of the moved block moves lines far from it too.
        let fresh = mesh_lines(
            (0.0, 10.0),
            &moved,
            &[],
            &block_targets(2.0, 2.4123),
            &settings(),
        )
        .unwrap();
        let fresh: Vec<f64> = fresh.into_iter().filter(|&p| away(p)).collect();
        assert_ne!(fresh, kept);
    }

    /// A breakpoint that moved to just beside a kept line takes its place
    /// rather than leaving a sliver of a cell.
    #[test]
    fn a_fixed_mesh_leaves_no_sliver_beside_a_moved_edge() {
        let targets = block_targets(2.0, 2.37);
        let first = mesh_lines((0.0, 10.0), &[2.0, 2.37, 6.1], &[], &targets, &settings()).unwrap();
        // Beside a kept line far from the block, where cells are large.
        let kept = *first.iter().find(|&&p| p > 4.0).expect("a line past 4");
        let cell = first
            .windows(2)
            .find(|pair| pair[0] == kept)
            .map(|pair| pair[1] - pair[0])
            .expect("a cell after it");
        let moved = kept + 0.1 * cell;
        let lines = fixed_mesh_lines(
            (0.0, 10.0),
            &first,
            &[2.0, 2.37, 6.1, moved],
            &[],
            &targets,
            &settings(),
        )
        .unwrap();
        assert!(lines.contains(&moved));
        assert!(!lines.contains(&kept));
        let near = lines
            .windows(2)
            .filter(|pair| {
                (pair[0] - moved).abs() < 2.0 * cell || (pair[1] - moved).abs() < 2.0 * cell
            })
            .map(|pair| pair[1] - pair[0])
            .fold(f64::INFINITY, f64::min);
        assert!(near >= 0.5 * cell * 0.999, "{near} against {cell}");
    }

    /// A kept cell the targets no longer allow, such as where a finer
    /// block moved to, is filled.
    #[test]
    fn a_fixed_mesh_fills_cells_too_large_for_the_targets() {
        let first = mesh_lines(
            (0.0, 10.0),
            &[2.0, 2.37],
            &[],
            &block_targets(2.0, 2.37),
            &settings(),
        )
        .unwrap();
        let targets = block_targets(7.0, 7.37);
        let lines = fixed_mesh_lines(
            (0.0, 10.0),
            &first,
            &[7.0, 7.37],
            &[],
            &targets,
            &settings(),
        )
        .unwrap();
        let inside = lines
            .windows(2)
            .filter(|pair| pair[0] >= 7.0 && pair[1] <= 7.37)
            .map(|pair| pair[1] - pair[0])
            .fold(0.0, f64::max);
        assert!(inside <= 0.02 * 1.001, "{inside}");
        // The old block's fine lines stay.
        assert!(lines.iter().filter(|&&p| (2.0..2.37).contains(&p)).count() >= 18);
    }

    #[test]
    fn a_required_breakpoint_wins_over_a_close_one() {
        let targets = [Target {
            start: 0.0,
            end: 10.0,
            size: 1.0,
        }];
        let settings = LineSettings {
            min_cell_size: 0.25,
            max_grading: 1.5,
        };
        // An element's end 0.11 past a pad's edge, the cells' floor 0.25:
        // the edge gives way, before the end or after it.
        for (edge, end) in [(4.89, 5.0), (5.11, 5.0)] {
            let lines = mesh_lines((0.0, 10.0), &[edge], &[end], &targets, &settings).unwrap();
            assert!(lines.contains(&end), "{lines:?}");
            assert!(!lines.contains(&edge), "{lines:?}");
        }
        let lines = mesh_lines((0.0, 10.0), &[4.89], &[], &targets, &settings).unwrap();
        assert!(lines.contains(&4.89), "{lines:?}");
    }

    #[test]
    fn lines_go_through_breakpoints_and_respect_the_targets() {
        let targets = [Target {
            start: 0.0,
            end: 1.0,
            size: 0.1,
        }];
        let lines = mesh_lines((0.0, 1.0), &[0.25, 0.5], &[], &targets, &settings()).unwrap();
        assert!(lines.iter().any(|&x| (x - 0.25).abs() < 1e-12));
        assert!(lines.iter().any(|&x| (x - 0.5).abs() < 1e-12));
        assert_eq!(lines.first(), Some(&0.0));
        assert_eq!(lines.last(), Some(&1.0));
        assert!(lines.windows(2).all(|pair| pair[1] - pair[0] <= 0.1 + 1e-9));
    }

    #[test]
    fn cells_grow_by_at_most_the_grading() {
        // A fine strip in the middle of a coarse region.
        let targets = [
            Target {
                start: 0.0,
                end: 10.0,
                size: 1.0,
            },
            Target {
                start: 4.9,
                end: 5.1,
                size: 0.01,
            },
        ];
        let lines = mesh_lines((0.0, 10.0), &[4.9, 5.1], &[], &targets, &settings()).unwrap();
        let h: Vec<f64> = lines.windows(2).map(|pair| pair[1] - pair[0]).collect();
        let worst = h
            .windows(2)
            .map(|pair| (pair[1] / pair[0]).max(pair[0] / pair[1]))
            .fold(0.0, f64::max);
        assert!(worst <= 1.5 * 1.1, "grading {worst}");
        assert!(h.iter().all(|&size| size <= 1.0 + 1e-9));
        assert!(h.iter().any(|&size| size <= 0.0101));
    }

    #[test]
    fn cells_grade_away_from_close_breakpoints() {
        // A thin layer the targets would not refine: its one small cell
        // must still grade into the coarse cells around it.
        let targets = [Target {
            start: 0.0,
            end: 10.0,
            size: 1.0,
        }];
        let lines = mesh_lines((0.0, 10.0), &[5.0, 5.02], &[], &targets, &settings()).unwrap();
        let h: Vec<f64> = lines.windows(2).map(|pair| pair[1] - pair[0]).collect();
        let worst = h
            .windows(2)
            .map(|pair| (pair[1] / pair[0]).max(pair[0] / pair[1]))
            .fold(0.0, f64::max);
        assert!(worst <= 1.5 * 1.1, "grading {worst}");
        assert!(h.iter().all(|&size| size <= 1.0 + 1e-9));
    }

    #[test]
    fn open_ends_add_pml_cells_and_periodic_ends_wrap() {
        let line = Line::new(&[0.0, 1.0, 3.0], [End::Open, End::Electric], 4);
        assert_eq!(line.len(), 7);
        assert_eq!((line.first, line.last), (4, 6));
        assert_eq!(line.nodes[0], -4.0);
        assert_eq!(line.pml_depth(-2.0), 0.5);
        let periodic = Line::new(&[0.0, 1.0, 3.0], [End::Periodic, End::Periodic], 4);
        assert_eq!(periodic.dual[0], 1.5);
        assert_eq!(periodic.dual[2], 1.5);
    }
}
